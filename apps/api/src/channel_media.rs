//! Account channels use the existing media state machine with an isolated room.
//! A media capability never grants space membership or survives account logout.
use super::*;
use crate::spaces::permissions;
use axum::{
    extract::{Path, Request},
    routing::any,
};
use tower::ServiceExt;

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/api/channels/{channel}/media/{*operation}", any(dispatch))
}

async fn dispatch(
    State(mut state): State<AppState>,
    Path((channel, operation)): Path<(String, String)>,
    mut request: Request,
) -> Result<Response, ApiError> {
    if channel.len() != 12 || !channel.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "channel not found"));
    }
    let token = account_token(request.headers())
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "sign in required"))?;
    state.media_channel = Some(channel);
    state.media_session = Some(Sha256::digest(token.as_bytes()).to_vec());
    state.check_media_access().await?;
    let mut monitor = false;
    if let Some(token) = request
        .headers()
        .get("x-caper-media-token")
        .and_then(|v| v.to_str().ok())
    {
        monitor = state
            .read(|r| {
                let id = authenticate(r, token)?;
                if r.participants[&id].account_session != state.media_session {
                    return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
                }
                Ok(r.participants[&id].monitor.is_some())
            })
            .await?;
    }
    // `join` checks its own bits, since a join can publish too. A mic test's
    // loopback is never heard by others, so it needs no Speak.
    let required = match operation.as_str() {
        "prepare" | "warm" => permissions::CONNECT,
        "publish" if !monitor => permissions::SPEAK,
        // Asked again at every "Still sharing?", so losing it ends a share
        // by the next check.
        "share" | "share-confirm" => permissions::STREAM,
        _ => 0,
    };
    if required != 0 {
        state.require_media_permission(required).await?;
    }
    // Reuse every signaling handler, including monitor and TURN lifecycles. The
    // channel is server-selected state, never a client-supplied provider session.
    let query = request
        .uri()
        .query()
        .map(|q| format!("?{q}"))
        .unwrap_or_default();
    *request.uri_mut() = format!("/api/media/{operation}{query}")
        .parse()
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "invalid media operation"))?;
    let response = MEDIA_ROUTER
        .clone()
        .with_state(state)
        .oneshot(request)
        .await;
    match response {
        Ok(response) => Ok(response),
        Err(never) => match never {},
    }
}

static MEDIA_ROUTER: std::sync::LazyLock<Router<AppState>> = std::sync::LazyLock::new(media_routes);

impl AppState {
    pub(super) async fn check_media_access(&self) -> Result<(), ApiError> {
        let Some(channel) = &self.media_channel else {
            return Ok(());
        };
        let pool = self.database.as_ref().ok_or_else(chat::unavailable)?;
        let session = self
            .media_session
            .as_deref()
            .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "sign in required"))?;
        let user = crate::spaces::session_user(pool, session).await?;
        let access = crate::spaces::channel_participation(pool, channel, Some(user)).await?;
        // Outside a space, only a DM that may hold a call has voice.
        if access.space_id.is_none()
            && !sqlx::query_scalar::<_, bool>("SELECT public.direct_call_member($1,$2)")
                .bind(access.id)
                .bind(user)
                .fetch_one(pool)
                .await
                .map_err(|_| chat::unavailable())?
        {
            return Err(ApiError::new(
                StatusCode::NOT_FOUND,
                "voice channel not found",
            ));
        }
        Ok(())
    }

    /// 403 `missing permission` unless this account holds `bits` in this
    /// space channel. Runs after `check_media_access`, so 0 bits there means
    /// the feedback team's access, which voice never limited; DMs and the
    /// public room have no bits.
    pub(super) async fn require_media_permission(&self, bits: i64) -> Result<(), ApiError> {
        let (Some(channel), Some(session)) = (&self.media_channel, &self.media_session) else {
            return Ok(());
        };
        let pool = self.database.as_ref().ok_or_else(chat::unavailable)?;
        let held: Option<i64> = sqlx::query_scalar(
            "SELECT CASE WHEN c.space_id IS NULL THEN NULL ELSE NULLIF(public.channel_permissions(c.id,a.user_id),0) END
             FROM public.channels c CROSS JOIN public.account_sessions a
             WHERE c.external_id=$1 AND a.token_hash=$2 AND a.revoked_at IS NULL AND a.expires_at>now()",
        )
        .bind(channel)
        .bind(session)
        .fetch_optional(pool)
        .await
        .map_err(|_| chat::unavailable())?
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"))?;
        permissions::require(held, bits)
    }

    pub(super) async fn active_media_channels(&self) -> Result<Vec<String>, ApiError> {
        if let Some(store) = &self.store {
            store.active_channels().await
        } else {
            Ok(self
                .channel_registries
                .lock()
                .await
                .iter()
                .filter(|(_, r)| {
                    !r.participants.is_empty()
                        || !r.reservations.is_empty()
                        || !r.cleanup.is_empty()
                })
                .map(|(channel, _)| channel.clone())
                .collect())
        }
    }

    pub(super) async fn media_rooms(&self) -> Result<Vec<Self>, ApiError> {
        let channels = self.active_media_channels().await?;
        let include_demo = if self.store.is_some() {
            // The public demo room is retired in production (only mounted by
            // test_app); avoid polling it on every cleanup/activity tick.
            false
        } else {
            let r = self.registry.lock().await;
            !r.participants.is_empty() || !r.reservations.is_empty() || !r.cleanup.is_empty()
        };
        let mut rooms = Vec::with_capacity(channels.len() + usize::from(include_demo));
        if include_demo {
            rooms.push(self.clone());
        }
        for channel in channels {
            let mut room = self.clone();
            room.media_channel = Some(channel);
            room.media_session = None;
            rooms.push(room);
        }
        Ok(rooms)
    }

    /// Removal, privacy changes, deletion and expired/revoked account sessions
    /// end existing calls, not just future joins. Provider cleanup is queued.
    pub(super) async fn revoke_media_access(&self) -> Result<(), ApiError> {
        let Some(channel) = &self.media_channel else {
            return Ok(());
        };
        let participants = self
            .read(|r| {
                Ok(r.participants
                    .values()
                    .map(|p| (p.id, p.account_session.clone()))
                    .collect::<Vec<_>>())
            })
            .await?;
        if participants.is_empty() {
            return Ok(());
        }
        // `check_media_access` for every participant in one query. On database
        // outages stop disclosing/control immediately, but don't mass-delete
        // healthy SFU sessions for a transient error.
        let pool = self.database.as_ref().ok_or_else(chat::unavailable)?;
        let sessions: Vec<Vec<u8>> = participants
            .iter()
            .filter_map(|(_, session)| session.clone())
            .collect();
        let allowed = crate::spaces::media_participants(pool, channel, &sessions).await?;
        let revoked: Vec<_> = participants
            .into_iter()
            .filter(|(_, session)| !session.as_ref().is_some_and(|s| allowed.contains(s)))
            .map(|(id, _)| id)
            .collect();
        if !revoked.is_empty() {
            self.update(|r| {
                for id in &revoked {
                    remove_participant_locked(r, *id);
                }
                Ok(())
            })
            .await?;
        }
        Ok(())
    }
}
