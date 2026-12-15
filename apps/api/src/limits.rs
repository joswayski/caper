//! Public product limits endpoint (`GET /api/limits`) and drift checks against
//! `shared/limits/limits.json`.
//!
//! Fixed limits come directly from the enforcing Rust constants; runtime-tunable
//! limits (space quotas, storage quota, client media optimization ceilings, and
//! concurrent screen shares) reflect this pod's live configuration.
use crate::{
    AppState, DISPLAY_NAME_MAX, MAX_PARTICIPANTS, SHARE_CHECK, SHARE_MAX_BITRATE_KBPS,
    SHARE_MAX_FPS, SHARE_MAX_HEIGHT, accounts, assets, chat, dictation, direct, drafts, embeds,
    emojis, mentions, pictures, scheduled, spaces, typing_status,
};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, HeaderValue, header::CACHE_CONTROL},
    routing::get,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(crate) const SCHEMA_VERSION: u32 = 1;

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/api/limits", get(get_limits))
}

fn values_for(
    space_limits: &spaces::Limits,
    screen_shares: usize,
    storage_quota_bytes: i64,
    compression: assets::Compression,
) -> BTreeMap<&'static str, i64> {
    BTreeMap::from([
        // Messages & formatting
        ("messages.maxCharacters", chat::MAX_TEXT_CHARACTERS as i64),
        (
            "messages.attachmentsPerMessage",
            assets::MAX_PER_MESSAGE as i64,
        ),
        (
            "messages.mentionsPerMessage",
            mentions::MAX_USER_MENTIONS as i64,
        ),
        (
            "messages.linkPreviewsPerMessage",
            embeds::MAX_PER_MESSAGE as i64,
        ),
        (
            "messages.linkPreviewsPerMinute",
            i64::from(embeds::PREVIEWS_PER_MINUTE),
        ),
        (
            "messages.distinctReactionsPerMessage",
            chat::MAX_REACTION_KINDS,
        ),
        (
            "messages.totalReactionsPerMessage",
            chat::MAX_REACTIONS_TOTAL,
        ),
        ("messages.pinsPerChannel", chat::MAX_PINS_PER_CHANNEL),
        (
            "messages.forwardsPerMessage",
            chat::forwarding::MAX_FORWARDS,
        ),
        (
            "messages.forwardsPerMessagePerAccount",
            chat::forwarding::MAX_FORWARDS_PER_ACCOUNT,
        ),
        ("messages.draftMaxCharacters", drafts::MAX_CHARACTERS as i64),
        ("messages.draftsPerAccount", drafts::LIMIT),
        ("messages.scheduledPending", scheduled::MAX_PENDING),
        ("messages.scheduledMaxAheadDays", scheduled::MAX_AHEAD_DAYS),
        (
            "messages.sendRatePerChannel",
            chat::PERSONAL_MESSAGES_PER_MINUTE,
        ),
        (
            "messages.channelSendRate",
            chat::CHANNEL_MESSAGES_PER_MINUTE,
        ),
        // Files, photos & media
        ("files.maxFileBytes", assets::MAX_CLEANED_BYTES),
        ("files.storageQuotaBytes", storage_quota_bytes),
        (
            "files.photoMaxEdgePx",
            i64::from(compression.image_max_edge),
        ),
        (
            "files.videoMaxHeightPx",
            i64::from(compression.video_max_height),
        ),
        (
            "files.videoMaxBitrateKbps",
            i64::from(compression.video_bitrate_kbps),
        ),
        (
            "files.maxMediaDimensionPx",
            i64::from(assets::MAX_DIMENSION),
        ),
        (
            "files.maxMediaDurationSeconds",
            i64::from(assets::MAX_DURATION_MS / 1_000),
        ),
        (
            "files.voiceMessageMaxSeconds",
            i64::from(assets::voice::MAX_DURATION_MS / 1_000),
        ),
        // Clients cap dictation at 10 minutes; the server allows 10s of stop buffer.
        (
            "files.dictationMaxSeconds",
            (dictation::MAX_SECONDS - 10) as i64,
        ),
        ("files.dictationsPerHour", i64::from(dictation::PER_HOUR)),
        ("files.uploadsPerMinute", assets::CREATES_PER_MINUTE),
        ("files.pendingUploads", assets::MAX_PENDING),
        // Voice calls & screen sharing
        ("voice.maxParticipants", MAX_PARTICIPANTS as i64),
        ("voice.maxScreenShares", screen_shares as i64),
        ("voice.screenShareMaxHeightPx", i64::from(SHARE_MAX_HEIGHT)),
        ("voice.screenShareMaxFps", i64::from(SHARE_MAX_FPS)),
        (
            "voice.screenShareMaxBitrateKbps",
            i64::from(SHARE_MAX_BITRATE_KBPS),
        ),
        (
            "voice.screenShareCheckMinutes",
            (SHARE_CHECK.as_secs() / 60) as i64,
        ),
        // Spaces, channels & invites
        ("spaces.ownedPerAccount", space_limits.owned_spaces),
        ("spaces.totalPerAccount", space_limits.total_spaces),
        ("spaces.channelsPerSpace", space_limits.channels_per_space),
        ("spaces.categoriesPerSpace", spaces::CATEGORIES_PER_SPACE),
        ("spaces.rolesPerSpace", spaces::roles::ROLES_PER_SPACE),
        (
            "spaces.spaceNameMaxCharacters",
            spaces::MAX_SPACE_NAME as i64,
        ),
        (
            "spaces.channelNameMaxCharacters",
            spaces::MAX_CHANNEL_NAME as i64,
        ),
        (
            "spaces.categoryNameMaxCharacters",
            spaces::MAX_CATEGORY_NAME as i64,
        ),
        (
            "spaces.roleNameMaxCharacters",
            spaces::roles::MAX_ROLE_NAME as i64,
        ),
        (
            "spaces.activeInviteLinksPerSpace",
            spaces::invite_links::ACTIVE_LINKS_PER_SPACE,
        ),
        (
            "spaces.inviteLinkMaxUses",
            i64::from(*spaces::invite_links::MAX_USES.end()),
        ),
        (
            "spaces.inviteLinkMaxAgeDays",
            *spaces::invite_links::MAX_AGE.end() / (24 * 60 * 60),
        ),
        (
            "spaces.vanityNamesPerSpace",
            spaces::invite_links::VANITY_NAMES_PER_SPACE,
        ),
        // Direct messages
        ("direct.groupMembers", direct::groups::MAX_MEMBERS as i64),
        (
            "direct.groupNameMaxCharacters",
            direct::groups::MAX_GROUP_NAME as i64,
        ),
        // Profiles, pictures & custom emoji
        (
            "profiles.usernameMaxCharacters",
            accounts::USERNAME_MAX as i64,
        ),
        ("profiles.displayNameMaxCharacters", DISPLAY_NAME_MAX as i64),
        ("profiles.pictureMaxBytes", pictures::STILL_MAX_BYTES),
        (
            "profiles.pictureMaxDimensionPx",
            i64::from(pictures::MAX_DIMENSION),
        ),
        ("profiles.pictureUploadsPerDay", pictures::PER_DAY),
        ("profiles.customEmojiMaxBytes", emojis::MAX_BYTES),
        (
            "profiles.customEmojiMaxDimensionPx",
            i64::from(emojis::MAX_EDGE),
        ),
        (
            "profiles.customEmojiNameMaxCharacters",
            emojis::NAME_MAX as i64,
        ),
        ("profiles.customEmojiUploadsPerDay", emojis::PER_DAY),
        ("profiles.customEmojisPerSpace", emojis::PER_SPACE),
        (
            "profiles.typingStatusEmojis",
            typing_status::EMOJI_MAX as i64,
        ),
        (
            "profiles.typingStatusVerbMaxCharacters",
            typing_status::VERB_MAX as i64,
        ),
    ])
}

async fn get_limits(State(state): State<AppState>) -> (HeaderMap, Json<Value>) {
    let storage_quota_bytes = state
        .assets
        .as_ref()
        .map_or(assets::DEFAULT_QUOTA_BYTES, assets::Assets::quota_bytes);
    let compression = state
        .assets
        .as_ref()
        .map_or_else(assets::Compression::default, assets::Assets::compression);
    let values = values_for(
        &state.config.space_limits,
        state.config.screen_shares,
        storage_quota_bytes,
        compression,
    );
    let mut headers = HeaderMap::new();
    headers.insert(
        CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=300"),
    );
    (
        headers,
        Json(json!({
            "schemaVersion": SCHEMA_VERSION,
            "values": values,
        })),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppState, Cloudflare, Config, DEFAULT_SCREEN_SHARES, app};
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use serde::Deserialize;
    use std::sync::Arc;
    use tower::ServiceExt;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Spec {
        schema_version: u32,
        sections: Vec<SpecSection>,
    }

    #[derive(Deserialize)]
    struct SpecSection {
        id: String,
        limits: Vec<SpecLimit>,
    }

    #[derive(Deserialize)]
    struct SpecLimit {
        key: String,
        value: i64,
        min: Option<i64>,
    }

    #[test]
    fn shared_limits_json_matches_api_constants() {
        let spec: Spec = serde_json::from_str(include_str!("../../../shared/limits/limits.json"))
            .expect("shared/limits/limits.json parses");
        assert_eq!(spec.schema_version, SCHEMA_VERSION);
        assert_eq!(pictures::STILL_MAX_BYTES, pictures::ANIMATED_MAX_BYTES);
        assert_eq!(dictation::MAX_TEXT_CHARS, chat::MAX_TEXT_CHARACTERS);

        let defaults = values_for(
            &spaces::Limits::default(),
            DEFAULT_SCREEN_SHARES,
            assets::DEFAULT_QUOTA_BYTES,
            assets::Compression::default(),
        );
        let mut seen = BTreeMap::new();
        for section in &spec.sections {
            assert!(!section.id.is_empty());
            for limit in &section.limits {
                assert!(
                    seen.insert(limit.key.as_str(), limit.value).is_none(),
                    "duplicate limit key in shared/limits/limits.json: {}",
                    limit.key
                );
                let expected = defaults.get(limit.key.as_str()).unwrap_or_else(|| {
                    panic!(
                        "shared/limits/limits.json key {} is missing from apps/api/src/limits.rs",
                        limit.key
                    )
                });
                assert_eq!(
                    limit.value, *expected,
                    "shared/limits/limits.json value for {} drifted from API constant",
                    limit.key
                );
                match limit.key.as_str() {
                    "profiles.usernameMaxCharacters" => {
                        assert_eq!(limit.min, Some(accounts::USERNAME_MIN as i64));
                    }
                    "profiles.customEmojiNameMaxCharacters" => {
                        assert_eq!(limit.min, Some(emojis::NAME_MIN as i64));
                    }
                    _ => assert_eq!(limit.min, None, "unexpected min on {}", limit.key),
                }
            }
        }
        for key in defaults.keys() {
            assert!(
                seen.contains_key(key),
                "apps/api/src/limits.rs key {key} is missing from shared/limits/limits.json"
            );
        }
    }

    #[tokio::test]
    async fn limits_endpoint_returns_live_overrides_and_cache_header() {
        let mut config = Config::test(false);
        config.space_limits = spaces::Limits {
            owned_spaces: 42,
            total_spaces: 250,
            channels_per_space: 150,
        };
        config.screen_shares = 4;
        let state = AppState::new(config, Arc::new(Cloudflare::new()));
        let response = app(state)
            .oneshot(Request::get("/api/limits").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(
            response.headers().get(CACHE_CONTROL),
            Some(&HeaderValue::from_static("public, max-age=300"))
        );
        let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["schemaVersion"], SCHEMA_VERSION);
        assert_eq!(body["values"]["spaces.ownedPerAccount"], 42);
        assert_eq!(body["values"]["spaces.totalPerAccount"], 250);
        assert_eq!(body["values"]["spaces.channelsPerSpace"], 150);
        assert_eq!(body["values"]["voice.maxScreenShares"], 4);
        assert_eq!(body["values"]["messages.maxCharacters"], 4000);
        assert_eq!(body["values"]["profiles.pictureMaxBytes"], 5 * 1024 * 1024);
    }
}
