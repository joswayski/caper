//! Account notification settings and space, channel and DM overrides.
//! Levels and mutes are stored in place; `muted_until = 'infinity'` is forever.
use super::{Level, bad_request, database_error, pool};
use crate::{ApiError, AppState, auth::Principal, chat::PROFILE_TOPIC, spaces::channel_access};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, put},
};
use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};
use serde_json::{Map, Value, json};
use sqlx::PgPool;

const LONGEST_MUTE: TimeDelta = TimeDelta::days(365);

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/notifications/settings",
            get(read_settings).put(update_settings),
        )
        .route("/api/spaces/{space}/notifications", put(update_space))
        .route(
            "/api/spaces/{space}/channels/{channel}/notifications",
            put(update_channel),
        )
        .route("/api/dms/{conversation}/notifications", put(update_direct))
}

fn invalid() -> ApiError {
    bad_request("invalid notification settings")
}

/// The body must be an object with only the given keys.
fn object<'a>(body: &'a Value, keys: &[&str]) -> Result<&'a Map<String, Value>, ApiError> {
    body.as_object()
        .filter(|object| object.keys().all(|key| keys.contains(&key.as_str())))
        .ok_or_else(invalid)
}

#[derive(Debug, PartialEq, Eq)]
enum Mute {
    Forever,
    Until(DateTime<Utc>),
}

/// A mute's or pause's end: `"forever"` or a time within the next year.
/// `None`: leave the field unchanged. `Some(None)`: reset it.
fn until(
    value: Option<&Value>,
    now: DateTime<Utc>,
    message: &'static str,
) -> Result<Option<Option<Mute>>, ApiError> {
    Ok(match value {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(value)) if value == "forever" => Some(Some(Mute::Forever)),
        Some(value) => {
            let until = value
                .as_str()
                .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
                .map(|until| until.with_timezone(&Utc))
                .filter(|until| *until > now && *until <= now + LONGEST_MUTE)
                .ok_or_else(|| bad_request(message))?;
            // Whole seconds, as every response formats them.
            let seconds = DateTime::from_timestamp(until.timestamp(), 0).unwrap_or(until);
            Some(Some(Mute::Until(seconds)))
        }
    })
}

/// `None`: leave the field unchanged. `Some(None)`: reset it.
#[derive(Debug, Default, PartialEq, Eq)]
struct OverrideInput {
    level: Option<Option<Level>>,
    muted_until: Option<Option<Mute>>,
    voice_started: Option<Option<bool>>,
    hide_muted_channels: Option<Option<bool>>,
}

/// An optional boolean: `None` leaves it, `Some(None)` resets it.
fn flag(object: &Map<String, Value>, key: &str) -> Result<Option<Option<bool>>, ApiError> {
    object
        .get(key)
        .map(|value| {
            if value.is_null() {
                Ok(None)
            } else {
                value.as_bool().map(Some).ok_or_else(invalid)
            }
        })
        .transpose()
}

fn override_input(
    body: &Value,
    direct: bool,
    now: DateTime<Utc>,
) -> Result<OverrideInput, ApiError> {
    let object = object(
        body,
        &["level", "mutedUntil", "voiceStarted", "hideMutedChannels"],
    )?;
    let voice_started = flag(object, "voiceStarted")?;
    let hide_muted_channels = flag(object, "hideMutedChannels")?;
    let level = match object.get("level") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(value) => Some(Some(
            value
                .as_str()
                .and_then(Level::parse)
                .filter(|level| !direct || *level == Level::Nothing)
                .ok_or_else(|| {
                    bad_request(if direct {
                        "level must be nothing or null"
                    } else {
                        "level must be all, mentions, nothing or null"
                    })
                })?,
        )),
    };
    let muted_until = until(
        object.get("mutedUntil"),
        now,
        "mutedUntil must be forever or a time within the next year",
    )?;
    Ok(OverrideInput {
        level,
        muted_until,
        voice_started,
        hide_muted_channels,
    })
}

/// Stored override state, with expired mutes already read as none.
#[derive(sqlx::FromRow)]
struct Stored {
    level: Option<String>,
    forever: bool,
    muted_until: Option<DateTime<Utc>>,
    voice_started: Option<bool>,
    hide_muted_channels: Option<bool>,
}

impl Stored {
    fn level(&self) -> Value {
        json!(self.level)
    }

    fn muted_until(&self) -> Value {
        if self.forever {
            json!("forever")
        } else {
            json!(
                self.muted_until
                    .map(|until| until.to_rfc3339_opts(SecondsFormat::Secs, true))
            )
        }
    }
}

const STORED: &str = "level, COALESCE(muted_until = 'infinity', false) AS forever,
    CASE WHEN muted_until > now() AND muted_until <> 'infinity' THEN muted_until END AS muted_until";

/// Upserts one override. `scope` is `space_id` or `channel_id`.
async fn save(
    pool: &PgPool,
    user: i64,
    scope: &'static str,
    id: i64,
    input: &OverrideInput,
) -> Result<Stored, ApiError> {
    let level = input.level.flatten().map(Level::name);
    let (forever, until) = match input.muted_until.as_ref().and_then(Option::as_ref) {
        Some(Mute::Forever) => (true, None),
        Some(Mute::Until(until)) => (false, Some(*until)),
        None => (false, None),
    };
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "INSERT INTO public.notification_overrides (user_id, {scope}, level, muted_until, voice_started, hide_muted_channels)
         VALUES ($1, $2, $4, CASE WHEN $6 THEN 'infinity'::timestamptz ELSE $7 END, $9, $11)
         ON CONFLICT (user_id, {scope}) WHERE {scope} IS NOT NULL DO UPDATE SET
             level = CASE WHEN $3 THEN EXCLUDED.level ELSE notification_overrides.level END,
             muted_until = CASE WHEN $5 THEN EXCLUDED.muted_until ELSE notification_overrides.muted_until END,
             voice_started = CASE WHEN $8 THEN EXCLUDED.voice_started ELSE notification_overrides.voice_started END,
             hide_muted_channels = CASE WHEN $10 THEN EXCLUDED.hide_muted_channels ELSE notification_overrides.hide_muted_channels END,
             updated_at = now()
         RETURNING {STORED}, voice_started, hide_muted_channels"
    )))
    .bind(user)
    .bind(id)
    .bind(input.level.is_some())
    .bind(level)
    .bind(input.muted_until.is_some())
    .bind(forever)
    .bind(until)
    .bind(input.voice_started.is_some())
    .bind(input.voice_started.flatten())
    .bind(input.hide_muted_channels.is_some())
    .bind(input.hide_muted_channels.flatten())
    .fetch_one(pool)
    .await
    .map_err(database_error)
}

async fn update_space(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let input = override_input(&body, false, Utc::now())?;
    let pool = pool(&state)?;
    let id: i64 = sqlx::query_scalar(
        "SELECT s.id FROM public.spaces s
         WHERE s.external_id=$1 AND s.deleted_at IS NULL AND NOT s.demo
           AND EXISTS(SELECT 1 FROM public.space_members m WHERE m.space_id=s.id AND m.user_id=$2 AND m.deleted_at IS NULL)",
    )
    .bind(&space)
    .bind(principal.user.id)
    .fetch_optional(pool)
    .await
    .map_err(database_error)?
    .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "space not found"))?;
    let stored = save(pool, principal.user.id, "space_id", id, &input).await?;
    Ok(Json(
        json!({"spaceId": space, "level": stored.level(), "mutedUntil": stored.muted_until(), "voiceStarted": stored.voice_started, "hideMutedChannels": stored.hide_muted_channels}),
    ))
}

async fn update_channel(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, channel)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let input = override_input(&body, false, Utc::now())?;
    if input.voice_started.is_some() || input.hide_muted_channels.is_some() {
        return Err(invalid());
    }
    let pool = pool(&state)?;
    let not_found = || ApiError::new(StatusCode::NOT_FOUND, "channel not found");
    // Read access, as for history: membership plus a grant for private channels.
    let access = channel_access(pool, &channel, Some(principal.user.id))
        .await
        .map_err(|error| {
            if error.status == StatusCode::NOT_FOUND {
                not_found()
            } else {
                error
            }
        })?;
    let in_space: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM public.spaces WHERE external_id=$1 AND id=$2)",
    )
    .bind(&space)
    .bind(access.space_id)
    .fetch_one(pool)
    .await
    .map_err(database_error)?;
    if !in_space {
        return Err(not_found());
    }
    let stored = save(pool, principal.user.id, "channel_id", access.id, &input).await?;
    Ok(Json(json!({
        "spaceId": space,
        "channelId": channel,
        "level": stored.level(),
        "mutedUntil": stored.muted_until(),
    })))
}

async fn update_direct(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(conversation): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let input = override_input(&body, true, Utc::now())?;
    if input.voice_started.is_some() || input.hide_muted_channels.is_some() {
        return Err(invalid());
    }
    let pool = pool(&state)?;
    let not_found = || ApiError::new(StatusCode::NOT_FOUND, "conversation not found");
    let access = channel_access(pool, &conversation, Some(principal.user.id))
        .await
        .map_err(|error| {
            if error.status == StatusCode::NOT_FOUND {
                not_found()
            } else {
                error
            }
        })?;
    if access.space_id.is_some() {
        return Err(not_found());
    }
    let stored = save(pool, principal.user.id, "channel_id", access.id, &input).await?;
    Ok(Json(json!({
        "conversationId": conversation,
        "level": stored.level(),
        "mutedUntil": stored.muted_until(),
    })))
}

#[derive(sqlx::FromRow)]
struct Listed {
    space_id: Option<String>,
    channel_id: Option<String>,
    direct: bool,
    #[sqlx(flatten)]
    stored: Stored,
}

/// Level, mobile, voice starts, paused forever, a pause's end while it lasts,
/// and the chosen status.
type AccountRow = (
    Option<String>,
    String,
    bool,
    bool,
    Option<DateTime<Utc>>,
    String,
);

/// Account settings plus every override still in effect for a scope the
/// account can still read.
async fn settings(pool: &PgPool, user: i64) -> Result<Value, ApiError> {
    let account: Option<AccountRow> = sqlx::query_as(
        "SELECT default_level, mobile, voice_started, COALESCE(paused_until = 'infinity', false),
                CASE WHEN paused_until > now() AND paused_until <> 'infinity' THEN paused_until END, presence
         FROM public.notification_settings WHERE user_id=$1",
    )
    .bind(user)
    .fetch_optional(pool)
    .await
    .map_err(database_error)?;
    let (level, mobile, voice_started, paused_forever, paused_until, presence) =
        account.unwrap_or((
            None,
            "whenInactive".into(),
            true,
            false,
            None,
            "online".into(),
        ));
    let rows: Vec<Listed> = sqlx::query_as(
        "SELECT s.external_id AS space_id, c.external_id AS channel_id, c.id IS NOT NULL AND c.space_id IS NULL AS direct,
                o.level, o.voice_started, o.hide_muted_channels, COALESCE(o.muted_until = 'infinity', false) AS forever,
                CASE WHEN o.muted_until > now() AND o.muted_until <> 'infinity' THEN o.muted_until END AS muted_until
         FROM public.notification_overrides o
         LEFT JOIN public.channels c ON c.id=o.channel_id
         LEFT JOIN public.spaces s ON s.id=COALESCE(o.space_id, c.space_id)
         WHERE o.user_id=$1 AND (o.level IS NOT NULL OR o.muted_until > now() OR o.voice_started IS NOT NULL OR o.hide_muted_channels IS NOT NULL)
           AND ((s.id IS NOT NULL AND s.deleted_at IS NULL AND NOT s.demo
                 AND EXISTS(SELECT 1 FROM public.space_members m WHERE m.space_id=s.id AND m.user_id=$1 AND m.deleted_at IS NULL)
                 AND (o.space_id IS NOT NULL
                      OR (c.deleted_at IS NULL AND public.can_view_channel(c.id,$1))))
                OR (c.space_id IS NULL AND c.deleted_at IS NULL AND EXISTS(
                    SELECT 1 FROM public.direct_conversations d
                    JOIN public.users lo ON lo.id=d.low_user_id JOIN public.users hi ON hi.id=d.high_user_id
                    WHERE d.channel_id=c.id AND $1 IN (d.low_user_id,d.high_user_id)
                      AND lo.deleted_at IS NULL AND hi.deleted_at IS NULL))
                OR (c.space_id IS NULL AND public.direct_group_member(c.id,$1)))
         ORDER BY o.id",
    )
    .bind(user)
    .fetch_all(pool)
    .await
    .map_err(database_error)?;
    let overrides: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            let mut entry = if row.direct {
                json!({"conversationId": row.channel_id})
            } else {
                let mut entry = json!({"spaceId": row.space_id});
                if let Some(channel) = row.channel_id {
                    entry["channelId"] = json!(channel);
                }
                entry
            };
            entry["level"] = row.stored.level();
            entry["mutedUntil"] = row.stored.muted_until();
            if !row.direct && entry.get("channelId").is_none() {
                entry["voiceStarted"] = json!(row.stored.voice_started);
                entry["hideMutedChannels"] = json!(row.stored.hide_muted_channels);
            }
            entry
        })
        .collect();
    let paused = Stored {
        level: None,
        forever: paused_forever,
        muted_until: paused_until,
        voice_started: None,
        hide_muted_channels: None,
    };
    Ok(json!({
        "level": level.as_deref().and_then(Level::parse).unwrap_or(Level::All).name(),
        "mobile": mobile,
        "voiceStarted": voice_started,
        "pausedUntil": paused.muted_until(),
        "presence": presence,
        "overrides": overrides,
    }))
}

async fn read_settings(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(settings(pool(&state)?, principal.user.id).await?))
}

async fn update_settings(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let object = object(
        &body,
        &["level", "mobile", "voiceStarted", "pausedUntil", "presence"],
    )?;
    let paused_until = until(
        object.get("pausedUntil"),
        Utc::now(),
        "pausedUntil must be forever or a time within the next year",
    )?;
    let (paused_forever, paused_at) = match paused_until.as_ref().and_then(Option::as_ref) {
        Some(Mute::Forever) => (true, None),
        Some(Mute::Until(until)) => (false, Some(*until)),
        None => (false, None),
    };
    let voice_started = object
        .get("voiceStarted")
        .map(|value| value.as_bool().ok_or_else(invalid))
        .transpose()?;
    let level = object
        .get("level")
        .map(|level| {
            level
                .as_str()
                .and_then(Level::parse)
                .ok_or_else(|| bad_request("level must be all, mentions or nothing"))
        })
        .transpose()?;
    let mobile = object
        .get("mobile")
        .map(|mobile| {
            mobile
                .as_str()
                .filter(|mobile| ["always", "whenInactive"].contains(mobile))
                .ok_or_else(|| bad_request("mobile must be always or whenInactive"))
        })
        .transpose()?;
    let presence = object
        .get("presence")
        .map(|presence| {
            presence
                .as_str()
                .filter(|presence| ["online", "idle", "invisible"].contains(presence))
                .ok_or_else(|| bad_request("presence must be online, idle or invisible"))
        })
        .transpose()?;
    let pool = pool(&state)?;
    sqlx::query(
        "INSERT INTO public.notification_settings (user_id, default_level, mobile, voice_started, paused_until, presence)
         VALUES ($1, $3, COALESCE($5, 'whenInactive'), COALESCE($6,true),
                 CASE WHEN $8 THEN 'infinity'::timestamptz ELSE $9 END, COALESCE($10, 'online'))
         ON CONFLICT (user_id) DO UPDATE SET
             default_level = CASE WHEN $2 THEN EXCLUDED.default_level ELSE notification_settings.default_level END,
             mobile = CASE WHEN $4 THEN EXCLUDED.mobile ELSE notification_settings.mobile END,
             voice_started = COALESCE($6,notification_settings.voice_started),
             paused_until = CASE WHEN $7 THEN EXCLUDED.paused_until ELSE notification_settings.paused_until END,
             presence = COALESCE($10, notification_settings.presence),
             updated_at = now()",
    )
    .bind(principal.user.id)
    .bind(level.is_some())
    .bind(level.map(Level::name))
    .bind(mobile.is_some())
    .bind(mobile)
    .bind(voice_started)
    .bind(paused_until.is_some())
    .bind(paused_forever)
    .bind(paused_at)
    .bind(presence)
    .execute(pool)
    .await
    .map_err(database_error)?;
    let settings = settings(pool, principal.user.id).await?;
    // The account's other sessions follow, so Do Not Disturb shows the same
    // everywhere. Best effort: each client reloads settings when it reconnects.
    if let Some(chat) = &state.chat {
        let mut account = settings.clone();
        if let Some(account) = account.as_object_mut() {
            account.remove("overrides");
        }
        chat.publish(
            PROFILE_TOPIC,
            &json!({"audience":[principal.user.id],"event":{"type":"notifications.updated","settings":account}}),
        )
        .await;
        // The chosen status and Do Not Disturb show wherever this account does.
        if paused_until.is_some() || presence.is_some() {
            chat.publish(
                crate::presence::CHANGES_TOPIC,
                &json!({"userId": principal.user.external_id}),
            )
            .await;
        }
    }
    Ok(Json(settings))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn override_input_distinguishes_missing_null_and_values() {
        let now = Utc::now();
        assert_eq!(
            override_input(&json!({}), false, now).unwrap(),
            OverrideInput::default()
        );
        assert_eq!(
            override_input(&json!({"level": null, "mutedUntil": "forever"}), false, now).unwrap(),
            OverrideInput {
                level: Some(None),
                muted_until: Some(Some(Mute::Forever)),
                ..OverrideInput::default()
            }
        );
        let soon = now + TimeDelta::minutes(15);
        let parsed = override_input(
            &json!({"level": "mentions", "mutedUntil": soon.to_rfc3339()}),
            false,
            now,
        )
        .unwrap();
        assert_eq!(parsed.level, Some(Some(Level::Mentions)));
        assert_eq!(
            parsed.muted_until,
            Some(Some(Mute::Until(
                DateTime::from_timestamp(soon.timestamp(), 0).unwrap()
            )))
        );
        // Other offsets are accepted and normalized to UTC.
        assert!(
            override_input(
                &json!({"mutedUntil": (now + TimeDelta::hours(1)).with_timezone(&chrono::FixedOffset::east_opt(3600).unwrap()).to_rfc3339()}),
                false,
                now
            )
            .is_ok()
        );
    }

    #[test]
    fn override_input_rejects_bad_levels_times_and_keys() {
        let now = Utc::now();
        let message =
            |body: Value, direct: bool| override_input(&body, direct, now).unwrap_err().message;
        assert_eq!(
            message(json!({"level": "loud"}), false),
            "level must be all, mentions, nothing or null"
        );
        assert_eq!(
            message(json!({"level": "all"}), true),
            "level must be nothing or null"
        );
        assert!(override_input(&json!({"level": "nothing"}), true, now).is_ok());
        assert_eq!(
            message(json!({"muted": true}), false),
            "invalid notification settings"
        );
        assert_eq!(message(json!([]), false), "invalid notification settings");
        for until in [
            json!("tomorrow"),
            json!(42),
            json!((now - TimeDelta::seconds(1)).to_rfc3339()),
            json!((now + TimeDelta::days(366)).to_rfc3339()),
        ] {
            assert_eq!(
                message(json!({"mutedUntil": until}), false),
                "mutedUntil must be forever or a time within the next year"
            );
        }
    }
}
