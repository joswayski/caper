//! The space permission bits the API checks. The full list with labels is in
//! shared/permissions/permissions.json; how each account's bits are resolved is
//! in docs/media.md ("Space permissions") and the `space_permissions` and
//! `channel_permissions` SQL functions.

use crate::ApiError;
use axum::http::StatusCode;

/// Messages, thread replies, forwards into the channel and scheduled sends.
pub(crate) const SEND_MESSAGES: i64 = 1 << 1;
/// Files and GIFs on a message.
pub(crate) const ATTACH_FILES: i64 = 1 << 2;
/// Adding a reaction; removing your own is always allowed.
pub(crate) const ADD_REACTIONS: i64 = 1 << 3;
/// `@everyone` and `@here` notify; without it they stay plain text.
pub(crate) const MENTION_EVERYONE: i64 = 1 << 4;
/// Pinning and unpinning.
pub(crate) const PIN_MESSAGES: i64 = 1 << 5;
/// Deleting other people's messages.
pub(crate) const MANAGE_MESSAGES: i64 = 1 << 6;
/// Joining voice.
pub(crate) const CONNECT: i64 = 1 << 7;
/// Publishing a microphone track.
pub(crate) const SPEAK: i64 = 1 << 8;
/// Sharing a screen in a voice call. Watching one needs only Connect.
pub(crate) const STREAM: i64 = 1 << 9;

/// An account's bits in a channel as the channel queries select them:
/// `CASE WHEN c.space_id IS NULL THEN NULL ELSE NULLIF(channel_permissions, 0) END`.
/// `None` is a DM or group DM, or the feedback team taking part where it was
/// asked for (0 bits yet past the access check); neither is limited by bits.
pub(crate) fn holds(channel: Option<i64>, bits: i64) -> bool {
    channel.is_none_or(|held| held & bits == bits)
}

/// 403 `missing permission` unless [`holds`].
pub(crate) fn require(channel: Option<i64>, bits: i64) -> Result<(), ApiError> {
    if holds(channel, bits) {
        Ok(())
    } else {
        Err(ApiError::new(StatusCode::FORBIDDEN, "missing permission"))
    }
}

/// Every permission, and private channels without a grant.
pub(crate) const ADMINISTRATOR: i64 = 1 << 16;
/// Name, icon and the join-message channel.
pub(crate) const MANAGE_SPACE: i64 = 1 << 17;
/// Roles below your own, member roles, channel overwrites and private-channel
/// grants.
pub(crate) const MANAGE_ROLES: i64 = 1 << 18;
/// Create, edit, order and delete channels and categories.
pub(crate) const MANAGE_CHANNELS: i64 = 1 << 19;
/// Read invite links, pending invitations, channel overwrites and
/// private-channel grants without changing them.
pub(crate) const VIEW_SETTINGS: i64 = 1 << 20;
/// Read the space audit log.
pub(crate) const VIEW_AUDIT_LOG: i64 = 1 << 21;
/// Invite links and invitations by username.
pub(crate) const CREATE_INVITES: i64 = 1 << 22;
/// Revoke and regenerate invite links, the vanity link, and pending invitations.
pub(crate) const MANAGE_INVITES: i64 = 1 << 23;
/// Remove a member ranked below you, which also bars them from rejoining by link.
pub(crate) const REMOVE_MEMBERS: i64 = 1 << 24;
/// Add custom emoji, and rename or remove the ones you added.
pub(crate) const CREATE_EXPRESSIONS: i64 = 1 << 25;
/// Rename or remove anyone's custom emoji, and change emoji sharing.
pub(crate) const MANAGE_EXPRESSIONS: i64 = 1 << 26;

/// The bits a channel overwrite can allow or deny (bits 0-9).
pub(crate) const CHANNEL_MASK: i64 = (1 << 10) - 1;
/// Every bit a role can carry: the channel bits and bits 16-26.
pub(crate) const ROLE_MASK: i64 = CHANNEL_MASK | (((1 << 27) - 1) & !((1 << 16) - 1));
/// What @everyone holds until someone edits it.
pub(crate) const EVERYONE_DEFAULT: i64 = 33555391;
/// What the space owner holds: every bit a JSON number keeps exactly.
pub(crate) const ALL: i64 = (1 << 53) - 1;

/// A role template from shared/permissions/permissions.json.
pub(crate) fn template(key: &str) -> Option<(&'static str, i64)> {
    static TEMPLATES: std::sync::LazyLock<Vec<(String, String, i64)>> =
        std::sync::LazyLock::new(|| {
            let file: serde_json::Value = serde_json::from_str(include_str!(
                "../../../../shared/permissions/permissions.json"
            ))
            .expect("permissions.json parses");
            file["templates"]
                .as_array()
                .expect("templates")
                .iter()
                .map(|t| {
                    (
                        t["key"].as_str().unwrap().to_owned(),
                        t["name"].as_str().unwrap().to_owned(),
                        t["permissions"].as_str().unwrap().parse().unwrap(),
                    )
                })
                .collect()
        });
    TEMPLATES
        .iter()
        .find(|(k, _, _)| k == key)
        .map(|(_, name, bits)| (name.as_str(), *bits))
}

/// Tests only: from now on `account` lacks `bits` in every channel, on top of
/// whatever `channel_permissions` resolves; 0 gives them back. Wraps the
/// function in place, so every query that calls it by name sees the change.
#[cfg(test)]
pub(crate) async fn withhold_for_test(pool: &sqlx::PgPool, account: i64, bits: i64) {
    use sqlx::Executor;
    pool.execute(
        "DO $$ BEGIN
           IF to_regprocedure('public.channel_permissions_resolved(bigint,bigint)') IS NULL THEN
             CREATE TABLE public.test_withheld_permissions(account bigint PRIMARY KEY, bits bigint NOT NULL);
             ALTER FUNCTION public.channel_permissions(bigint,bigint) RENAME TO channel_permissions_resolved;
             CREATE FUNCTION public.channel_permissions(channel bigint, account bigint) RETURNS bigint
             LANGUAGE sql STABLE AS 'SELECT public.channel_permissions_resolved(channel, account)
               & ~COALESCE((SELECT w.bits FROM public.test_withheld_permissions w WHERE w.account = $2), 0)';
           END IF;
         END $$",
    )
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO public.test_withheld_permissions(account,bits) VALUES($1,$2)
         ON CONFLICT (account) DO UPDATE SET bits=EXCLUDED.bits",
    )
    .bind(account)
    .bind(bits)
    .execute(pool)
    .await
    .unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_file_matches_the_api() {
        let file: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../shared/permissions/permissions.json"
        ))
        .unwrap();
        let bit = |key: &str| {
            let entry = file["permissions"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["key"] == key)
                .unwrap_or_else(|| panic!("{key} missing"));
            1i64 << entry["bit"].as_i64().unwrap()
        };
        for (key, value) in [
            ("VIEW_CHANNEL", 1),
            ("SEND_MESSAGES", SEND_MESSAGES),
            ("ATTACH_FILES", ATTACH_FILES),
            ("ADD_REACTIONS", ADD_REACTIONS),
            ("MENTION_EVERYONE", MENTION_EVERYONE),
            ("PIN_MESSAGES", PIN_MESSAGES),
            ("MANAGE_MESSAGES", MANAGE_MESSAGES),
            ("CONNECT", CONNECT),
            ("SPEAK", SPEAK),
            ("STREAM", STREAM),
            ("ADMINISTRATOR", ADMINISTRATOR),
            ("MANAGE_SPACE", MANAGE_SPACE),
            ("MANAGE_ROLES", MANAGE_ROLES),
            ("MANAGE_CHANNELS", MANAGE_CHANNELS),
            ("VIEW_SETTINGS", VIEW_SETTINGS),
            ("VIEW_AUDIT_LOG", VIEW_AUDIT_LOG),
            ("CREATE_INVITES", CREATE_INVITES),
            ("MANAGE_INVITES", MANAGE_INVITES),
            ("REMOVE_MEMBERS", REMOVE_MEMBERS),
            ("CREATE_EXPRESSIONS", CREATE_EXPRESSIONS),
            ("MANAGE_EXPRESSIONS", MANAGE_EXPRESSIONS),
        ] {
            assert_eq!(bit(key), value, "{key}");
        }
        let every: i64 = file["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| 1i64 << p["bit"].as_i64().unwrap())
            .fold(0, |a, b| a | b);
        assert_eq!(every & !ROLE_MASK, 0, "a listed bit is outside ROLE_MASK");
        let channel: i64 = file["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["scope"] == "channel")
            .map(|p| 1i64 << p["bit"].as_i64().unwrap())
            .fold(0, |a, b| a | b);
        assert_eq!(channel, CHANNEL_MASK);
        assert_eq!(file["channelMask"], CHANNEL_MASK.to_string());
        assert_eq!(file["everyoneDefault"], EVERYONE_DEFAULT.to_string());
        // Templates never include Administrator and only carry listed bits.
        for key in ["admin", "moderator", "readOnlyAdmin"] {
            let (_, bits) = template(key).unwrap();
            assert_eq!(bits & ADMINISTRATOR, 0, "{key}");
            assert_eq!(bits & !every, 0, "{key}");
        }
        assert_eq!(template("admin").unwrap().1, every & !ADMINISTRATOR);
    }
}
