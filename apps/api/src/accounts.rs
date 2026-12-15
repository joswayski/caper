//! Provider-neutral account persistence. Database errors must be logged without parameters or PII.
use serde::Serialize;
use sqlx::{FromRow, PgPool};
use std::collections::HashSet;

use crate::RuntimeEnvironment;

pub(crate) const USERNAME_MIN: usize = 3;
pub(crate) const USERNAME_MAX: usize = 32;

pub(crate) fn valid_username(username: &str) -> bool {
    (USERNAME_MIN..=USERNAME_MAX).contains(&username.len())
        && username
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

#[derive(Clone, Debug, Default)]
pub(crate) struct DebugUsers(HashSet<String>);

impl DebugUsers {
    pub(crate) fn from_env(environment: &RuntimeEnvironment) -> Self {
        Self(
            environment
                .get("DEBUG_USERS")
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|username| !username.is_empty())
                .map(str::to_ascii_lowercase)
                .collect(),
        )
    }

    pub(crate) fn contains(&self, username: Option<&str>) -> bool {
        username.is_some_and(|username| self.0.contains(&username.to_ascii_lowercase()))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ReservedUsernames(HashSet<String>);

impl Default for ReservedUsernames {
    fn default() -> Self {
        Self(
            [
                "caper",
                "capers",
                "admin",
                "admins",
                "administrator",
                "administrators",
                "mod",
                "mods",
                "moderator",
                "moderators",
                "support",
                "feedback",
                "security",
                "staff",
                "official",
                "system",
                "team",
                "trust",
                "safety",
                "caper_support",
                "caper_feedback",
                "jose",
                "caperchat",
                "aaron",
                "joswayski",
                "grok",
                // Special @mentions; an account with these names could never be mentioned.
                "everyone",
                "here",
            ]
            .map(str::to_owned)
            .into(),
        )
    }
}

impl ReservedUsernames {
    pub(crate) fn from_env(environment: &RuntimeEnvironment) -> Self {
        let mut reserved = Self::default();
        if let Some(extra) = environment.get("RESERVED_USERNAMES") {
            reserved.0.extend(
                extra
                    .split(',')
                    .map(str::trim)
                    .filter(|username| !username.is_empty())
                    .map(str::to_ascii_lowercase),
            );
        }
        reserved
    }

    pub(crate) fn contains(&self, username: &str) -> bool {
        self.0.contains(&username.to_ascii_lowercase())
    }
}

#[derive(Clone, Debug, FromRow)]
pub struct User {
    pub id: i64,
    pub external_id: String,
    pub avatar_id: i16,
    /// Custom picture shown instead of the saved mascot, if any.
    pub avatar_asset: Option<String>,
    pub email: Option<String>,
    pub username: Option<String>,
    pub display_name: Option<String>,
    #[sqlx(default)]
    pub country: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicAccount<'a> {
    pub id: &'a str,
    pub avatar_id: i16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar_asset: Option<&'a str>,
    pub username: Option<&'a str>,
    pub display_name: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OwnAccount<'a> {
    #[serde(flatten)]
    account: PublicAccount<'a>,
    debug_enabled: bool,
}

impl User {
    pub fn public(&self) -> PublicAccount<'_> {
        PublicAccount {
            id: &self.external_id,
            avatar_id: self.avatar_id,
            avatar_asset: self.avatar_asset.as_deref(),
            username: self.username.as_deref(),
            display_name: self.display_name.as_deref(),
        }
    }

    pub(crate) fn own(&self, debug_users: &DebugUsers) -> OwnAccount<'_> {
        OwnAccount {
            account: self.public(),
            debug_enabled: debug_users.contains(self.username.as_deref()),
        }
    }

    pub fn onboarded(&self) -> bool {
        self.username.is_some() && self.display_name.is_some()
    }
}

pub async fn set_profile(
    pool: &PgPool,
    user_id: i64,
    username: &str,
    display_name: &str,
) -> Result<Option<User>, sqlx::Error> {
    sqlx::query_as(
        "UPDATE public.users SET username = $2, display_name = $3, updated_at = now()
         WHERE id = $1 AND deleted_at IS NULL
         RETURNING id, external_id, avatar_id, avatar_asset, email, username, display_name, country",
    )
    .bind(user_id)
    .bind(username.trim().to_ascii_lowercase())
    .bind(display_name.trim())
    .fetch_optional(pool)
    .await
}

pub async fn load(pool: &PgPool, user_id: i64) -> Result<Option<User>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, external_id, avatar_id, avatar_asset, email, username, display_name, country
         FROM public.users WHERE id = $1 AND deleted_at IS NULL",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

/// The quick-reaction bar for an account with no reactions of its own.
pub(crate) const DEFAULT_QUICK_REACTIONS: [&str; 3] = ["👍", "❤️", "😂"];

/// Fills up to three quick reactions with [`DEFAULT_QUICK_REACTIONS`].
pub(crate) fn fill_default_quick_reactions(emoji: &mut Vec<String>) {
    for default in DEFAULT_QUICK_REACTIONS {
        if emoji.len() < 3 && !emoji.iter().any(|used| used == default) {
            emoji.push(default.to_owned());
        }
    }
}

/// An account's three most used Unicode reactions in the last 30 days, counting
/// each message once (toggling one reaction on and off is one use) and breaking
/// ties by the most recent. Defaults fill the rest, so there are always three.
/// Custom emoji stay in the picker: one can be removed or lose its space.
#[cfg(test)]
pub(crate) async fn quick_reactions(
    connection: &mut sqlx::PgConnection,
    user_id: i64,
) -> Result<Vec<String>, sqlx::Error> {
    let mut emoji: Vec<String> = sqlx::query_scalar(
        "SELECT emoji FROM public.message_reactions
         WHERE user_id = $1 AND created_at > now() - interval '30 days' AND emoji NOT LIKE 'custom:%'
         GROUP BY emoji ORDER BY count(DISTINCT message_id) DESC, max(created_at) DESC LIMIT 3",
    )
    .bind(user_id)
    .fetch_all(connection)
    .await?;
    fill_default_quick_reactions(&mut emoji);
    Ok(emoji)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn environment(value: &str) -> RuntimeEnvironment {
        RuntimeEnvironment::from_values_for_test([("DEBUG_USERS", value)])
    }

    #[test]
    fn debug_users_are_trimmed_and_matched_exactly_without_case_sensitivity() {
        let users = DebugUsers::from_env(&environment(" Alice,BOB , carol "));
        assert!(users.contains(Some("alice")));
        assert!(users.contains(Some("Bob")));
        assert!(users.contains(Some("CAROL")));
        assert!(!users.contains(Some("ali")));
        assert!(!users.contains(Some("alice2")));
        assert!(!users.contains(None));
    }

    #[test]
    fn absent_blank_and_wildcard_values_enable_nobody() {
        assert!(!DebugUsers::from_env(&RuntimeEnvironment::default()).contains(Some("alice")));
        assert!(!DebugUsers::from_env(&environment(" ,  ,")).contains(Some("alice")));
        assert!(!DebugUsers::from_env(&environment("*")).contains(Some("alice")));
    }

    #[test]
    fn reserved_names_include_defaults_and_trimmed_case_insensitive_additions() {
        let defaults = ReservedUsernames::from_env(&RuntimeEnvironment::default());
        for name in [
            "caper",
            "capers",
            "admin",
            "admins",
            "mod",
            "mods",
            "support",
            "feedback",
            "security",
            "staff",
            "jose",
            "caperchat",
            "aaron",
            "joswayski",
        ] {
            assert!(defaults.contains(name));
        }
        let configured =
            ReservedUsernames::from_env(&RuntimeEnvironment::from_values_for_test([(
                "RESERVED_USERNAMES",
                " HelpDesk, PRODUCT , ,caper",
            )]));
        for name in [
            "caper",
            "capers",
            "admin",
            "admins",
            "mod",
            "mods",
            "support",
            "feedback",
            "security",
            "staff",
            "jose",
            "caperchat",
            "aaron",
            "joswayski",
            "helpdesk",
            "product",
        ] {
            assert!(configured.contains(name));
        }
        assert!(!configured.contains("security_team"));
        assert!(!configured.contains("alice"));
    }

    #[test]
    fn own_account_always_reports_eligibility_while_public_account_does_not() {
        let user = User {
            id: 1,
            external_id: "public-id".into(),
            avatar_id: 42,
            avatar_asset: None,
            email: None,
            username: Some("alice".into()),
            display_name: Some("Alice".into()),
            country: None,
        };
        let absent = DebugUsers::from_env(&RuntimeEnvironment::default());
        let member = DebugUsers::from_env(&environment("ALICE"));
        assert_eq!(
            serde_json::to_value(user.own(&absent)).unwrap()["debugEnabled"],
            false
        );
        assert_eq!(
            serde_json::to_value(user.own(&member)).unwrap()["debugEnabled"],
            true
        );
        assert!(serde_json::to_value(user.public()).unwrap()["debugEnabled"].is_null());
    }
}
