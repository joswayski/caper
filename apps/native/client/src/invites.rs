//! Shareable space invite links (`https://caper.chat/invite/<code>`): the API
//! shapes, the pasted-link parser and the owner list's wording, shared with
//! web's invite page and settings.
use crate::model::{Inviter, Member, Space};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use url::Url;

/// The invite-list label for `friendly_error`'s sentences for "user already
/// in space" and "user already invited", so the row can't be retried.
pub fn redundant_invitation(error: &str) -> Option<&'static str> {
    match error {
        "This person is already in the space." => Some("Member"),
        "This person already has a pending invitation." => Some("Invited"),
        _ => None,
    }
}

/// Web's confirmation after inviting someone to a space or a private channel.
pub const INVITATION_SENT: &str = "Invitation sent. They must accept before joining.";

/// Web's check before inviting: someone already a member or already invited.
pub fn invite_error(
    username: &str,
    members: &[Member],
    invitations: &[Member],
    channel: bool,
) -> Option<&'static str> {
    if members.iter().any(|member| member.username == username) {
        Some(if channel {
            "This person already has access to this channel."
        } else {
            "This person is already in the space."
        })
    } else if invitations.iter().any(|member| member.username == username) {
        Some("This person already has a pending invitation.")
    } else {
        None
    }
}

/// Web's wording for the server's member and invitation errors.
pub fn admin_error(error: String) -> String {
    match error.as_str() {
        "user not found" => "User not found. Check the username and try again.".into(),
        "user already in space" => "This person is already in the space.".into(),
        "user already in channel" => "This person already has access to this channel.".into(),
        "user already invited" => "This person already has a pending invitation.".into(),
        "invalid username" => "Use 3–32 lowercase letters, numbers, or underscores.".into(),
        _ => error,
    }
}

/// "Expire after" units; `Never` sends no expiry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExpiryUnit {
    Minutes,
    Hours,
    Days,
    Never,
}

pub const EXPIRY_UNITS: [(ExpiryUnit, &str); 4] = [
    (ExpiryUnit::Minutes, "minutes"),
    (ExpiryUnit::Hours, "hours"),
    (ExpiryUnit::Days, "days"),
    (ExpiryUnit::Never, "Never"),
];
/// Thirty days from creation.
pub const DEFAULT_EXPIRY: (&str, ExpiryUnit) = ("30", ExpiryUnit::Days);
/// The API's bounds: one minute to a year, and at most 10,000 uses.
const MAX_AGE_SECONDS: std::ops::RangeInclusive<u64> = 60..=31_536_000;
const MAX_USES: std::ops::RangeInclusive<u64> = 1..=10_000;
pub const EXPIRY_ERROR: &str = "Expiry must be between 1 minute and 365 days.";
pub const USES_ERROR: &str = "Max uses must be a whole number from 1 to 10,000.";

fn whole_number(text: &str) -> Option<u64> {
    let text = text.trim();
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    // Saturates: an absurdly long number is simply out of range.
    Some(text.parse().unwrap_or(u64::MAX))
}

/// "Expire after" as the API's `maxAge` seconds; `None` never expires.
pub fn expiry_seconds(amount: &str, unit: ExpiryUnit) -> Result<Option<u32>, &'static str> {
    let unit_seconds = match unit {
        ExpiryUnit::Never => return Ok(None),
        ExpiryUnit::Minutes => 60,
        ExpiryUnit::Hours => 3_600,
        ExpiryUnit::Days => 86_400,
    };
    whole_number(amount)
        .map(|amount| amount.saturating_mul(unit_seconds))
        .filter(|seconds| MAX_AGE_SECONDS.contains(seconds))
        .map(|seconds| Some(seconds as u32))
        .ok_or(EXPIRY_ERROR)
}

/// "Max uses"; empty means no limit.
pub fn max_uses(text: &str) -> Result<Option<u32>, &'static str> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    whole_number(text)
        .filter(|uses| MAX_USES.contains(uses))
        .map(|uses| Some(uses as u32))
        .ok_or(USES_ERROR)
}

pub const INVALID_LINK: &str = "This invite link is invalid or has expired.";

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct NamedChannel {
    pub name: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct LinkChannel {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SpaceName {
    pub name: String,
    /// The official Caper space: the preview shows an Official pill.
    #[serde(default)]
    pub official: bool,
    /// The space's custom icon; old servers omit it.
    #[serde(default)]
    pub icon_asset: Option<String>,
    #[serde(default)]
    pub icon_url: Option<String>,
}

impl SpaceName {
    pub fn icon(&self) -> Option<crate::pictures::Source<'_>> {
        crate::pictures::Source::new(&self.icon_asset, &self.icon_url)
    }
}

/// One live link from `GET /api/spaces/{space}/invite-links`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InviteLink {
    pub code: String,
    pub channel: Option<LinkChannel>,
    pub created_by: Inviter,
    pub uses: u32,
    pub max_uses: Option<u32>,
    pub expires_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Deserialize)]
pub struct InviteLinks {
    pub links: Vec<InviteLink>,
}

/// The public preview behind `GET /api/invites/{code}`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InvitePreview {
    pub code: String,
    pub space: SpaceName,
    pub channel: Option<NamedChannel>,
    pub inviter: Inviter,
    pub member_count: u64,
    pub expires_at: Option<String>,
    #[serde(default)]
    pub already_member: bool,
}

/// `POST /api/invites/{code}/join`. Its `joined` flag (false for an existing
/// member) is not needed: both cases open the returned space.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinedInvite {
    pub space: Space,
    pub channel_id: Option<String>,
}

/// Web's pasted-invite parser (shared/invites/code.rs): `valid_code`, and
/// `invite_code` for the code in a link on any host, `caper://invite/<code>`
/// or a bare code. Only the code is used: joins go to the configured API.
#[path = "../../../../shared/invites/code.rs"]
mod code;
pub use code::valid_code;

pub fn invite_code(input: &str) -> Option<String> {
    code::invite_code(input).map(str::to_owned)
}

pub const VANITY_NAME_ERROR: &str =
    "Use 3–32 lowercase letters, numbers or hyphens, starting and ending with a letter or number.";

/// Web's `vanityNameError`: why a typed vanity name would be refused, or `None`.
pub fn vanity_error(name: &str) -> Option<&'static str> {
    let lowercase = name
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    if !lowercase || !valid_code(name) {
        Some(VANITY_NAME_ERROR)
    } else if name.len() == 10 && !name.contains('-') {
        // Ten letters and digits read as a generated code.
        Some("A 10-character name needs a hyphen, like atlas-chat.")
    } else {
        None
    }
}

/// Web's vanity field filter: lowercase, only letters, digits and hyphens, at
/// most 32 characters.
pub fn vanity_input(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-')
        .take(32)
        .collect()
}

/// The shareable link on the configured API origin, so production reads
/// `https://caper.chat/invite/<code>`.
pub fn invite_url(base: &Url, code: &str) -> String {
    format!("{}/invite/{code}", base.origin().ascii_serialization())
}

/// "#feedback · 7 of 10 joins remaining · Expires in 6 days", or "2 uses · Never expires".
pub fn link_meta(link: &InviteLink, now: DateTime<Utc>) -> String {
    let mut parts = Vec::new();
    if let Some(channel) = &link.channel {
        parts.push(format!("#{}", channel.name));
    }
    parts.push(match link.max_uses {
        Some(max) => format!(
            "{} of {} remaining",
            grouped(u64::from(max.saturating_sub(link.uses))),
            plural(u64::from(max), "join")
        ),
        None => plural(u64::from(link.uses), "use"),
    });
    parts.push(match &link.expires_at {
        None => "Never expires".into(),
        Some(expires) => DateTime::parse_from_rfc3339(expires).map_or_else(
            |_| "Expires soon".into(),
            |expires| expires_in(expires.with_timezone(&Utc) - now),
        ),
    });
    parts.join(" · ")
}

fn expires_in(remaining: chrono::TimeDelta) -> String {
    let seconds = remaining.num_seconds();
    if seconds <= 0 {
        return "Expired".into();
    }
    // Round to whole minutes first so a fresh one-hour link reads "1 hour",
    // not "60 minutes".
    let minutes = ((seconds + 30) / 60).max(1) as u64;
    let text = if minutes >= 1_440 {
        plural((minutes + 720) / 1_440, "day")
    } else if minutes >= 60 {
        plural((minutes + 30) / 60, "hour")
    } else {
        plural(minutes, "minute")
    };
    format!("Expires in {text}")
}

/// The invite page's sentence: "Maya invited you to #feedback." (or "Maya
/// invited you."), with the byte ranges of the name and channel, which
/// clients emphasise as web does.
pub fn invited_line(p: &InvitePreview) -> (String, Vec<std::ops::Range<usize>>) {
    let name = &p.inviter.display_name;
    let mut line = format!("{name} invited you");
    let mut strong = Vec::with_capacity(2);
    strong.push(0..name.len());
    if let Some(channel) = &p.channel {
        line.push_str(" to ");
        let start = line.len();
        line.push('#');
        line.push_str(&channel.name);
        strong.push(start..line.len());
    }
    line.push('.');
    (line, strong)
}

/// Web's `alreadyMemberLabel` for members ("You’re already a member, along
/// with 3 others"), else "7 members".
pub fn members_line(p: &InvitePreview) -> String {
    let others = p.member_count.saturating_sub(1);
    match (p.already_member, others) {
        (false, _) => plural(p.member_count, "member"),
        (true, 0) => "You\u{2019}re already a member".into(),
        (true, 1) => "You\u{2019}re already a member, along with 1 other".into(),
        (true, n) => format!(
            "You\u{2019}re already a member, along with {} others",
            grouped(n)
        ),
    }
}

/// "1 member", "3 members".
pub fn plural(count: u64, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{} {noun}s", grouped(count))
    }
}

/// "10,000"
fn grouped(count: u64) -> String {
    let digits = count.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Generated from web; every client runs them (shared/invites/invite-cases.json).
    #[test]
    fn vanity_names_follow_web_and_the_api() {
        for name in ["atlasos", "my-crew", "abc", "atlas-chat"] {
            assert_eq!(vanity_error(name), None, "{name}");
        }
        for name in [
            "ab",
            "-atlas",
            "atlas-",
            "AtlasOS",
            "atlas_os",
            "abcdefghij",
        ] {
            assert!(vanity_error(name).is_some(), "{name}");
        }
        assert_eq!(vanity_input(" Atlas_OS!"), "atlasos");
        assert_eq!(vanity_input(&"a".repeat(40)).len(), 32);
    }

    #[test]
    fn invite_codes_follow_the_shared_cases() {
        let cases: serde_json::Value =
            serde_json::from_str(include_str!("../../../../shared/invites/invite-cases.json"))
                .unwrap();
        for case in cases["cases"].as_array().unwrap() {
            let input = case["input"].as_str().unwrap();
            assert_eq!(
                invite_code(input).as_deref(),
                case["code"].as_str(),
                "{input:?}"
            );
        }
    }

    #[test]
    fn links_use_the_configured_origin() {
        let production = Url::parse("https://caper.chat/").unwrap();
        assert_eq!(
            invite_url(&production, "AbC123xYz9"),
            "https://caper.chat/invite/AbC123xYz9"
        );
        let local = Url::parse("http://127.0.0.1:3001/").unwrap();
        assert_eq!(
            invite_url(&local, "AbC123xYz9"),
            "http://127.0.0.1:3001/invite/AbC123xYz9"
        );
        assert_eq!(
            invite_code(&invite_url(&local, "AbC123xYz9")).as_deref(),
            Some("AbC123xYz9")
        );
    }

    #[test]
    fn invite_json_decodes() {
        let links: InviteLinks = serde_json::from_str(
            r#"{"links":[
                {"code":"AbC123xYz9","channel":{"id":"chan00000002","name":"feedback"},
                 "createdBy":{"username":"owner","displayName":"Owner","avatarId":3},
                 "uses":3,"maxUses":10,"expiresAt":"2026-10-18T12:00:00Z","createdAt":"2026-10-11T12:00:00Z"},
                {"code":"Zz9Yy8Xx7W","channel":null,
                 "createdBy":{"username":"owner","displayName":"Owner","avatarId":3},
                 "uses":2,"maxUses":null,"expiresAt":null,"createdAt":"2026-10-11T12:00:00Z"}
            ]}"#,
        )
        .unwrap();
        assert_eq!(links.links.len(), 2);
        let first = &links.links[0];
        assert_eq!(first.channel.as_ref().unwrap().name, "feedback");
        assert_eq!(first.created_by.display_name, "Owner");
        assert_eq!((first.uses, first.max_uses), (3, Some(10)));
        assert_eq!(links.links[1].channel, None);
        assert_eq!(links.links[1].expires_at, None);

        let preview: InvitePreview = serde_json::from_str(
            r#"{"code":"AbC123xYz9","space":{"name":"Studio"},"channel":{"name":"feedback"},
                "inviter":{"username":"owner","displayName":"Owner","avatarId":3},
                "memberCount":12,"expiresAt":null,"alreadyMember":true}"#,
        )
        .unwrap();
        assert_eq!(preview.space.name, "Studio");
        assert_eq!(preview.channel.as_ref().unwrap().name, "feedback");
        assert_eq!(preview.inviter.display_name, "Owner");
        assert_eq!(preview.member_count, 12);
        assert!(preview.already_member);
        assert_eq!(
            members_line(&preview),
            "You\u{2019}re already a member, along with 11 others"
        );
        let mut preview = preview;
        preview.inviter.display_name = "Zoë".into();
        let (line, strong) = invited_line(&preview);
        assert_eq!(line, "Zoë invited you to #feedback.");
        let strong: Vec<_> = strong.into_iter().map(|r| &line[r]).collect();
        assert_eq!(strong, ["Zoë", "#feedback"]);
        preview.member_count = 2;
        assert_eq!(
            members_line(&preview),
            "You\u{2019}re already a member, along with 1 other"
        );
        preview.member_count = 1;
        assert_eq!(members_line(&preview), "You\u{2019}re already a member");
        preview.already_member = false;
        preview.channel = None;
        assert_eq!(members_line(&preview), "1 member");
        assert_eq!(invited_line(&preview).0, "Zoë invited you.");

        let joined: JoinedInvite = serde_json::from_str(
            r#"{"space":{"id":"space0000001","name":"Studio","ownerId":"owner01"},
                "channelId":null,"joined":false}"#,
        )
        .unwrap();
        assert_eq!(joined.space.id, "space0000001");
        assert_eq!(joined.space.owner_id, "owner01");
        assert!(joined.space.inviter.is_none());
        assert_eq!(joined.channel_id, None);
    }

    #[test]
    fn meta_lines_match_web() {
        let now = DateTime::parse_from_rfc3339("2026-10-11T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let mut link = InviteLink {
            code: "AbC123xYz9".into(),
            channel: Some(LinkChannel {
                id: "chan00000002".into(),
                name: "feedback".into(),
            }),
            created_by: Inviter {
                admin: false,
                avatar_id: None,
                avatar_asset: None,
                avatar_url: None,
                username: "owner".into(),
                display_name: "Owner".into(),
            },
            uses: 3,
            max_uses: Some(10),
            expires_at: Some("2026-10-17T13:00:00Z".into()),
            created_at: "2026-10-10T13:00:00Z".into(),
        };
        assert_eq!(
            link_meta(&link, now),
            "#feedback · 7 of 10 joins remaining · Expires in 6 days"
        );
        link.uses = 11;
        assert!(link_meta(&link, now).contains("0 of 10 joins remaining"));
        link.channel = None;
        link.max_uses = None;
        link.uses = 2;
        link.expires_at = None;
        assert_eq!(link_meta(&link, now), "2 uses · Never expires");
        link.uses = 1;
        link.expires_at = Some("2026-10-11T12:59:59Z".into());
        assert_eq!(link_meta(&link, now), "1 use · Expires in 1 hour");
        link.expires_at = Some("2026-10-11T12:29:50Z".into());
        assert_eq!(link_meta(&link, now), "1 use · Expires in 30 minutes");
        link.expires_at = Some("2026-10-18T11:59:59Z".into());
        assert_eq!(link_meta(&link, now), "1 use · Expires in 7 days");
        link.expires_at = Some("2026-10-11T18:00:00Z".into());
        assert_eq!(link_meta(&link, now), "1 use · Expires in 6 hours");
        link.expires_at = Some("2026-10-11T11:00:00Z".into());
        assert_eq!(link_meta(&link, now), "1 use · Expired");
    }

    #[test]
    fn expiry_and_max_uses_are_free_form_within_the_api_bounds() {
        assert_eq!(
            expiry_seconds(DEFAULT_EXPIRY.0, DEFAULT_EXPIRY.1),
            Ok(Some(2_592_000))
        );
        assert_eq!(expiry_seconds(" 90 ", ExpiryUnit::Minutes), Ok(Some(5_400)));
        assert_eq!(expiry_seconds("1", ExpiryUnit::Minutes), Ok(Some(60)));
        assert_eq!(
            expiry_seconds("365", ExpiryUnit::Days),
            Ok(Some(31_536_000))
        );
        assert_eq!(expiry_seconds("", ExpiryUnit::Never), Ok(None));
        for (amount, unit) in [
            ("0", ExpiryUnit::Minutes),
            ("", ExpiryUnit::Hours),
            ("366", ExpiryUnit::Days),
            ("8761", ExpiryUnit::Hours),
            ("1.5", ExpiryUnit::Days),
            ("-1", ExpiryUnit::Days),
            ("99999999999999999999999", ExpiryUnit::Days),
        ] {
            assert_eq!(expiry_seconds(amount, unit), Err(EXPIRY_ERROR), "{amount}");
        }
        assert_eq!(max_uses(""), Ok(None));
        assert_eq!(max_uses(" 7 "), Ok(Some(7)));
        assert_eq!(max_uses("10000"), Ok(Some(10_000)));
        for text in ["0", "10001", "2.5", "abc", "-3", "1,000"] {
            assert_eq!(max_uses(text), Err(USES_ERROR), "{text}");
        }
    }

    #[test]
    fn plurals() {
        assert_eq!(plural(1, "member"), "1 member");
        assert_eq!(plural(0, "member"), "0 members");
        assert_eq!(plural(12, "member"), "12 members");
        assert_eq!(plural(10_000, "use"), "10,000 uses");
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(grouped(999), "999");
    }
}
