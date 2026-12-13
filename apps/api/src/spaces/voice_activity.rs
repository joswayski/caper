//! Coarse polling projection: never expose rooms or participant identities.
use super::*;
use std::collections::{BTreeSet, HashMap};

pub(super) async fn list(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    let rooms = state.media_rooms().await?;
    // The retired public/demo room has no channel and is not a member space.
    let channels: Vec<String> = rooms
        .iter()
        .filter_map(|room| room.media_channel.clone())
        .collect();
    if channels.is_empty() {
        return Ok(Json(json!({"spaceIds": []})));
    }
    // One access + membership check for every active room, not one query per room.
    let participating = participating_channel_spaces(pool, &channels, principal.user.id).await?;
    let mut by_space: HashMap<String, Vec<AppState>> = HashMap::new();
    for room in rooms {
        if let Some(space) = room
            .media_channel
            .as_ref()
            .and_then(|channel| participating.get(channel))
        {
            by_space.entry(space.clone()).or_default().push(room);
        }
    }
    let mut active = BTreeSet::new();
    let checks = by_space.into_iter().map(|(space, rooms)| async move {
        for room in rooms {
            let occupied = room
                .read(|registry| Ok(registry.participants.values().any(|p| p.monitor.is_none())))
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
    Ok(Json(json!({"spaceIds":active})))
}
