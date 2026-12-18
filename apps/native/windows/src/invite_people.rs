//! Invite people, as in the egui client and web's invite-only Manage
//! space: the space's invite link, prepared as the dialog opens, with Copy
//! and More invite options (Regenerate link and Deactivate link, each
//! confirmed first); the space's pending invitations with Cancel invite;
//! and "Or invite by username" with the New DM field's people suggestions.
use crate::composer::{Composer, LINE};
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::live::Live;
use crate::overlay::{
    BUTTON_ICON_W, CARD_PAD, Dialog, FIELD_PAD_X, Kind, Part, Rect, Tone, height, layout, width,
};
use crate::space_settings::{FOOTER_H, Manage};
use crate::theme::*;
use crate::{App, text};
use caper_client::invites::{self, INVITATION_SENT, InviteLink};
use caper_client::model::Member;
use caper_client::worker::{AccountOperation, AdminOperation, GroupChange};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::{DWRITE_WORD_WRAPPING_NO_WRAP, IDWriteTextFormat};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};
use windows::core::Result;

/// "Copied" reads "Copy" again after two seconds, as on web.
pub const TIMER_COPIED: usize = 17;
pub(crate) const COPIED_MS: u32 = 2_000;

const WIDTH: f32 = 480.0;
const CLOSE: f32 = 32.0;
const CONTROL_H: f32 = 38.0;
const BUTTON_H: f32 = 36.0;
const ROW_H: f32 = 48.0;
const SUGGEST_H: f32 = 44.0;
const MENU_W: f32 = 300.0;

/// `Part::Heading`s.
pub const SHARE: u8 = 0;
pub const PENDING: u8 = 1;
pub const BY_NAME: u8 = 2;
pub const CUSTOM_HEAD: u8 = 3;
/// Manage space's and Channel settings' danger zone.
pub const DANGER: u8 = 4;
/// `Part::Line`s: the link's guidance, the note without public channels,
/// the link's summary, the note without a link, why a link request
/// failed, the username rules, "Invitation sent…", the confirmation's
/// lines, and Custom links' guidance, labels and why a link wasn't made.
pub const GUIDE: u8 = 0;
pub const NO_CHANNEL: u8 = 1;
pub const SUMMARY: u8 = 2;
pub const MISSING: u8 = 3;
pub const LINK_ERROR: u8 = 4;
pub const HELP: u8 = 5;
pub const STATUS: u8 = 6;
pub const STOPS: u8 = 7;
pub const REPLACEMENT: u8 = 8;
pub const CURRENT: u8 = 9;
pub const CUSTOM_GUIDE: u8 = 10;
pub const EXPIRE_LABEL: u8 = 11;
pub const USES_LABEL: u8 = 12;
pub const OPENS_LABEL: u8 = 13;
pub const FORM_ERROR: u8 = 14;
/// Why the name wasn't saved.
pub const NAME_ERROR: u8 = 15;
/// What removing a member means, in its confirmation.
pub const REMOVAL: u8 = 16;
/// The danger zone's line, and what deleting means in its confirmation.
pub const DANGER_NOTE: u8 = 17;
pub const DELETION: u8 = 18;
/// `Part::LinkAction`s, More invite options' items.
pub const REGENERATE: u8 = 0;
pub const DEACTIVATE: u8 = 1;
pub const CUSTOM: u8 = 2;

const USERNAME_RULE: &str = "Use 3\u{2013}32 lowercase letters, numbers, or underscores.";
const REGENERATE_NOTE: &str =
    "Replaces this link with 30 days and 100 joins. The old link stops working.";

/// The open dialog's space, its links and its invitations.
pub struct InvitePeople {
    pub space: String,
    pub space_name: String,
    /// The public channel whose menu opened it: the link opens there.
    pub channel: Option<String>,
    /// The space's public channels (id, name), where links can open.
    pub public: Vec<(String, String)>,
    /// The shareable link before its code (`https://caper.chat/invite/`).
    prefix: String,
    pub default: Option<InviteLink>,
    pub links: Vec<InviteLink>,
    /// A link request is in flight (preparing, regenerating, deactivating).
    pub pending: bool,
    regenerating: bool,
    pub link_error: Option<String>,
    /// The code whose Copy reads "Copied".
    pub copied: Option<String>,
    /// More invite options is open.
    pub menu: bool,
    /// The code to regenerate (true) or deactivate, awaiting confirmation.
    pub confirm: Option<(String, bool)>,
    pub members: Vec<Member>,
    pub invitations: Vec<Member>,
    pub status: Option<&'static str>,
    /// Custom links is open: Expire after (`numbers[0]` and `unit`),
    /// Max uses (`numbers[1]`, as last seen), Opens in (`landing`, its
    /// choices open), the number field with the keyboard, and why the
    /// last link couldn't be made.
    pub settings_open: bool,
    pub numbers: [Composer; 5],
    pub seen: [Vec<u16>; 5],
    pub unit: invites::ExpiryUnit,
    pub landing: Option<String>,
    pub landing_open: bool,
    pub focus: Option<u8>,
    pub form_error: Option<String>,
    /// Manage space or Channel settings (`space_settings`), the name
    /// saved (`numbers[NAME]` holds the draft), why it wasn't, and
    /// whether a save is in flight.
    pub manage: Option<Manage>,
    pub saved: String,
    pub name_error: Option<String>,
    pub saving: bool,
    /// The member whose removal awaits confirmation (web's
    /// RemoveMemberDialog).
    pub removing: Option<String>,
    /// Deleting the space or channel awaits confirmation.
    pub deleting: bool,
    /// Manage space's vanity link (`numbers[VANITY]` holds the draft): the
    /// live name, whether it loaded, a change in flight, and why it failed.
    pub vanity: Option<String>,
    pub vanity_loaded: bool,
    pub vanity_pending: bool,
    pub vanity_error: Option<String>,
    /// Changing or turning off the live name awaits confirmation (true: off).
    pub vanity_confirm: Option<bool>,
    /// Manage space's Join messages: the public channel they post in
    /// (`None`: off), whether the choices show, a change in flight and why
    /// the last one failed.
    pub join_channel: Option<String>,
    pub join_open: bool,
    pub join_pending: bool,
    pub join_error: Option<String>,
    /// Manage space's Emoji section (`space_emoji`; `numbers[EMOJI]` holds
    /// a rename's draft).
    pub emoji: crate::space_emoji::Section,
    /// Manage space's Space icon, for those who may manage the space.
    pub icon: Option<crate::space_icon::Shown>,
    /// Your space bits, whether you own the space, your rank and account,
    /// and the space as last read: what Manage space and Channel settings
    /// offer (`space_settings`). A group's or a test's has every bit.
    pub bits: u64,
    pub owner: bool,
    pub rank: i64,
    pub me: String,
    pub detail: Option<Box<caper_client::model::SpaceDetail>>,
}

impl InvitePeople {
    pub fn new(
        space: String,
        space_name: String,
        channel: Option<String>,
        public: Vec<(String, String)>,
        prefix: String,
        members: Vec<Member>,
    ) -> Self {
        // Opens in starts on the first public channel, as web's does.
        let landing = public.first().map(|(id, _)| id.clone());
        let (amount, unit) = invites::DEFAULT_EXPIRY;
        Self {
            space,
            space_name,
            channel,
            public,
            prefix,
            default: None,
            links: Vec::new(),
            pending: false,
            regenerating: false,
            link_error: None,
            copied: None,
            menu: false,
            confirm: None,
            members,
            invitations: Vec::new(),
            status: None,
            settings_open: false,
            numbers: [
                crate::custom_links::number(amount),
                crate::custom_links::number("100"),
                Composer::default(),
                Composer::default(),
                Composer::default(),
            ],
            seen: [
                gfx::wide(amount),
                gfx::wide("100"),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            ],
            unit,
            landing,
            landing_open: false,
            focus: None,
            form_error: None,
            manage: None,
            saved: String::new(),
            name_error: None,
            saving: false,
            removing: None,
            deleting: false,
            vanity: None,
            vanity_loaded: false,
            vanity_pending: false,
            vanity_error: None,
            vanity_confirm: None,
            join_channel: None,
            join_open: false,
            join_pending: false,
            join_error: None,
            emoji: Default::default(),
            icon: None,
            bits: caper_client::permissions::ALL,
            owner: true,
            rank: i64::MAX,
            me: String::new(),
            detail: None,
        }
    }

    pub fn url(&self, code: &str) -> String {
        format!("{}{code}", self.prefix)
    }
}

/// What the worker answered for the dialog.
pub enum Answer {
    Default {
        space: String,
        request: u64,
        result: std::result::Result<InviteLink, String>,
    },
    Links {
        space: String,
        request: u64,
        result: std::result::Result<Vec<InviteLink>, String>,
    },
    Revoked {
        space: String,
        request: u64,
        code: String,
        result: std::result::Result<(), String>,
    },
    Created {
        space: String,
        request: u64,
        result: std::result::Result<InviteLink, String>,
    },
    /// The vanity link's name after a load or change.
    Vanity {
        space: String,
        result: std::result::Result<Option<String>, String>,
    },
    /// The channel join messages post in after a change (`None`: off).
    JoinChannel {
        space: String,
        result: std::result::Result<Option<String>, String>,
    },
    Invitations(Vec<Member>),
    Invited(Member),
    Cancelled(String),
    /// Manage space's and Channel settings' saves, and a private channel's
    /// members, invitations and removals.
    SpaceSaved(caper_client::model::Space),
    /// A member removed from the space.
    SpaceRemoved(String),
    /// The space or channel was deleted: the dialog closes.
    Deleted,
    ChannelSaved(caper_client::model::Channel),
    Members {
        channel: String,
        members: Vec<Member>,
        invitations: Vec<Member>,
    },
    ChannelInvited {
        channel: String,
        member: Member,
    },
    ChannelRemoved {
        channel: String,
        member: String,
    },
    /// A group's rename, add or removal finished (`live` already holds the
    /// updated group).
    Group {
        id: String,
        change: GroupChange,
        result: std::result::Result<(), String>,
    },
}

impl Dialog {
    pub fn invite_people(inviting: InvitePeople) -> Self {
        let field = Composer {
            focused: true,
            caret_on: true,
            ..Default::default()
        };
        let mut d = Self::new(Kind::InvitePeople, None, field);
        d.inviting = Some(Box::new(inviting));
        d
    }

    pub(crate) fn confirming(&self) -> bool {
        self.inviting.as_ref().is_some_and(|ip| {
            ip.confirm.is_some()
                || ip.removing.is_some()
                || ip.deleting
                || ip.vanity_confirm.is_some()
        })
    }

    pub(crate) fn invite_people_title(&self) -> String {
        if let Some((title, _)) = self.removal() {
            return title;
        }
        match self.inviting.as_deref() {
            Some(InvitePeople {
                vanity_confirm: Some(off),
                ..
            }) => if *off {
                "Turn off vanity link?"
            } else {
                "Change vanity link?"
            }
            .into(),
            Some(InvitePeople {
                confirm: Some((_, true)),
                ..
            }) => "Regenerate invite link?".into(),
            Some(InvitePeople {
                confirm: Some(_), ..
            }) => "Deactivate invite link?".into(),
            Some(InvitePeople {
                manage: Some(Manage::Space),
                ..
            }) => "Manage space".into(),
            Some(InvitePeople {
                manage: Some(Manage::Channel(_)),
                ..
            }) => "Channel settings".into(),
            Some(InvitePeople {
                manage: Some(Manage::Group(_)),
                ..
            }) => "Group settings".into(),
            Some(ip) => format!("Invite people to {}", ip.space_name),
            None => String::new(),
        }
    }

    pub(crate) fn invite_people_note(&self) -> String {
        match self.managing() {
            _ if self.confirming() => String::new(),
            Some(Manage::Space | Manage::Channel(_) | Manage::Group(_)) => String::new(),
            None => "Share a link or invite someone by username.".into(),
        }
    }

    pub(crate) fn invite_people_primary(&self) -> &'static str {
        if self.inviting.as_ref().is_some_and(|ip| ip.deleting) && self.settings_group().is_some() {
            return if self.busy {
                "Leaving\u{2026}"
            } else {
                "Leave group"
            };
        }
        if self.inviting.as_ref().is_some_and(|ip| ip.deleting) {
            return match (self.busy, self.settings_channel().is_some()) {
                (true, _) => "Deleting\u{2026}",
                (false, true) => "Delete channel",
                (false, false) => "Delete space",
            };
        }
        if self
            .inviting
            .as_ref()
            .is_some_and(|ip| ip.removing.is_some())
        {
            return if self.busy {
                "Removing\u{2026}"
            } else {
                "Remove"
            };
        }
        if let Some(off) = self.inviting.as_ref().and_then(|ip| ip.vanity_confirm) {
            return if off { "Turn off" } else { "Change link" };
        }
        match self.inviting.as_ref().and_then(|ip| ip.confirm.as_ref()) {
            Some((_, true)) => "Regenerate link",
            Some(_) => "Deactivate link",
            None if self.settings_group().is_some() => "Add",
            None => "Invite",
        }
    }

    /// Whether the primary button (or Copy and More) can be used now.
    pub(crate) fn invite_enabled(&self, part: Part) -> bool {
        let Some(ip) = self.inviting.as_deref() else {
            return false;
        };
        match part {
            Part::Primary if ip.confirm.is_some() => !ip.pending,
            Part::Copy | Part::More => !ip.pending && ip.default.is_some(),
            Part::Retry => !ip.pending,
            Part::Landing => !ip.pending && !ip.public.is_empty(),
            Part::Number(crate::custom_links::NAME) => !self.busy && self.name_editable(),
            Part::Number(crate::custom_links::VANITY) => {
                ip.vanity_loaded
                    && !ip.vanity_pending
                    && ip.bits & caper_client::permissions::MANAGE_INVITES != 0
            }
            Part::Number(crate::custom_links::EMOJI) => !ip.emoji.pending,
            Part::LinkCopy(_) => true,
            Part::LinkAction(k) => {
                k == CUSTOM || ip.bits & caper_client::permissions::MANAGE_INVITES != 0
            }
            Part::LinkRevoke(_) => {
                !ip.pending && ip.bits & caper_client::permissions::MANAGE_INVITES != 0
            }
            Part::Custom
            | Part::Number(_)
            | Part::Unit(_)
            | Part::LandingChoice(_)
            | Part::CreateLink => {
                !ip.pending && ip.bits & caper_client::permissions::CREATE_INVITES != 0
            }
            _ => !self.busy,
        }
    }

    pub fn invite_heading(&self, k: u8) -> String {
        match k {
            SHARE => "Share an invite link".into(),
            PENDING => "Pending invitations".into(),
            CUSTOM_HEAD => "Create a separate link".into(),
            DANGER => self.delete_label().into(),
            _ if self.settings_group().is_some() => format!(
                "Members \u{b7} {} of {}",
                self.inviting.as_deref().map_or(0, |ip| ip.members.len()),
                caper_client::model::GROUP_MEMBER_LIMIT
            ),
            _ if self.managing().is_some() => "Members".into(),
            _ => "Or invite by username".into(),
        }
    }

    pub fn invite_line(&self, k: u8) -> String {
        let Some(ip) = self.inviting.as_deref() else {
            return String::new();
        };
        match k {
            GUIDE => "Anyone with this link can join this space. New links allow 100 joins for 30 days.".into(),
            NO_CHANNEL => "People will join the space without opening a channel.".into(),
            SUMMARY => ip.default.as_ref().map_or_else(String::new, |l| {
                invites::link_meta(l, chrono::Utc::now())
            }),
            MISSING if ip.link_error.is_some() => "Couldn\u{2019}t prepare the invite link.".into(),
            MISSING => "No active invite link.".into(),
            LINK_ERROR => ip.link_error.clone().unwrap_or_default(),
            HELP if ip.group().is_some() => caper_client::model::GROUP_ADD_NOTE.into(),
            HELP => "3\u{2013}32 lowercase letters, numbers, or underscores. Invitations expire after 7 days.".into(),
            STATUS => ip.status.unwrap_or_default().into(),
            STOPS => "This shared URL will stop accepting new joins.".into(),
            REPLACEMENT => "The replacement allows 100 joins for 30 days.".into(),
            CUSTOM_GUIDE..=FORM_ERROR => self.custom_line(k),
 NAME_ERROR => ip.name_error.clone().unwrap_or_default(),
 REMOVAL => self.removal().map(|(_, text)| text).unwrap_or_default(),
 DANGER_NOTE | DELETION => self.deletion_line(k),
            _ => ip.confirm.as_ref().map_or_else(String::new, |(code, _)| {
                format!("Current link: {}", ip.url(code))
            }),
        }
    }

    /// The read-only link box's accessible name.
    pub fn invite_link_name(&self) -> String {
        let url = self
            .inviting
            .as_deref()
            .and_then(|ip| ip.default.as_ref().map(|l| ip.url(&l.code)));
        format!("Invite link: {}", url.unwrap_or_default())
    }

    pub fn copy_label(&self) -> &'static str {
        match self.inviting.as_deref() {
            Some(ip)
                if ip.copied.is_some()
                    && ip.copied == ip.default.as_ref().map(|l| l.code.clone()) =>
            {
                "Copied"
            }
            _ => "Copy",
        }
    }

    pub fn retry_label(&self) -> &'static str {
        if self
            .inviting
            .as_ref()
            .is_some_and(|ip| ip.link_error.is_some())
        {
            "Try again"
        } else {
            "Create another link"
        }
    }

    pub fn link_action_label(k: u8) -> &'static str {
        match k {
            REGENERATE => "Regenerate link",
            CUSTOM => "Custom links",
            _ => "Deactivate link",
        }
    }

    /// Pending invitation `k`'s row, as egui and web word it.
    pub fn invitee_name(&self, k: usize) -> String {
        self.inviting
            .as_deref()
            .and_then(|ip| ip.invitations.get(k))
            .map_or_else(String::new, |m| {
                format!("{} @{} \u{b7} Invited", m.display_name, m.username)
            })
    }

    /// Whether a suggested username already has a pending invitation.
    pub(crate) fn already_invited(&self, username: &str) -> bool {
        self.inviting
            .as_deref()
            .is_some_and(|ip| ip.invitations.iter().any(|m| m.username == username))
    }

    /// More invite options or a confirmation is showing (Escape and an
    /// outside click close it first).
    pub(crate) fn invite_layered(&self) -> bool {
        self.space_emoji_layered()
            || self.inviting.as_ref().is_some_and(|ip| {
                ip.menu
                    || ip.landing_open
                    || ip.confirm.is_some()
                    || ip.removing.is_some()
                    || ip.deleting
            })
    }

    pub(crate) fn invite_back(&mut self) {
        if self.space_emoji_layered() {
            return self.space_emoji_back();
        }
        let busy = self.busy;
        if let Some(ip) = self.inviting.as_deref_mut() {
            if ip.menu || ip.landing_open {
                ip.menu = false;
                ip.landing_open = false;
            } else if ip.confirm.take().is_some() {
                self.field.focused = true;
            } else if !busy && (ip.removing.take().is_some() || std::mem::take(&mut ip.deleting)) {
                // Back to the settings, without the removal's error.
                self.error = None;
            }
        }
    }

    /// Asks for the space's invite link (web's `prepareDefault`): the
    /// default one for its channel, made if there is none.
    pub(crate) fn prepare_link(&mut self, live: &Live) {
        let Some(ip) = self.inviting.as_deref_mut().filter(|ip| !ip.pending) else {
            return;
        };
        self.request += 1;
        ip.pending = true;
        ip.link_error = None;
        live.account(AccountOperation::EnsureDefaultInviteLink {
            space: ip.space.clone(),
            channel: ip.channel.clone(),
            request: self.request,
        });
    }

    /// Web's checks before inviting: the username to invite, or None with
    /// why not in `error`.
    pub(crate) fn invite_submit(&mut self) -> Option<String> {
        let ip = self.inviting.as_deref_mut()?;
        let name = String::from_utf16_lossy(&self.field.text);
        ip.status = None;
        self.error = if name.len() < 3 {
            Some(USERNAME_RULE.into())
        } else if ip.group().is_some() {
            if ip.members.len() >= caper_client::model::GROUP_MEMBER_LIMIT {
                Some(caper_client::model::GROUP_FULL_PLACEHOLDER.into())
            } else if ip.members.iter().any(|m| m.username == name) {
                Some("This person is already in the group.".into())
            } else {
                None
            }
        } else {
            invites::invite_error(&name, &ip.members, &ip.invitations, ip.channel().is_some())
                .map(Into::into)
        };
        self.error.is_none().then_some(name)
    }

    /// Applies the worker's answer; returns the space whose links reload.
    pub(crate) fn invite_answer(&mut self, answer: Answer) -> Option<String> {
        let request = self.request;
        let ip = self.inviting.as_deref_mut()?;
        match answer {
            Answer::Default {
                space,
                request: r,
                result,
            } if space == ip.space && r == request => {
                ip.pending = false;
                match result {
                    Ok(link) => {
                        // A regenerated link replaces the old one.
                        if let Some(previous) = ip.default.replace(link.clone())
                            && ip.regenerating
                        {
                            ip.links.retain(|l| l.code != previous.code);
                        }
                        ip.links.retain(|l| l.code != link.code);
                        ip.links.insert(0, link);
                        ip.link_error = None;
                        ip.copied = None;
                    }
                    Err(e) => ip.link_error = Some(e),
                }
                ip.regenerating = false;
                return Some(space);
            }
            Answer::Links {
                space,
                request: r,
                result,
            } if space == ip.space && r == request => match result {
                Ok(links) => {
                    ip.pending = false;
                    if ip
                        .default
                        .as_ref()
                        .is_some_and(|d| !links.iter().any(|l| l.code == d.code))
                    {
                        ip.default = None;
                    }
                    ip.links = links;
                }
                Err(e) => {
                    ip.pending = false;
                    ip.link_error = Some(e);
                }
            },
            Answer::Revoked {
                space,
                request: r,
                code,
                result,
            } if space == ip.space && r == request => {
                ip.pending = false;
                match result {
                    Ok(()) => {
                        ip.links.retain(|l| l.code != code);
                        if ip.default.as_ref().is_some_and(|l| l.code == code) {
                            ip.default = None;
                        }
                    }
                    // It may have expired or gone elsewhere: reload.
                    Err(e) => {
                        ip.link_error = Some(e);
                        return Some(space);
                    }
                }
            }
            Answer::Created {
                space,
                request: r,
                result,
            } if space == ip.space && r == request => {
                ip.pending = false;
                match result {
                    Ok(link) => {
                        ip.links.retain(|l| l.code != link.code);
                        ip.links.insert(0, link);
                        ip.form_error = None;
                    }
                    Err(e) => ip.form_error = Some(e),
                }
            }
            Answer::Vanity { space, result } if space == ip.space => {
                ip.vanity_pending = false;
                ip.vanity_loaded = true;
                match result {
                    Ok(code) => {
                        ip.numbers[crate::custom_links::VANITY as usize] =
                            crate::custom_links::number(code.as_deref().unwrap_or_default());
                        ip.vanity = code;
                        ip.vanity_error = None;
                    }
                    Err(e) => ip.vanity_error = Some(e),
                }
            }
            Answer::JoinChannel { space, result } if space == ip.space => {
                ip.join_pending = false;
                match result {
                    Ok(channel) => {
                        ip.join_channel = channel;
                        ip.join_error = None;
                    }
                    Err(e) => ip.join_error = Some(e),
                }
            }
            Answer::Invitations(members) => ip.invitations = members,
            Answer::Invited(member) => {
                ip.invitations.retain(|m| m.id != member.id);
                ip.invitations.push(member);
                ip.status = Some(INVITATION_SENT);
                // Ready for the next person.
                self.busy = false;
                self.error = None;
                self.field.text.clear();
                self.field.caret = 0;
                self.field.anchor = 0;
                self.resolved.clear();
            }
            Answer::Cancelled(id) => {
                ip.invitations.retain(|m| m.id != id);
                self.busy = false;
            }
            _ => {}
        }
        None
    }

    fn line_style<'g>(
        &self,
        g: &'g Gfx,
        k: u8,
    ) -> (&'g IDWriteTextFormat, &'g ID2D1SolidColorBrush) {
        match k {
            LINK_ERROR | FORM_ERROR | NAME_ERROR => (&g.formats.error, &g.brushes.error),
            STOPS | REPLACEMENT | REMOVAL | DELETION => (&g.formats.dialog_note, &g.brushes.text),
            _ => (&g.formats.direct_note, &g.brushes.muted),
        }
    }

    /// The heading, then the link section, the pending invitations and
    /// the username field, in a body that scrolls once it fills the room;
    /// or, while confirming, the confirmation alone.
    pub(crate) fn relayout_invite(&mut self, g: &Gfx, w: f32, h: f32) -> Result<()> {
        let card_w = WIDTH.min(w - 48.0).max(260.0);
        let inner = card_w - 2.0 * CARD_PAD;
        self.relayout_numbers(g, inner)?;
        let Some(ip) = self.inviting.as_deref() else {
            return Ok(());
        };
        let mut parts = Vec::new();
        let mut menu = Vec::new();
        let line = |parts: &mut Vec<(Part, Rect)>, part: Part, text: &str, format, y: f32| {
            let h = height(&layout(g, text, format, inner)?);
            parts.push((part, (0.0, y, inner, h)));
            Ok::<f32, windows::core::Error>(h)
        };
        if ip.removing.is_some() || ip.deleting {
            // Web's RemoveMemberDialog and DeleteConfirmation: what it
            // means, why it failed, Cancel and Remove or Delete.
            let title = layout(g, &self.title(), &g.formats.dialog_title, inner)?;
            parts.push((Part::Title, (0.0, 0.0, inner, height(&title))));
            let mut y = height(&title) + 12.0;
            let k = if ip.deleting { DELETION } else { REMOVAL };
            let (format, _) = self.line_style(g, k);
            y += line(&mut parts, Part::Line(k), &self.invite_line(k), format, y)? + 8.0;
            if let Some(e) = &self.error {
                y += line(&mut parts, Part::Error, e, &g.formats.error, y)? + 8.0;
            }
            y += 12.0;
            let busy = if ip.deleting {
                "Deleting\u{2026}"
            } else {
                "Removing\u{2026}"
            };
            let pw = width(&layout(g, busy, &g.formats.button, 1e6)?).max(width(&layout(
                g,
                self.primary_label(),
                &g.formats.button,
                1e6,
            )?)) + 24.0;
            let cancel = layout(g, "Cancel", &g.formats.button, 1e6)?;
            let cw = width(&cancel) + 24.0;
            parts.push((Part::Cancel, (inner - pw - 8.0 - cw, y, cw, BUTTON_H)));
            parts.push((Part::Primary, (inner - pw, y, pw, BUTTON_H)));
            let card_h = y + BUTTON_H + 2.0 * CARD_PAD;
            return self.place(parts, card_w, card_h, w, h, (0.0, card_h));
        }
        if ip.vanity_confirm.is_some() {
            // What changing or turning off the vanity link means, then
            // why it failed, Cancel and Change link or Turn off.
            let title = layout(g, &self.title(), &g.formats.dialog_title, inner)?;
            parts.push((Part::Title, (0.0, 0.0, inner, height(&title))));
            let mut y = height(&title) + 12.0;
            let k = crate::space_settings::VANITY_CONFIRM;
            y += line(
                &mut parts,
                Part::VanityText(k),
                &self.vanity_text(k),
                &g.formats.dialog_note,
                y,
            )? + 8.0;
            if let Some(e) = &ip.vanity_error {
                y += line(&mut parts, Part::Error, e, &g.formats.error, y)? + 8.0;
            }
            y += 12.0;
            let pw = width(&layout(g, self.primary_label(), &g.formats.button, 1e6)?) + 24.0;
            let cw = width(&layout(g, "Cancel", &g.formats.button, 1e6)?) + 24.0;
            parts.push((Part::Cancel, (inner - pw - 8.0 - cw, y, cw, BUTTON_H)));
            parts.push((Part::Primary, (inner - pw, y, pw, BUTTON_H)));
            let card_h = y + BUTTON_H + 2.0 * CARD_PAD;
            return self.place(parts, card_w, card_h, w, h, (0.0, card_h));
        }
        if let Some((_, regenerate)) = &ip.confirm {
            let title = layout(g, &self.title(), &g.formats.dialog_title, inner)?;
            parts.push((Part::Title, (0.0, 0.0, inner, height(&title))));
            let mut y = height(&title) + 12.0;
            for k in [STOPS, REPLACEMENT, CURRENT] {
                if k == REPLACEMENT && !regenerate {
                    continue;
                }
                let (format, _) = self.line_style(g, k);
                y += line(&mut parts, Part::Line(k), &self.invite_line(k), format, y)? + 8.0;
            }
            y += 12.0;
            let primary = layout(g, self.primary_label(), &g.formats.button, 1e6)?;
            let pw = width(&primary) + 24.0;
            let cancel = layout(g, "Cancel", &g.formats.button, 1e6)?;
            let cw = width(&cancel) + 24.0;
            parts.push((Part::Cancel, (inner - pw - 8.0 - cw, y, cw, BUTTON_H)));
            parts.push((Part::Primary, (inner - pw, y, pw, BUTTON_H)));
            let card_h = y + BUTTON_H + 2.0 * CARD_PAD;
            return self.place(parts, card_w, card_h, w, h, (0.0, card_h));
        }
        parts.push((Part::Close, (inner - CLOSE, 0.0, CLOSE, CLOSE)));
        let title = layout(
            g,
            &self.title(),
            &g.formats.dialog_title,
            inner - CLOSE - 8.0,
        )?;
        parts.push((Part::Title, (0.0, 0.0, inner - CLOSE - 8.0, height(&title))));
        let mut y = height(&title).max(CLOSE) + 2.0;
        let note = self.note();
        if note.is_empty() {
            y += 12.0;
        } else {
            y += line(&mut parts, Part::Note, &note, &g.formats.dialog_note, y)? + 16.0;
        }
        let body_top = y;
        let channel = ip.channel().is_some();
        if ip.icon.is_some() {
            // Manage space's icon first, as on Linux and web.
            y = self.relayout_space_icon(g, inner, y, &mut parts)? + 22.0;
        }
        if ip.manage.is_some() {
            // Manage space's name, or the channel's name and privacy.
            y = self.relayout_manage_head(g, inner, y, &mut parts)? + 22.0;
        } else {
            y += line(
                &mut parts,
                Part::Heading(SHARE),
                &self.invite_heading(SHARE),
                &g.formats.direct_name,
                y,
            )? + 6.0;
            y += line(
                &mut parts,
                Part::Line(GUIDE),
                &self.invite_line(GUIDE),
                &g.formats.direct_note,
                y,
            )? + 4.0;
            if ip.public.is_empty() {
                let text = self.invite_line(NO_CHANNEL);
                y += line(
                    &mut parts,
                    Part::Line(NO_CHANNEL),
                    &text,
                    &g.formats.direct_note,
                    y,
                )? + 4.0;
            }
            y += 8.0;
            if ip.default.is_some() {
                let copied = layout(g, "Copied", &g.formats.button, 1e6)?;
                let copy_w = width(&copied) + 28.0 + BUTTON_ICON_W;
                let link_w = (inner - copy_w - 1.0 - CONTROL_H - 8.0).max(40.0);
                parts.push((Part::Link, (0.0, y, link_w, CONTROL_H)));
                parts.push((Part::Copy, (link_w + 8.0, y, copy_w, CONTROL_H)));
                let more_x = link_w + 8.0 + copy_w + 1.0;
                parts.push((Part::More, (more_x, y, CONTROL_H, CONTROL_H)));
                if ip.menu {
                    // A popup under More, right-aligned with it.
                    let mw = MENU_W.min(inner);
                    let mx = more_x + CONTROL_H - mw;
                    let mut my = y + CONTROL_H + 4.0 + 6.0;
                    let note = layout(g, REGENERATE_NOTE, &g.formats.direct_note, mw - 32.0)?;
                    let rh = 10.0 + 20.0 + height(&note) + 10.0;
                    menu.push((Part::LinkAction(REGENERATE), (mx + 6.0, my, mw - 12.0, rh)));
                    my += rh;
                    menu.push((Part::LinkAction(CUSTOM), (mx + 6.0, my, mw - 12.0, 36.0)));
                    my += 36.0;
                    menu.push((
                        Part::LinkAction(DEACTIVATE),
                        (mx + 6.0, my, mw - 12.0, 36.0),
                    ));
                }
                y += CONTROL_H + 6.0;
                y += line(
                    &mut parts,
                    Part::Line(SUMMARY),
                    &self.invite_line(SUMMARY),
                    &g.formats.direct_note,
                    y,
                )?;
            } else if ip.pending {
                y += line(
                    &mut parts,
                    Part::Loading,
                    self.loading_text(),
                    &g.formats.direct_note,
                    y,
                )?;
            } else {
                y += line(
                    &mut parts,
                    Part::Line(MISSING),
                    &self.invite_line(MISSING),
                    &g.formats.direct_note,
                    y,
                )? + 8.0;
                let l = layout(g, self.retry_label(), &g.formats.button, 1e6)?;
                parts.push((Part::Retry, (0.0, y, width(&l) + 24.0, BUTTON_H)));
                y += BUTTON_H;
            }
        }
        if ip.link_error.is_some() {
            y += 6.0;
            y += line(
                &mut parts,
                Part::Line(LINK_ERROR),
                &self.invite_line(LINK_ERROR),
                &g.formats.error,
                y,
            )?;
        }
        // Channel and group settings make no links; Space settings show
        // them to those who see or make invites.
        if !channel
            && ip.group().is_none()
            && (ip.manage.is_none() || self.may(caper_client::permissions::INVITE_SETTINGS))
        {
            y = self.relayout_custom(g, inner, y, &mut parts, &mut menu)?;
            y += 22.0;
        }
        if matches!(ip.manage, Some(Manage::Space)) {
            if self.may(
                caper_client::permissions::VIEW_SETTINGS
                    | caper_client::permissions::MANAGE_INVITES,
            ) {
                y = self.relayout_vanity(g, inner, y, &mut parts)? + 22.0;
            }
            if self.may(caper_client::permissions::MANAGE_SPACE) {
                y = self.relayout_join(g, inner, y, &mut parts)? + 22.0;
            }
            // Custom emoji: the list says whether you can add them.
            y = self.relayout_space_emoji(g, inner, y, &mut parts)? + 22.0;
        }
        // Roles and the audit log, or a channel's permissions.
        y = self.relayout_roles_entry(g, inner, y, &mut parts)?;
        // Who sees invitations and who invites by username.
        let (sees, invites) = match &ip.manage {
            Some(Manage::Space) => (
                self.may(caper_client::permissions::INVITE_SETTINGS),
                self.may(caper_client::permissions::CREATE_INVITES),
            ),
            Some(Manage::Channel(_)) => (
                self.may(
                    caper_client::permissions::VIEW_SETTINGS
                        | caper_client::permissions::MANAGE_ROLES,
                ),
                self.may(caper_client::permissions::MANAGE_ROLES),
            ),
            _ => (true, true),
        };
        if self.members_shown() {
            if sees && !ip.invitations.is_empty() {
                y += line(
                    &mut parts,
                    Part::Heading(PENDING),
                    &self.invite_heading(PENDING),
                    &g.formats.direct_name,
                    y,
                )? + 6.0;
                let l = layout(g, "Cancel invite", &g.formats.button, 1e6)?;
                let cw = width(&l) + 24.0;
                for k in 0..ip.invitations.len() {
                    parts.push((Part::Invitee(k), (0.0, y, inner - cw - 12.0, ROW_H)));
                    parts.push((
                        Part::CancelInvite(k),
                        (inner - cw, y + (ROW_H - 32.0) / 2.0, cw, 32.0),
                    ));
                    y += ROW_H;
                }
                y += 16.0;
            }
            y += line(
                &mut parts,
                Part::Heading(BY_NAME),
                &self.invite_heading(BY_NAME),
                &g.formats.direct_name,
                y,
            )? + 8.0;
            if invites {
                let invite = layout(g, "Invite", &g.formats.button, 1e6)?;
                let invite_w = (width(&invite) + 24.0).max(72.0);
                let field_w = inner - invite_w - 8.0;
                self.field.relayout_with(
                    g,
                    &g.formats.composer,
                    15.0,
                    field_w - 2.0 * FIELD_PAD_X,
                )?;
                parts.push((Part::Field, (0.0, y, field_w, CONTROL_H)));
                parts.push((Part::Primary, (field_w + 8.0, y, invite_w, CONTROL_H)));
                y += CONTROL_H;
                if !self.suggestions.is_empty() {
                    y += 8.0;
                    for k in 0..self.suggestions.len() {
                        parts.push((Part::Suggest(k), (4.0, y, field_w - 8.0, SUGGEST_H)));
                        y += SUGGEST_H;
                    }
                    y += 4.0;
                }
                y += 8.0;
                y += line(
                    &mut parts,
                    Part::Line(HELP),
                    &self.invite_line(HELP),
                    &g.formats.direct_note,
                    y,
                )?;
            }
            if let Some(e) = &self.error {
                y += 8.0;
                y += line(&mut parts, Part::Error, e, &g.formats.error, y)?;
            } else if ip.status.is_some() {
                y += 8.0;
                y += line(
                    &mut parts,
                    Part::Line(STATUS),
                    &self.invite_line(STATUS),
                    &g.formats.direct_note,
                    y,
                )?;
            }
            if self.members_loading() {
                y += 8.0;
                y += line(
                    &mut parts,
                    Part::Loading,
                    self.loading_text(),
                    &g.formats.direct_note,
                    y,
                )?;
            }
            y = self.relayout_members(g, inner, y, &mut parts)?;
        }
        // The danger zone, as web ends both dialogs with it: deleting the
        // space is the owner's alone, a channel's needs Manage channels.
        let danger = match &ip.manage {
            Some(Manage::Space) => ip.owner,
            Some(Manage::Channel(_)) => self.may(caper_client::permissions::MANAGE_CHANNELS),
            Some(Manage::Group(_)) => true,
            None => false,
        };
        if danger {
            y += 24.0;
            y += line(
                &mut parts,
                Part::Heading(DANGER),
                &self.invite_heading(DANGER),
                &g.formats.direct_name,
                y,
            )? + 6.0;
            y += line(
                &mut parts,
                Part::Line(DANGER_NOTE),
                &self.invite_line(DANGER_NOTE),
                &g.formats.direct_note,
                y,
            )? + 10.0;
            let l = layout(g, self.delete_label(), &g.formats.button, 1e6)?;
            parts.push((
                Part::DeleteOpen,
                (0.0, y, width(&l) + 24.0 + BUTTON_ICON_W, BUTTON_H),
            ));
            y += BUTTON_H;
        }
        // The menu is hit first, and drawn last.
        menu.append(&mut parts);
        // A channel's unsaved changes keep their save bar under the body.
        let foot = if self.save_bar() { FOOTER_H } else { 0.0 };
        let content = y - body_top;
        let room = (h - 48.0 - 2.0 * CARD_PAD - body_top - foot).max(ROW_H);
        let view = content.min(room);
        self.scroll = self.scroll.clamp(0.0, (content - view).max(0.0));
        if foot > 0.0 {
            self.relayout_footer(g, inner, body_top + view, &mut menu)?;
        }
        let card_h = body_top + view + foot + 2.0 * CARD_PAD;
        self.place(menu, card_w, card_h, w, h, (body_top, view))
    }

    /// Centres the card, moves the parts onto it (the body's scrolled),
    /// and sets where the field's text starts.
    fn place(
        &mut self,
        mut parts: Vec<(Part, Rect)>,
        card_w: f32,
        card_h: f32,
        w: f32,
        h: f32,
        (body_top, view): (f32, f32),
    ) -> Result<()> {
        let (cx, cy) = (
            ((w - card_w) / 2.0).round(),
            crate::overlay::stable_top(&mut self.top, w, h, card_h, 24.0),
        );
        self.card = (cx, cy, card_w, card_h);
        let scroll = if self.confirming() { 0.0 } else { self.scroll };
        for (p, r) in &mut parts {
            r.0 += cx + CARD_PAD;
            r.1 += cy + CARD_PAD;
            if p.in_body() {
                r.1 -= scroll;
            }
        }
        self.body = (
            cx + CARD_PAD,
            cy + CARD_PAD + body_top,
            card_w - 2.0 * CARD_PAD,
            view,
        );
        self.parts = parts;
        if let Some((fx, fy, _, fh)) = self.part_rect(Part::Field) {
            self.field_origin = (fx + FIELD_PAD_X, fy + (fh - LINE) / 2.0);
        }
        Ok(())
    }

    pub(crate) fn draw_invite(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        for (part, r) in self.parts.iter().filter(|(p, _)| !p.in_body()) {
            self.draw_invite_part(g, dc, *part, *r)?;
        }
        let (bx, by, bw, bh) = self.body;
        unsafe {
            dc.PushAxisAlignedClip(&rect(bx, by, bx + bw, by + bh), D2D1_ANTIALIAS_MODE_ALIASED);
        }
        let drawn = (|| {
            let body = self.parts.iter().filter(|(p, _)| p.in_body());
            for (part, r) in body.clone().filter(|(p, _)| !p.popup()) {
                self.draw_invite_part(g, dc, *part, *r)?;
            }
            // More invite options or Opens in's choices, over everything else.
            let items: Vec<_> = body.filter(|(p, _)| p.popup()).collect();
            if let (Some((_, first)), Some((_, last))) = (items.first(), items.last()) {
                let frame = rect(
                    first.0 - 6.0,
                    first.1 - 6.0,
                    first.0 + first.2 + 6.0,
                    last.1 + last.3 + 6.0,
                );
                fill_round(dc, frame, RADIUS_POPOVER, &g.brushes.raised);
                stroke_round(dc, frame, RADIUS_POPOVER, &g.brushes.border);
                for (part, r) in items {
                    self.draw_invite_part(g, dc, *part, *r)?;
                }
            }
            Ok(())
        })();
        unsafe { dc.PopAxisAlignedClip() };
        drawn
    }

    fn draw_invite_part(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        part: Part,
        (x, y, w, h): Rect,
    ) -> Result<()> {
        let Some(ip) = self.inviting.as_deref() else {
            return Ok(());
        };
        let draw = |s: &str, format, brush, tx: f32, ty: f32, tw: f32| -> Result<()> {
            let l = layout(g, s, format, tw.max(1.0))?;
            text::draw(dc, &l, tx, ty, brush);
            Ok(())
        };
        match part {
            Part::Title => draw(
                &self.title(),
                &g.formats.dialog_title,
                &g.brushes.text,
                x,
                y,
                w,
            )?,
            Part::Note => draw(
                &self.note(),
                &g.formats.dialog_note,
                &g.brushes.muted,
                x,
                y,
                w,
            )?,
            Part::Close => {
                let lit = self.hover == Some(Part::Close);
                if lit {
                    fill_round(dc, rect(x, y, x + w, y + h), RADIUS, &g.brushes.hover);
                }
                icons::draw(
                    dc,
                    Icon::Close,
                    rect(x + 8.0, y + 8.0, x + w - 8.0, y + h - 8.0),
                    if lit {
                        crate::theme::text()
                    } else {
                        crate::theme::text_muted()
                    },
                    1.0,
                );
            }
            Part::Heading(k) => {
                draw(
                    &self.invite_heading(k),
                    &g.formats.direct_name,
                    &g.brushes.text,
                    x,
                    y,
                    w,
                )?;
                let count = match k {
                    PENDING => Some(ip.invitations.len()),
                    BY_NAME if self.managing().is_some() && !self.members_loading() => {
                        Some(ip.members.len())
                    }
                    _ => None,
                };
                if let Some(n) = count {
                    let n = n.to_string();
                    let l = layout(g, &n, &g.formats.direct_note, 1e6)?;
                    text::draw(dc, &l, x + w - width(&l), y, &g.brushes.muted);
                }
            }
            Part::Line(k) => {
                let (format, brush) = self.line_style(g, k);
                draw(&self.invite_line(k), format, brush, x, y, w)?;
            }
            Part::Loading => draw(
                self.loading_text(),
                &g.formats.direct_note,
                &g.brushes.muted,
                x,
                y,
                w,
            )?,
            Part::Error => draw(
                self.error.as_deref().unwrap_or_default(),
                &g.formats.error,
                &g.brushes.error,
                x,
                y,
                w,
            )?,
            Part::Link => {
                let body = rect(x, y, x + w, y + h);
                fill_round(dc, body, RADIUS, &g.brushes.composer);
                stroke_round(dc, body, RADIUS, &g.brushes.border);
                let url = ip
                    .default
                    .as_ref()
                    .map_or_else(String::new, |l| ip.url(&l.code));
                let l = g.layout(&gfx::wide(&url), &g.formats.composer, 1e6)?;
                unsafe {
                    l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                    dc.PushAxisAlignedClip(
                        &rect(x + 2.0, y + 2.0, x + w - 8.0, y + h - 2.0),
                        D2D1_ANTIALIAS_MODE_ALIASED,
                    );
                }
                text::draw(
                    dc,
                    &l,
                    x + FIELD_PAD_X,
                    y + (h - height(&l)) / 2.0,
                    &g.brushes.text,
                );
                unsafe { dc.PopAxisAlignedClip() };
            }
            Part::Copy => self.icon_button(
                g,
                dc,
                part,
                Some(Icon::Copy),
                self.copy_label(),
                (x, y, w, h),
                Tone::Primary,
            )?,
            Part::More => {
                self.button(g, dc, part, "", (x, y, w, h), Tone::Primary)?;
                let (cx, cy) = (x + w / 2.0, y + h / 2.0);
                let enabled = self.invite_enabled(Part::More);
                icons::draw(
                    dc,
                    Icon::ChevronDown,
                    rect(cx - 8.0, cy - 8.0, cx + 8.0, cy + 8.0),
                    if enabled {
                        crate::theme::on_action()
                    } else {
                        crate::theme::text_muted()
                    },
                    1.0,
                );
            }
            Part::LinkAction(k) => {
                if self.hover == Some(part) {
                    fill_round(dc, rect(x, y, x + w, y + h), RADIUS_ITEM, &g.brushes.hover);
                }
                let brush = if k == DEACTIVATE {
                    &g.brushes.error
                } else {
                    &g.brushes.text
                };
                let label = layout(
                    g,
                    Self::link_action_label(k),
                    &g.formats.dialog_note,
                    w - 20.0,
                )?;
                if k == REGENERATE {
                    text::draw(dc, &label, x + 10.0, y + 10.0, brush);
                    draw(
                        REGENERATE_NOTE,
                        &g.formats.direct_note,
                        &g.brushes.muted,
                        x + 10.0,
                        y + 30.0,
                        w - 20.0,
                    )?;
                } else {
                    text::draw(dc, &label, x + 10.0, y + (h - height(&label)) / 2.0, brush);
                }
            }
            Part::Retry => {
                self.button(g, dc, part, self.retry_label(), (x, y, w, h), Tone::Primary)?
            }
            Part::Invitee(k) => {
                if let Some(m) = ip.invitations.get(k) {
                    let sub = format!("@{} \u{b7} Invited", m.username);
                    crate::space_settings::draw_person(g, dc, m, &sub, None, (x, y, w, h))?;
                }
            }
            Part::CancelInvite(_) => {
                self.button(g, dc, part, "Cancel invite", (x, y, w, h), Tone::Secondary)?
            }
            Part::Field => self.draw_field(g, dc, (x, y, w, h))?,
            Part::Label
            | Part::Hint
            | Part::Toggle
            | Part::SaveName
            | Part::Member(_)
            | Part::RemoveMember(_)
            | Part::DeleteOpen
            | Part::Unsaved
            | Part::Reset
            | Part::SaveChanges
            | Part::Vanity(_)
            | Part::Roles(_)
            | Part::VanityText(_) => self.draw_manage_part(g, dc, part, (x, y, w, h))?,
            Part::Suggest(k) => {
                if k == 0 {
                    let n = self.suggestions.len() as f32;
                    let frame = rect(x - 4.0, y - 4.0, x + w + 4.0, y + n * h + 4.0);
                    fill_round(dc, frame, RADIUS_POPOVER, &g.brushes.composer);
                    stroke_round(dc, frame, RADIUS_POPOVER, &g.brushes.border);
                }
                self.draw_suggestion(g, dc, k, (x, y, w, h))?;
            }
            Part::Cancel => self.button(g, dc, part, "Cancel", (x, y, w, h), Tone::Secondary)?,
            Part::Primary => {
                let tone = if self.confirming() {
                    Tone::Danger
                } else {
                    Tone::Primary
                };
                self.button(g, dc, part, self.primary_label(), (x, y, w, h), tone)?;
            }
            Part::SpaceEmoji(k) => self.draw_space_emoji_part(g, dc, k, (x, y, w, h))?,
            Part::SpaceIcon(k) => self.draw_space_icon_part(g, dc, k, (x, y, w, h))?,
            _ if part.custom() || matches!(part, Part::LinkRow(_)) => {
                self.draw_custom_part(g, dc, part, (x, y, w, h))?
            }
            _ => {}
        }
        Ok(())
    }
}

impl App {
    /// The space menu's or a public channel's "Invite people…" (owners):
    /// the link is prepared at once and the space's invitations load.
    pub fn open_invite_people(&mut self, channel: Option<String>) {
        let Some(live) = &self.live else { return };
        let Some(inviting) = live.invite_people(channel) else {
            return;
        };
        live.load_people();
        live.admin(AdminOperation::LoadInvitations {
            space: inviting.space.clone(),
        });
        let mut d = Dialog::invite_people(inviting);
        d.prepare_link(live);
        self.open_dialog(d);
    }

    pub fn invite_people_answer(&mut self, answer: Answer) {
        if let Answer::Group { id, change, result } = answer {
            return self.group_answer(id, change, result);
        }
        self.settings_saved(&answer);
        if matches!(answer, Answer::Deleted) {
            if self
                .dialog
                .as_ref()
                .is_some_and(|d| d.kind == Kind::InvitePeople)
            {
                self.close_dialog();
            }
            return;
        }
        let Some(d) = self
            .dialog
            .as_mut()
            .filter(|d| d.kind == Kind::InvitePeople)
        else {
            return;
        };
        if matches!(
            answer,
            Answer::SpaceSaved(_)
                | Answer::SpaceRemoved(_)
                | Answer::ChannelSaved(_)
                | Answer::Members { .. }
                | Answer::ChannelInvited { .. }
                | Answer::ChannelRemoved { .. }
        ) {
            let saved = matches!(answer, Answer::ChannelSaved(_));
            d.manage_answer(answer);
            // Saved private: who has access loads, as web's dialog reloads.
            if let (true, Some(ip), Some(live)) = (saved, d.inviting.as_deref(), &self.live)
                && let Some(c) = ip.channel().filter(|c| !c.loaded)
            {
                live.admin(AdminOperation::LoadMembers {
                    space: ip.space.clone(),
                    channel: Some(c.id.clone()),
                });
            }
            return self.dialog_changed();
        }
        let request = d.request;
        if let (Some(space), Some(live)) = (d.invite_answer(answer), &self.live) {
            live.account(AccountOperation::LoadInviteLinks { space, request });
        }
        self.dialog_changed();
    }

    /// Clicks and UIA Invoke on the dialog's own parts.
    pub(crate) fn invite_people_activate(&mut self, part: Part) {
        if let Part::SpaceEmoji(k) = part {
            return self.space_emoji_activate(k);
        }
        if let Part::SpaceIcon(k) = part {
            return self.space_icon_activate(k);
        }
        // Roles, the audit log, a channel's permissions or a member's roles
        // open their own card.
        if let Part::Roles(k) = part {
            return self.open_roles(k);
        }
        let hwnd = self.hwnd;
        let (Some(d), Some(live)) = (self.dialog.as_mut(), self.live.as_ref()) else {
            return;
        };
        if let Some(close) = d.group_activate(part, live) {
            if close {
                self.close_dialog();
                return;
            }
        } else if matches!(part, Part::SaveName | Part::Reset | Part::SaveChanges) {
            if let Some(operation) = d.manage_activate(part) {
                live.admin(operation);
            }
        } else if let Part::Vanity(k) = part {
            if let Some(operation) = d.vanity_activate(k, hwnd) {
                live.account(operation);
            }
        } else if part == Part::Primary && d.vanity_confirming() {
            if let Some(operation) = d.vanity_confirmed() {
                live.account(operation);
            }
        } else if part == Part::Retry {
            d.prepare_link(live);
        } else if part == Part::Primary && !d.confirming() {
            if let Some(username) = d.invite_submit()
                && let Some(ip) = &d.inviting
            {
                d.busy = true;
                d.hidden = true;
                d.suggestions.clear();
                live.admin(AdminOperation::AddMember {
                    space: ip.space.clone(),
                    channel: ip.channel().map(|c| c.id.clone()),
                    username,
                });
            }
        } else if let Some(ip) = d.inviting.as_deref_mut() {
            let menu = std::mem::take(&mut ip.menu);
            let landing = std::mem::take(&mut ip.landing_open);
            match part {
                _ if part.custom() => d.custom_activate(part, live, hwnd, landing),
                Part::More => ip.menu = !menu,
                Part::Copy => {
                    if let Some(link) = &ip.default {
                        crate::set_clipboard(hwnd, &gfx::wide(&ip.url(&link.code)));
                        ip.copied = Some(link.code.clone());
                        unsafe {
                            SetTimer(Some(hwnd), TIMER_COPIED, COPIED_MS, None);
                        }
                    }
                }
                Part::LinkAction(CUSTOM) => ip.settings_open = true,
                Part::LinkAction(k) => {
                    if let Some(link) = &ip.default {
                        ip.confirm = Some((link.code.clone(), k == REGENERATE));
                        d.field.focused = false;
                    }
                }
                Part::Cancel => {
                    ip.confirm = None;
                    ip.vanity_confirm = None;
                    if ip.removing.take().is_some() || std::mem::take(&mut ip.deleting) {
                        d.error = None;
                    } else {
                        d.field.focused = true;
                    }
                }
                Part::RemoveMember(k) => {
                    let removable = ip.members.get(k).filter(|m| ip.removable(m)).cloned();
                    if let Some(m) = removable {
                        ip.removing = Some(m.id.clone());
                        ip.focus = None;
                        d.error = None;
                        d.field.focused = false;
                        d.suggestions.clear();
                    }
                }
                Part::DeleteOpen => {
                    ip.deleting = true;
                    ip.focus = None;
                    d.error = None;
                    d.field.focused = false;
                    d.suggestions.clear();
                }
                Part::Primary if ip.deleting => {
                    d.busy = true;
                    d.error = None;
                    live.admin(match ip.channel() {
                        Some(c) => AdminOperation::DeleteChannel {
                            space: ip.space.clone(),
                            channel: c.id.clone(),
                        },
                        None => AdminOperation::DeleteSpace {
                            space: ip.space.clone(),
                        },
                    });
                }
                Part::Primary if ip.removing.is_some() => {
                    if let Some(member) = ip.removing.clone() {
                        d.busy = true;
                        d.error = None;
                        live.admin(AdminOperation::RemoveMember {
                            space: ip.space.clone(),
                            channel: ip.channel().map(|c| c.id.clone()),
                            member,
                        });
                    }
                }
                Part::Primary => {
                    if let Some((code, regenerate)) = ip.confirm.take() {
                        d.request += 1;
                        ip.pending = true;
                        ip.regenerating = regenerate;
                        ip.link_error = None;
                        d.field.focused = true;
                        let (space, request) = (ip.space.clone(), d.request);
                        live.account(if regenerate {
                            AccountOperation::RegenerateInviteLink {
                                space,
                                code,
                                request,
                            }
                        } else {
                            AccountOperation::RevokeInviteLink {
                                space,
                                request,
                                code,
                            }
                        });
                    }
                }
                Part::CancelInvite(k) => {
                    if let Some(m) = ip.invitations.get(k) {
                        // A private channel's invitation is its grant.
                        let operation = match ip.channel() {
                            Some(c) => AdminOperation::RemoveMember {
                                space: ip.space.clone(),
                                channel: Some(c.id.clone()),
                                member: m.id.clone(),
                            },
                            None => AdminOperation::CancelInvitation {
                                space: ip.space.clone(),
                                user: m.id.clone(),
                            },
                        };
                        d.busy = true;
                        d.error = None;
                        ip.status = None;
                        live.admin(operation);
                    }
                }
                _ => {}
            }
        }
        self.dialog_changed();
        if let Err(e) = self.drain_live() {
            eprintln!("invite action failed: {e:?}");
        }
    }

    /// A group change finished: the dialog shows the group as `live` now
    /// holds it, or why the change failed; it closes once you left.
    fn group_answer(
        &mut self,
        id: String,
        change: GroupChange,
        result: std::result::Result<(), String>,
    ) {
        let fresh = self
            .live
            .as_ref()
            .and_then(|l| l.group_settings(&id, false));
        let Some(d) = self.dialog.as_mut().filter(|d| {
            d.kind == Kind::InvitePeople
                && d.inviting
                    .as_deref()
                    .is_some_and(|ip| ip.group().is_some() && ip.space == id)
        }) else {
            return;
        };
        // You left, or are no longer in it: nothing is left to show.
        let Some(fresh) = fresh else {
            if result.is_ok() {
                self.close_dialog();
            } else if let Err(e) = result {
                d.busy = false;
                d.error = Some(e);
                self.dialog_changed();
            }
            return;
        };
        let Some(ip) = d.inviting.as_deref_mut() else {
            return;
        };
        d.busy = false;
        match result {
            Ok(()) => {
                ip.members = fresh.members;
                ip.space_name.clone_from(&fresh.space_name);
                d.space_name = fresh.space_name;
                d.error = None;
                match change {
                    GroupChange::Rename(_) => {
                        ip.saving = false;
                        ip.rename(&fresh.saved);
                    }
                    GroupChange::Add(_) => {
                        d.field.text.clear();
                        d.field.caret = 0;
                        d.field.anchor = 0;
                        d.resolved.clear();
                    }
                    GroupChange::Remove(_) => ip.removing = None,
                }
            }
            Err(e) if ip.saving => {
                ip.saving = false;
                ip.name_error = Some(e);
            }
            Err(e) => d.error = Some(e),
        }
        self.dialog_changed();
    }

    pub fn copied_tick(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_COPIED);
        }
        if let Some(ip) = self.dialog.as_mut().and_then(|d| d.inviting.as_deref_mut()) {
            ip.copied = None;
        }
        self.dialog_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(id: &str, username: &str) -> Member {
        serde_json::from_value(serde_json::json!({
            "id": id, "username": username, "displayName": username.to_uppercase(), "owner": false,
        }))
        .unwrap()
    }

    fn link(code: &str, uses: u32) -> InviteLink {
        serde_json::from_value(serde_json::json!({
            "code": code,
            "channel": { "id": "c1", "name": "general" },
            "createdBy": { "username": "owner", "displayName": "Owner" },
            "uses": uses, "maxUses": 100, "expiresAt": null,
            "createdAt": "2026-11-07T00:00:00Z",
        }))
        .unwrap()
    }

    fn dialog() -> Dialog {
        let ip = InvitePeople::new(
            "s1".into(),
            "Studio".into(),
            None,
            Vec::new(),
            "https://caper.chat/invite/".into(),
            vec![member("u1", "maya")],
        );
        let mut d = Dialog::invite_people(ip);
        d.request = 4;
        d.inviting.as_mut().unwrap().pending = true;
        d
    }

    fn typed(d: &mut Dialog, text: &str) {
        d.field.text = gfx::wide(text);
    }

    #[test]
    fn the_link_is_shown_regenerated_and_stale_answers_dropped() {
        let mut d = dialog();
        assert_eq!(d.title(), "Invite people to Studio");
        assert_eq!(
            d.invite_line(NO_CHANNEL),
            "People will join the space without opening a channel."
        );
        // An answer for an older request changes nothing.
        let stale = Answer::Default {
            space: "s1".into(),
            request: 3,
            result: Ok(link("OLD0000001", 0)),
        };
        assert_eq!(d.invite_answer(stale), None);
        assert!(d.inviting.as_ref().unwrap().default.is_none());
        let fresh = Answer::Default {
            space: "s1".into(),
            request: 4,
            result: Ok(link("AbCdE12345", 7)),
        };
        assert_eq!(d.invite_answer(fresh).as_deref(), Some("s1"));
        assert_eq!(
            d.invite_link_name(),
            "Invite link: https://caper.chat/invite/AbCdE12345"
        );
        assert_eq!(
            d.invite_line(SUMMARY),
            "#general \u{b7} 93 of 100 joins remaining \u{b7} Never expires"
        );
        // Regenerating replaces it, and the old code leaves the list.
        let ip = d.inviting.as_mut().unwrap();
        ip.confirm = Some(("AbCdE12345".into(), true));
        assert_eq!(
            (d.title().as_str(), d.primary_label()),
            ("Regenerate invite link?", "Regenerate link")
        );
        assert_eq!(
            d.invite_line(CURRENT),
            "Current link: https://caper.chat/invite/AbCdE12345"
        );
        let ip = d.inviting.as_mut().unwrap();
        ip.confirm = None;
        ip.regenerating = true;
        d.request = 5;
        let next = Answer::Default {
            space: "s1".into(),
            request: 5,
            result: Ok(link("ZzZzZ67890", 0)),
        };
        d.invite_answer(next);
        let ip = d.inviting.as_ref().unwrap();
        let codes: Vec<_> = ip.links.iter().map(|l| l.code.as_str()).collect();
        assert_eq!(codes, ["ZzZzZ67890"]);
        // Deactivated, it says there is none and offers another.
        d.request = 6;
        d.invite_answer(Answer::Revoked {
            space: "s1".into(),
            request: 6,
            code: "ZzZzZ67890".into(),
            result: Ok(()),
        });
        assert!(d.inviting.as_ref().unwrap().default.is_none());
        assert_eq!(
            (d.invite_line(MISSING).as_str(), d.retry_label()),
            ("No active invite link.", "Create another link")
        );
    }

    #[test]
    fn inviting_by_username_checks_first_then_says_it_was_sent() {
        let mut d = dialog();
        d.invite_answer(Answer::Invitations(vec![member("u2", "alex")]));
        typed(&mut d, "ab");
        assert_eq!(d.invite_submit(), None);
        assert_eq!(d.error.as_deref(), Some(USERNAME_RULE));
        typed(&mut d, "maya");
        assert_eq!(d.invite_submit(), None);
        assert_eq!(
            d.error.as_deref(),
            Some("This person is already in the space.")
        );
        typed(&mut d, "alex");
        assert_eq!(d.invite_submit(), None);
        assert_eq!(
            d.error.as_deref(),
            Some("This person already has a pending invitation.")
        );
        assert!(d.already_invited("alex") && !d.already_invited("sam"));
        typed(&mut d, "sam");
        assert_eq!(d.invite_submit().as_deref(), Some("sam"));
        d.busy = true;
        d.invite_answer(Answer::Invited(member("u3", "sam")));
        assert!(!d.busy && d.field.text.is_empty());
        assert_eq!(d.invite_line(STATUS), INVITATION_SENT);
        assert_eq!(d.invitee_name(1), "SAM @sam \u{b7} Invited");
        d.invite_answer(Answer::Cancelled("u2".into()));
        assert_eq!(d.invitee_name(0), "SAM @sam \u{b7} Invited");
    }
}
