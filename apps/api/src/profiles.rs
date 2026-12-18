//! Live profile and space changes. A changed picture or name reaches everyone
//! who can see that person (sharing a space or a DM, and their own other
//! sessions) and calls already in progress; a space's icon or name reaches its
//! members. Gateways deliver them to `profiles` subscriptions and sign picture
//! URLs on the way out. Best effort, with no replay: the next load repairs
//! anything a disconnected client missed.
use crate::{AppState, chat::PROFILE_TOPIC};
use serde_json::{Value, json};
use sqlx::PgPool;

/// After a committed picture, name or username change. Returns at once.
pub(crate) fn account_changed(state: &AppState, user: i64) {
    let state = state.clone();
    tokio::spawn(async move {
        if publish_account(&state, user).await.is_err() {
            tracing::warn!(
                event_name = "profile_update_skipped",
                "profile update was not published"
            );
        }
    });
}

/// After a committed space icon or name change. Returns at once.
pub(crate) fn space_changed(state: &AppState, space: i64) {
    let state = state.clone();
    tokio::spawn(async move {
        if publish_space(&state, space).await.is_err() {
            tracing::warn!(
                event_name = "space_update_skipped",
                "space update was not published"
            );
        }
    });
}

/// After a committed change to what a space shows its members: channels,
/// categories, members, roles, member roles, overwrites or private grants.
/// Members reload the space (`space.permissions`, named for its first use),
/// so no client has to poll it. Returns at once.
pub(crate) fn detail_changed(state: &AppState, space: i64) {
    publish_detail(state, space, None);
}

/// After a change only `user` sees in the space, such as which channels they
/// joined: their other devices reload it.
pub(crate) fn own_detail_changed(state: &AppState, space: i64, user: i64) {
    publish_detail(state, space, Some(user));
}

/// After a committed group DM creation, rename, or membership change: every
/// affected account refreshes its DM list immediately.
pub(crate) fn direct_changed(state: &AppState, audience: Vec<i64>, conversation: String) {
    if audience.is_empty() {
        return;
    }
    let state = state.clone();
    tokio::spawn(async move {
        if publish(
            &state,
            audience,
            json!({"type":"direct.updated","conversationId":conversation}),
        )
        .await
        .is_err()
        {
            tracing::warn!(
                event_name = "direct_update_skipped",
                "direct update was not published"
            );
        }
    });
}

/// After a committed read-position change in a space channel, DM, or thread:
/// the account's other open devices clear or restore unreads immediately.
pub(crate) fn read_changed(
    state: &AppState,
    user: i64,
    space: Option<String>,
    channel: String,
    seq: i64,
    thread_root: Option<String>,
) {
    reads_changed(state, user, vec![(space, channel, seq, thread_root)]);
}

/// Pipelined batch equivalent of [`read_changed`] (e.g. Mark space read):
/// publishes all `read.updated` events in a single Valkey round trip.
pub(crate) fn reads_changed(
    state: &AppState,
    user: i64,
    updates: Vec<(Option<String>, String, i64, Option<String>)>,
) {
    if updates.is_empty() {
        return;
    }
    let state = state.clone();
    tokio::spawn(async move {
        let Some(chat) = &state.chat else {
            return;
        };
        let payloads: Vec<Value> = updates
            .into_iter()
            .map(|(space, channel, seq, thread_root)| {
                let mut event = json!({
                    "type": "read.updated",
                    "channelId": channel,
                    "seq": seq.to_string(),
                });
                if let Some(space) = space {
                    event["spaceId"] = json!(space);
                }
                if let Some(root) = thread_root {
                    event["threadRootId"] = json!(root);
                }
                json!({"audience":[user],"event":event})
            })
            .collect();
        if !chat.publish_batch(PROFILE_TOPIC, &payloads).await {
            tracing::warn!(
                event_name = "read_update_skipped",
                "read update was not published"
            );
        }
    });
}

fn publish_detail(state: &AppState, space: i64, only: Option<i64>) {
    let state = state.clone();
    tokio::spawn(async move {
        if publish_permissions(&state, space, only).await.is_err() {
            tracing::warn!(
                event_name = "space_permissions_update_skipped",
                "space permissions update was not published"
            );
        }
    });
}

async fn publish_permissions(state: &AppState, space: i64, only: Option<i64>) -> Result<(), ()> {
    let pool = state.database.as_ref().ok_or(())?;
    let (id, audience): (String, Vec<i64>) = sqlx::query_as(
        "SELECT s.external_id, ARRAY(SELECT user_id FROM public.space_members
                WHERE space_id=s.id AND deleted_at IS NULL AND ($2::bigint IS NULL OR user_id=$2))
         FROM public.spaces s WHERE s.id=$1",
    )
    .bind(space)
    .bind(only)
    .fetch_one(pool)
    .await
    .map_err(|_| ())?;
    publish(
        state,
        audience,
        json!({"type":"space.permissions","spaceId":id}),
    )
    .await
}

type Person = (String, String, String, i16, Option<String>, bool);

pub(crate) async fn publish_account(state: &AppState, user: i64) -> Result<(), ()> {
    let pool = state.database.as_ref().ok_or(())?;
    let Some((id, username, display_name, avatar_id, avatar_asset, admin)) =
        sqlx::query_as::<_, Person>(
            "SELECT external_id,username,display_name,avatar_id,avatar_asset,EXISTS(SELECT 1 FROM public.feedback_team f WHERE f.user_id=users.id AND f.deleted_at IS NULL) FROM public.users
             WHERE id=$1 AND deleted_at IS NULL AND username IS NOT NULL AND display_name IS NOT NULL",
        )
        .bind(user)
        .fetch_optional(pool)
        .await
        .map_err(|_| ())?
    else {
        return Ok(());
    };
    refresh_calls(
        state,
        user,
        &display_name,
        avatar_id,
        avatar_asset.as_deref(),
    )
    .await;
    let mut person = json!({"id":id,"username":username,"displayName":display_name,"avatarId":avatar_id,"admin":admin});
    if let Some(asset) = avatar_asset {
        person["avatarAsset"] = json!(asset);
    }
    let audience = account_audience(pool, user).await.map_err(|_| ())?;
    publish(
        state,
        audience,
        json!({"type":"profile.updated","person":person}),
    )
    .await
}

pub(crate) async fn publish_space(state: &AppState, space: i64) -> Result<(), ()> {
    let pool = state.database.as_ref().ok_or(())?;
    let summary = crate::spaces::summary(pool, space).await.map_err(|_| ())?;
    let audience: Vec<i64> = sqlx::query_scalar(
        "SELECT user_id FROM public.space_members WHERE space_id=$1 AND deleted_at IS NULL",
    )
    .bind(space)
    .fetch_all(pool)
    .await
    .map_err(|_| ())?;
    publish(
        state,
        audience,
        json!({"type":"space.updated","space":summary}),
    )
    .await
}

/// Everyone who can already see this person: themselves, anyone sharing an
/// active space, DM peers and fellow group members.
pub(crate) async fn account_audience(pool: &PgPool, user: i64) -> Result<Vec<i64>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT $1::bigint
         UNION SELECT theirs.user_id FROM public.space_members mine
           JOIN public.space_members theirs ON theirs.space_id=mine.space_id AND theirs.deleted_at IS NULL
           JOIN public.spaces s ON s.id=mine.space_id AND s.deleted_at IS NULL AND NOT s.demo
           WHERE mine.user_id=$1 AND mine.deleted_at IS NULL
         UNION SELECT CASE WHEN d.low_user_id=$1 THEN d.high_user_id ELSE d.low_user_id END
           FROM public.direct_conversations d JOIN public.channels c ON c.id=d.channel_id AND c.deleted_at IS NULL
           WHERE $1 IN (d.low_user_id,d.high_user_id)
         UNION SELECT theirs.user_id FROM public.direct_group_members mine
           JOIN public.direct_group_members theirs ON theirs.channel_id=mine.channel_id AND theirs.deleted_at IS NULL
           WHERE mine.user_id=$1 AND mine.deleted_at IS NULL",
    )
    .bind(user)
    .fetch_all(pool)
    .await
}

async fn publish(state: &AppState, audience: Vec<i64>, event: Value) -> Result<(), ()> {
    let Some(chat) = &state.chat else {
        return Ok(());
    };
    if chat
        .publish(PROFILE_TOPIC, &json!({"audience":audience,"event":event}))
        .await
    {
        Ok(())
    } else {
        Err(())
    }
}

/// Participants carry the name and picture they joined with; update them in
/// every active call this account is in, so the room snapshot carries the
/// change to everyone watching it.
async fn refresh_calls(
    state: &AppState,
    user: i64,
    name: &str,
    avatar_id: i16,
    asset: Option<&str>,
) {
    let Ok(rooms) = state.media_rooms().await else {
        return;
    };
    for room in rooms {
        let present = room
            .read(|r| Ok(r.participants.values().any(|p| p.user_id == Some(user))))
            .await
            .unwrap_or(false);
        if !present {
            continue;
        }
        let _ = room
            .update(|r| {
                for participant in r
                    .participants
                    .values_mut()
                    .filter(|p| p.user_id == Some(user))
                {
                    name.clone_into(&mut participant.name);
                    participant.avatar_id = Some(avatar_id);
                    participant.avatar_asset = asset.map(str::to_owned);
                }
                Ok(())
            })
            .await;
    }
}

#[cfg(test)]
mod tests;
