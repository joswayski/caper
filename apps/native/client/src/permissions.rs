//! Space permissions on the desktop clients: the bits, labels and role
//! templates from `shared/permissions/permissions.json`, the fallback used
//! before a server sends bits, the three-state channel overwrite toggle and
//! the audit log's sentences. Clients never resolve permissions themselves:
//! they test the bits the API sends (docs/media.md, "Space permissions").

use crate::model::{AuditChange, AuditEntry, Overwrite};
use serde::{Deserialize, Deserializer};
use std::sync::OnceLock;

pub const VIEW_CHANNEL: u64 = 1 << 0;
pub const SEND_MESSAGES: u64 = 1 << 1;
pub const ATTACH_FILES: u64 = 1 << 2;
pub const ADD_REACTIONS: u64 = 1 << 3;
pub const MENTION_EVERYONE: u64 = 1 << 4;
pub const PIN_MESSAGES: u64 = 1 << 5;
pub const MANAGE_MESSAGES: u64 = 1 << 6;
pub const CONNECT: u64 = 1 << 7;
pub const SPEAK: u64 = 1 << 8;
pub const STREAM: u64 = 1 << 9;
pub const ADMINISTRATOR: u64 = 1 << 16;
pub const MANAGE_SPACE: u64 = 1 << 17;
pub const MANAGE_ROLES: u64 = 1 << 18;
pub const MANAGE_CHANNELS: u64 = 1 << 19;
pub const VIEW_SETTINGS: u64 = 1 << 20;
pub const VIEW_AUDIT_LOG: u64 = 1 << 21;
pub const CREATE_INVITES: u64 = 1 << 22;
pub const MANAGE_INVITES: u64 = 1 << 23;
pub const REMOVE_MEMBERS: u64 = 1 << 24;
pub const CREATE_EXPRESSIONS: u64 = 1 << 25;
pub const MANAGE_EXPRESSIONS: u64 = 1 << 26;

/// Any of these opens Space settings.
pub const SETTINGS: u64 = MANAGE_SPACE
    | MANAGE_ROLES
    | MANAGE_CHANNELS
    | VIEW_SETTINGS
    | VIEW_AUDIT_LOG
    | CREATE_INVITES
    | MANAGE_INVITES
    | REMOVE_MEMBERS;
/// Any of these opens Channel settings.
pub const CHANNEL_SETTINGS: u64 = MANAGE_CHANNELS | MANAGE_ROLES | VIEW_SETTINGS;
/// Any of these shows invite links and pending invitations.
pub const INVITE_SETTINGS: u64 = VIEW_SETTINGS | CREATE_INVITES | MANAGE_INVITES;

/// What the owner holds: every bit a JSON number keeps exactly.
pub const ALL: u64 = (1 << 53) - 1;
/// The `@everyone` role's bits in a new space.
pub const EVERYONE_DEFAULT: u64 = 33_555_391;
/// The bits a channel overwrite can allow or deny.
pub const CHANNEL_MASK: u64 = 1023;

/// Replaces the composer in a channel without Send messages.
pub const SEND_DENIED: &str = "You don't have permission to send messages in this channel.";
/// [`SEND_DENIED`] for the app-review account, which only reads spaces it
/// doesn't own.
pub const REVIEW_SEND_DENIED: &str = "We got complaints from a few people, so this review account can only read spaces it doesn't own. Create your own space to test sending messages.";

/// The line that replaces the composer without Send messages, for an
/// account flagged `reviewAccount` or not.
pub fn send_denied(review_account: bool) -> &'static str {
    if review_account {
        REVIEW_SEND_DENIED
    } else {
        SEND_DENIED
    }
}
/// Voice's join button without Connect.
pub const CONNECT_DENIED: &str = "You don't have permission to join voice in this channel.";
/// The microphone button without Speak.
pub const SPEAK_DENIED: &str = "You don't have permission to speak in this channel.";
/// Under the Roles list.
pub const ROLES_NOTE: &str = "People get every permission of each role they hold. You can only edit roles below your highest role.";
/// Above a channel's permission overwrites.
pub const OVERWRITES_NOTE: &str =
    "Overwrites change what a role or person can do in this channel only.";
/// Confirming a role's deletion.
pub const DELETE_ROLE_NOTE: &str =
    "Everyone who holds it loses it, along with its channel permissions.";

/// The shared list, embedded so every build carries the same labels.
const JSON: &str = include_str!("../../../../shared/permissions/permissions.json");

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Channel,
    Space,
}

/// One permission as clients show it.
#[derive(Clone, Debug, Deserialize)]
pub struct Permission {
    pub key: String,
    pub bit: u32,
    pub scope: Scope,
    pub label: String,
    pub description: String,
}

impl Permission {
    pub fn flag(&self) -> u64 {
        1 << self.bit
    }
}

/// A starting point for a new role.
#[derive(Clone, Debug, Deserialize)]
pub struct Template {
    pub key: String,
    pub name: String,
    pub description: String,
    #[serde(deserialize_with = "bits")]
    pub permissions: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub permissions: Vec<Permission>,
    pub templates: Vec<Template>,
    #[serde(deserialize_with = "bits")]
    pub everyone_default: u64,
    #[serde(deserialize_with = "bits")]
    pub channel_mask: u64,
}

pub fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| serde_json::from_str(JSON).expect("permissions.json parses"))
}

/// The permissions of one scope, in the shared order.
pub fn in_scope(scope: Scope) -> impl Iterator<Item = &'static Permission> {
    catalog()
        .permissions
        .iter()
        .filter(move |permission| permission.scope == scope)
}

/// A flag's label: "Send messages".
pub fn label(flag: u64) -> &'static str {
    catalog()
        .permissions
        .iter()
        .find(|permission| permission.flag() == flag)
        .map_or("", |permission| permission.label.as_str())
}

/// Bits travel as decimal strings; numbers are accepted too.
pub fn parse(value: &str) -> Option<u64> {
    value.trim().parse().ok()
}

pub fn format(bits: u64) -> String {
    bits.to_string()
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Wire {
    Text(String),
    Number(u64),
}

fn wire(value: Wire) -> Option<u64> {
    match value {
        Wire::Text(text) => parse(&text),
        Wire::Number(number) => Some(number),
    }
}

/// `serde(deserialize_with)` for a required bits field.
pub fn bits<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    wire(Wire::deserialize(deserializer)?)
        .ok_or_else(|| serde::de::Error::custom("invalid permission bits"))
}

/// `serde(deserialize_with)` for an optional bits field: absent, null or
/// unreadable bits are `None`, so the bits held before are kept.
pub fn optional_bits<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    Ok(Option::<Wire>::deserialize(deserializer)?.and_then(wire))
}

/// The bits to use when the server sent none: the owner holds every bit,
/// anyone else the `@everyone` default.
pub fn fallback(owner: bool) -> u64 {
    if owner { ALL } else { EVERYONE_DEFAULT }
}

/// A channel overwrite's three states for one bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Deny,
    Inherit,
    Allow,
}

impl Setting {
    pub const ALL: [Self; 3] = [Self::Deny, Self::Inherit, Self::Allow];

    pub fn label(self) -> &'static str {
        match self {
            Self::Deny => "Deny",
            Self::Inherit => "Inherit",
            Self::Allow => "Allow",
        }
    }
}

impl Overwrite {
    pub fn setting(&self, flag: u64) -> Setting {
        if self.deny & flag != 0 {
            Setting::Deny
        } else if self.allow & flag != 0 {
            Setting::Allow
        } else {
            Setting::Inherit
        }
    }

    /// Sets one bit; a bit is never both allowed and denied.
    pub fn set(&mut self, flag: u64, setting: Setting) {
        self.allow &= !flag;
        self.deny &= !flag;
        match setting {
            Setting::Deny => self.deny |= flag,
            Setting::Allow => self.allow |= flag,
            Setting::Inherit => {}
        }
        self.allow &= CHANNEL_MASK;
        self.deny &= CHANNEL_MASK;
    }

    /// The "Make read-only" preset on the `@everyone` overwrite: nobody
    /// posts unless a role or person is allowed to.
    pub fn make_read_only(&mut self) {
        self.set(SEND_MESSAGES, Setting::Deny);
    }

    pub fn is_empty(&self) -> bool {
        self.allow == 0 && self.deny == 0
    }
}

/// Category filters offered in audit log views, matching the API's `action` shortcuts.
pub const AUDIT_CATEGORIES: [(&str, &str); 8] = [
    ("", "All events"),
    ("members", "Members"),
    ("channels", "Channels"),
    ("roles", "Roles"),
    ("invites", "Invites"),
    ("emoji", "Emoji"),
    ("messages", "Messages"),
    ("space", "Space"),
];

fn hash_name(target: &str) -> String {
    if target.starts_with('#') {
        target.to_owned()
    } else {
        format!("#{target}")
    }
}

fn on_off(value: &serde_json::Value) -> &'static str {
    match value {
        serde_json::Value::Bool(true) => "On",
        serde_json::Value::String(s) if s == "true" || s == "on" => "On",
        _ => "Off",
    }
}

/// "Alice updated role Moderator".
pub fn audit_sentence(entry: &AuditEntry) -> String {
    let actor = if entry.actor.display_name.is_empty() {
        if entry.actor.username.is_empty() {
            "Someone"
        } else {
            entry.actor.username.as_str()
        }
    } else {
        entry.actor.display_name.as_str()
    };
    let target = entry.target_name.as_deref().unwrap_or("");
    let what = match entry.action.as_str() {
        "role.create" => format!("created role {target}"),
        "role.update" => format!("updated role {target}"),
        "role.delete" => format!("deleted role {target}"),
        "role.order" => "reordered roles".to_owned(),
        "member.join" => {
            let via = entry
                .changes
                .iter()
                .find(|c| c.key == "via")
                .and_then(|c| c.new.as_str());
            match via {
                Some("vanity") => "joined the space via vanity link".to_owned(),
                Some("invite") => "joined the space via invite link".to_owned(),
                _ => "joined the space".to_owned(),
            }
        }
        "member.leave" => "left the space".to_owned(),
        "member.invite" => format!("invited {target}"),
        "member.invite.cancel" => format!("cancelled invitation for {target}"),
        "member.roles" => format!("changed roles for {target}"),
        "member.remove" => format!("removed {target}"),
        "channel.overwrite" => format!("changed permissions in {}", hash_name(target)),
        "channel.create" => format!("created channel {}", hash_name(target)),
        "channel.update" => format!("updated channel {}", hash_name(target)),
        "channel.delete" => format!("deleted channel {}", hash_name(target)),
        "channel.category" => format!("moved channel {}", hash_name(target)),
        "channel.member.invite" => format!("invited to {}", hash_name(target)),
        "channel.member.remove" => format!("removed from {}", hash_name(target)),
        "channel.message.delete" => match entry.channel_name.as_deref().filter(|s| !s.is_empty()) {
            Some(ch) => format!("deleted a message by {target} in {}", hash_name(ch)),
            None => format!("deleted a message by {target}"),
        },
        "channel.message.pin" => format!("pinned a message in {}", hash_name(target)),
        "channel.message.unpin" => format!("unpinned a message in {}", hash_name(target)),
        "category.create" => format!("created category {target}"),
        "category.update" => format!("updated category {target}"),
        "category.delete" => format!("deleted category {target}"),
        "invite.create" => format!("created invite link {target}"),
        "invite.revoke" => format!("revoked invite link {target}"),
        "invite.regenerate" => format!("regenerated invite link {target}"),
        "vanity.set" => format!("set vanity link to /invite/{target}"),
        "vanity.remove" => format!("removed vanity link /invite/{target}"),
        "emoji.create" => format!("added emoji :{target}:"),
        "emoji.rename" => format!("renamed emoji to :{target}:"),
        "emoji.delete" => format!("removed emoji :{target}:"),
        "space.join_channel" => {
            if target.is_empty() || target == "None" {
                "turned off join messages".to_owned()
            } else {
                format!("set join messages to {}", hash_name(target))
            }
        }
        "space.icon.update" => "updated the space icon".to_owned(),
        "space.icon.remove" => "removed the space icon".to_owned(),
        "space.update" => {
            if entry.changes.len() == 1 && entry.changes[0].key == "emojiSharing" {
                format!(
                    "changed Emoji sharing from {} to {}",
                    on_off(&entry.changes[0].old),
                    on_off(&entry.changes[0].new)
                )
            } else {
                "updated the space".to_owned()
            }
        }
        other => {
            if target.is_empty() {
                other.to_owned()
            } else {
                format!("{other} {target}")
            }
        }
    };
    format!("{actor} {}", what.trim_end())
}

fn value_text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Null => "none".into(),
        serde_json::Value::String(text) if text.is_empty() => "none".into(),
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Array(items) if items.is_empty() => "none".into(),
        serde_json::Value::Array(items) => {
            items.iter().map(value_text).collect::<Vec<_>>().join(", ")
        }
        other => other.to_string(),
    }
}

fn value_bits(value: &serde_json::Value) -> Option<u64> {
    match value {
        serde_json::Value::Null => Some(0),
        serde_json::Value::String(text) => parse(text),
        serde_json::Value::Number(number) => number.as_u64(),
        _ => None,
    }
}

fn labels(bits: u64) -> String {
    catalog()
        .permissions
        .iter()
        .filter(|permission| bits & permission.flag() != 0)
        .map(|permission| permission.label.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// One expanded change: "Name: Mods → Moderators", or for bits
/// "Permissions: added Pin messages; removed Send messages".
pub fn change_line(change: &AuditChange) -> String {
    let key = match change.key.as_str() {
        "permissions" => "Permissions",
        "allow" => "Allowed",
        "deny" => "Denied",
        "name" => "Name",
        "color" => "Color",
        "position" => "Position",
        "roleIds" | "roles" => "Roles",
        "emojiSharing" => "Emoji sharing",
        "private" => "Private",
        "channelId" => "Channel",
        "category" => "Category",
        "via" => "Joined via",
        "code" => "Invite code",
        "vanity" => "Vanity link",
        "maxUses" => "Max uses",
        "expiresAt" => "Expires",
        "messageId" => "Message",
        "member" => "Member",
        "icon" => "Icon",
        "emoji" => "Emoji",
        other => other,
    };
    if matches!(change.key.as_str(), "permissions" | "allow" | "deny")
        && let (Some(old), Some(new)) = (value_bits(&change.old), value_bits(&change.new))
    {
        let mut parts = Vec::new();
        if new & !old != 0 {
            parts.push(format!("added {}", labels(new & !old)));
        }
        if old & !new != 0 {
            parts.push(format!("removed {}", labels(old & !new)));
        }
        if parts.is_empty() {
            parts.push("no change".into());
        }
        return format!("{key}: {}", parts.join("; "));
    }
    if change.key == "emojiSharing" {
        return format!("{key}: {} → {}", on_off(&change.old), on_off(&change.new));
    }
    if change.key == "private" {
        let yn = |v: &serde_json::Value| match v {
            serde_json::Value::Bool(true) => "Yes".to_owned(),
            serde_json::Value::Bool(false) => "No".to_owned(),
            _ => value_text(v),
        };
        return format!("{key}: {} → {}", yn(&change.old), yn(&change.new));
    }
    if change.key == "color" {
        let color = |value: &serde_json::Value| {
            value
                .as_u64()
                .map_or_else(|| value_text(value), |rgb| format!("#{rgb:06X}"))
        };
        return format!("{key}: {} → {}", color(&change.old), color(&change.new));
    }
    format!(
        "{key}: {} → {}",
        value_text(&change.old),
        value_text(&change.new)
    )
}

/// The audit entry's time in local time: "Nov 30, 2026 at 3:04 PM".
pub fn audit_time(entry: &AuditEntry) -> String {
    chrono::DateTime::parse_from_rfc3339(&entry.created_at).map_or_else(
        |_| entry.created_at.clone(),
        |at| {
            let local = at.with_timezone(&chrono::Local);
            format!(
                "{} at {}",
                crate::dates::medium(local.date_naive(), crate::dates::current()),
                local.format("%-I:%M %p")
            )
        },
    )
}

/// A role color as `#RRGGBB`.
pub fn hex(color: u32) -> String {
    format!("#{:06X}", color & 0x00FF_FFFF)
}

/// `#RRGGBB` (or `RRGGBB`) as a role color; empty clears it.
pub fn parse_hex(text: &str) -> Result<Option<u32>, &'static str> {
    let text = text.trim().trim_start_matches('#');
    if text.is_empty() {
        return Ok(None);
    }
    if text.len() != 6 {
        return Err("Use a color like #4E7835.");
    }
    u32::from_str_radix(text, 16)
        .map(Some)
        .map_err(|_| "Use a color like #4E7835.")
}

/// A few role colors to pick from, as web's swatches.
pub const SWATCHES: [u32; 8] = [
    0x77A659, 0x4CC970, 0x3BA7D9, 0x7A6FF0, 0xD96CC8, 0xE5484D, 0xF2994A, 0xE5C04A,
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AuditActor, OverwriteKind};

    #[test]
    fn constants_match_the_shared_list() {
        let catalog = catalog();
        let flags = [
            ("VIEW_CHANNEL", VIEW_CHANNEL),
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
        ];
        assert_eq!(
            catalog.permissions.len(),
            flags.len(),
            "every bit has a constant"
        );
        for (key, flag) in flags {
            let permission = catalog
                .permissions
                .iter()
                .find(|permission| permission.key == key)
                .unwrap_or_else(|| panic!("{key} is listed"));
            assert_eq!(permission.flag(), flag, "{key}");
            assert!(!permission.label.is_empty() && !permission.description.is_empty());
            assert_eq!(
                permission.scope == Scope::Channel,
                flag & CHANNEL_MASK != 0,
                "{key} scope"
            );
        }
        assert_eq!(catalog.everyone_default, EVERYONE_DEFAULT);
        assert_eq!(catalog.channel_mask, CHANNEL_MASK);
        let keys: Vec<&str> = catalog.templates.iter().map(|t| t.key.as_str()).collect();
        assert_eq!(keys, ["admin", "moderator", "readOnlyAdmin"]);
        let admin = &catalog.templates[0];
        assert_eq!(
            admin.permissions & ADMINISTRATOR,
            0,
            "Admin isn't Administrator"
        );
        assert_ne!(admin.permissions & MANAGE_ROLES, 0);
        assert_eq!(
            catalog.templates[2].permissions,
            VIEW_SETTINGS | VIEW_AUDIT_LOG
        );
        assert_eq!(label(SEND_MESSAGES), "Send messages");
    }

    #[test]
    fn fallback_is_all_for_the_owner_and_the_default_otherwise() {
        assert_eq!(fallback(true), ALL);
        assert_eq!(fallback(false), EVERYONE_DEFAULT);
        assert_ne!(EVERYONE_DEFAULT & SEND_MESSAGES, 0);
        assert_eq!(EVERYONE_DEFAULT & MANAGE_ROLES, 0);
    }

    #[test]
    fn overwrite_toggles_are_three_state() {
        let mut overwrite = Overwrite {
            kind: OverwriteKind::Role,
            id: "everyone".into(),
            allow: SEND_MESSAGES,
            deny: 0,
            name: "@everyone".into(),
        };
        assert_eq!(overwrite.setting(SEND_MESSAGES), Setting::Allow);
        assert_eq!(overwrite.setting(PIN_MESSAGES), Setting::Inherit);
        overwrite.make_read_only();
        assert_eq!(overwrite.setting(SEND_MESSAGES), Setting::Deny);
        assert_eq!((overwrite.allow, overwrite.deny), (0, SEND_MESSAGES));
        overwrite.set(SEND_MESSAGES, Setting::Inherit);
        assert!(overwrite.is_empty());
        overwrite.set(MANAGE_ROLES, Setting::Allow);
        assert!(overwrite.is_empty(), "space bits aren't channel bits");
    }

    #[test]
    fn audit_entries_read_as_sentences() {
        let entry = AuditEntry {
            id: "1".into(),
            action: "role.update".into(),
            actor: AuditActor {
                id: "u".into(),
                username: "alice".into(),
                display_name: "Alice".into(),
            },
            target_id: Some("r".into()),
            target_name: Some("Moderator".into()),
            channel_id: None,
            channel_name: None,
            changes: vec![
                AuditChange {
                    key: "permissions".into(),
                    old: serde_json::json!("2"),
                    new: serde_json::json!("32"),
                },
                AuditChange {
                    key: "name".into(),
                    old: serde_json::json!("Mods"),
                    new: serde_json::json!("Moderator"),
                },
                AuditChange {
                    key: "color".into(),
                    old: serde_json::Value::Null,
                    new: serde_json::json!(0x4E7835),
                },
            ],
            created_at: "2026-11-30T12:00:00Z".into(),
        };
        assert_eq!(audit_sentence(&entry), "Alice updated role Moderator");
        assert_eq!(
            change_line(&entry.changes[0]),
            "Permissions: added Pin messages; removed Send messages"
        );
        assert_eq!(change_line(&entry.changes[1]), "Name: Mods → Moderator");
        assert_eq!(change_line(&entry.changes[2]), "Color: none → #4E7835");
        let order = AuditEntry {
            action: "role.order".into(),
            target_name: None,
            ..entry.clone()
        };
        assert_eq!(audit_sentence(&order), "Alice reordered roles");
        let sharing = AuditEntry {
            action: "space.update".into(),
            changes: vec![AuditChange {
                key: "emojiSharing".into(),
                old: serde_json::json!(false),
                new: serde_json::json!(true),
            }],
            ..entry.clone()
        };
        assert_eq!(
            audit_sentence(&sharing),
            "Alice changed Emoji sharing from Off to On"
        );
        assert_eq!(change_line(&sharing.changes[0]), "Emoji sharing: Off → On");
        let joined = AuditEntry {
            action: "member.join".into(),
            changes: vec![AuditChange {
                key: "via".into(),
                old: serde_json::Value::Null,
                new: serde_json::json!("invite"),
            }],
            ..entry
        };
        assert_eq!(
            audit_sentence(&joined),
            "Alice joined the space via invite link"
        );
    }

    #[test]
    fn colors_round_trip() {
        assert_eq!(hex(0x4E7835), "#4E7835");
        assert_eq!(parse_hex("#4e7835"), Ok(Some(0x4E7835)));
        assert_eq!(parse_hex(" "), Ok(None));
        assert!(parse_hex("#12").is_err());
    }
}
