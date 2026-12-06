//! Coarse polling projection: never expose rooms or participant identities.
use super::*;
use std::collections::{BTreeSet, HashMap};

pub(super) async fn list(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    // Explicit membership also excludes feedback-team access and DMs from the
    // rail. Channel participation below adds visibility and persistent join.
    let spaces: HashMap<i64, String> = sqlx::query_as(
        "SELECT s.id,s.external_id FROM public.spaces s
         JOIN public.space_members sm ON sm.space_id=s.id
         WHERE sm.user_id=$1 AND sm.deleted_at IS NULL
           AND s.deleted_at IS NULL AND NOT s.demo",
    )
    .bind(principal.user.id)
    .fetch_all(pool)
    .await
    .map_err(database_error)?
    .into_iter()
    .collect();
    let mut active = BTreeSet::new();
    if !spaces.is_empty() {
        let rooms = state.media_rooms().await?;
        // The retired public/demo room has no channel and is not a member space.
        let channels: Vec<String> = rooms
            .iter()
            .filter_map(|room| room.media_channel.clone())
            .collect();
        // One access check for every active room, not one query per room.
        let participating = if channels.is_empty() {
            HashMap::new()
        } else {
            participating_channel_spaces(pool, &channels, principal.user.id).await?
        };
        let mut by_space: HashMap<String, Vec<AppState>> = HashMap::new();
        for room in rooms {
            if let Some(space) = room
                .media_channel
                .as_ref()
                .and_then(|channel| participating.get(channel))
                .and_then(|id| spaces.get(id))
            {
                by_space.entry(space.clone()).or_default().push(room);
            }
        }
        let checks = by_space.into_iter().map(|(space, rooms)| async move {
            for room in rooms {
                let occupied = room
                    .read(|registry| {
                        Ok(registry.participants.values().any(|p| p.monitor.is_none()))
                    })
                    .await?;
                if occupied {
                    return Ok::<_, ApiError>((space, true));
                }
            }
            Ok((space, false))
        });
        for (space, occupied) in futures_util::future::try_join_all(checks).await? {
            if occupied {
                active.insert(space);
            }
        }
    }
    Ok(Json(json!({"spaceIds":active})))
}
