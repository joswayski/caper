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
    let bits = state.check_media_access_bits().await?;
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
        "share" | "share-audio" | "share-confirm" => permissions::STREAM,
        _ => 0,
    };
    if required != 0 {
        permissions::require(bits, required)?;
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
    /// Verifies the account session, channel participation, DM voice eligibility,
    /// and resolves space channel permission bits in one SQL round trip.
    /// Returns `None` for DMs, the public room, or feedback-team visitors
    /// (`NULLIF(bits, 0)`), matching [`require_media_permission`].
    async fn check_media_access_bits(&self) -> Result<Option<i64>, ApiError> {
        let Some(channel) = &self.media_channel else {
            return Ok(None);
        };
        let pool = self.database.as_ref().ok_or_else(chat::unavailable)?;
        let session = self
            .media_session
            .as_deref()
            .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "sign in required"))?;
        let (session_ok, access_ok, voice_ok, bits): (bool, bool, Option<bool>, Option<i64>) =
            sqlx::query_as(
                "WITH caller AS (
                     SELECT u.id FROM public.account_sessions a
                     JOIN public.users u ON u.id = a.user_id
                     WHERE a.token_hash = $2 AND a.revoked_at IS NULL AND a.expires_at > now()
                       AND u.deleted_at IS NULL AND u.username IS NOT NULL AND u.display_name IS NOT NULL
                 ), channel_row AS (
                     SELECT c.id, c.space_id, s.deleted_at AS space_deleted_at, s.demo AS space_demo
                     FROM public.channels c
                     LEFT JOIN public.spaces s ON s.id = c.space_id
                     WHERE c.external_id = $1 AND c.deleted_at IS NULL
                 )
                 SELECT caller.id IS NOT NULL,
                        access.id IS NOT NULL,
                        access.voice_ok,
                        access.bits
                 FROM (SELECT 1) AS _
                 LEFT JOIN caller ON true
                 LEFT JOIN LATERAL (
                     SELECT cr.id,
                            (cr.space_id IS NOT NULL OR public.direct_call_member(cr.id, caller.id)) AS voice_ok,
                            CASE WHEN cr.space_id IS NULL THEN NULL ELSE NULLIF(p.bits, 0) END AS bits
                     FROM channel_row cr
                     CROSS JOIN LATERAL (
                         SELECT CASE WHEN cr.space_id IS NULL THEN NULL
                                     ELSE public.channel_permissions(cr.id, caller.id) END AS bits
                         OFFSET 0
                     ) p
                     WHERE caller.id IS NOT NULL
                       AND (
                         (cr.space_id IS NOT NULL AND cr.space_deleted_at IS NULL AND NOT cr.space_demo
                          AND EXISTS (SELECT 1 FROM public.space_members sm
                                      WHERE sm.space_id = cr.space_id AND sm.user_id = caller.id AND sm.deleted_at IS NULL)
                          AND p.bits & 1 <> 0
                          AND EXISTS (SELECT 1 FROM public.channel_joins cj
                                      WHERE cj.channel_id = cr.id AND cj.user_id = caller.id AND cj.deleted_at IS NULL))
                         OR (cr.space_id IS NULL AND EXISTS (
                             SELECT 1 FROM public.direct_conversations d
                             JOIN public.users lo ON lo.id = d.low_user_id
                             JOIN public.users hi ON hi.id = d.high_user_id
                             WHERE d.channel_id = cr.id AND caller.id IN (d.low_user_id, d.high_user_id)
                               AND lo.deleted_at IS NULL AND hi.deleted_at IS NULL))
                         OR (cr.space_id IS NULL AND public.direct_group_member(cr.id, caller.id))
                         OR ((cr.space_id IS NULL OR (cr.space_deleted_at IS NULL AND NOT cr.space_demo))
                             AND public.feedback_access(cr.id, caller.id))
                       )
                     LIMIT 1
                 ) access ON true",
            )
            .bind(channel)
            .bind(session)
            .fetch_one(pool)
            .await
            .map_err(|_| chat::unavailable())?;
        if !session_ok {
            return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
        }
        if !access_ok {
            return Err(crate::spaces::not_found());
        }
        if voice_ok != Some(true) {
            return Err(ApiError::new(
                StatusCode::NOT_FOUND,
                "voice channel not found",
            ));
        }
        Ok(bits)
    }

    pub(super) async fn check_media_access(&self) -> Result<(), ApiError> {
        self.check_media_access_bits().await.map(|_| ())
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
