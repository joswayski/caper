#![allow(dead_code)] // Complete API contracts retain fields not yet rendered by this client.

use crate::pictures::Source;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// `picture()` on every person shape that carries `avatarId`.
macro_rules! pictured {
    ($($kind:ty),* $(,)?) => {$(
        impl $kind {
            /// The custom picture shown instead of the saved mascot, if any.
            pub fn picture(&self) -> Option<Source<'_>> {
                Source::new(&self.avatar_asset, &self.avatar_url)
            }
        }
    )*};
}

pictured!(
    Account,
    Inviter,
    DirectPeer,
    BlockedAccount,
    VoiceOccupant,
    Member,
    Person,
    Author,
    Reactor,
);

impl Space {
    /// The custom icon shown instead of the space's initial, if any.
    pub fn icon(&self) -> Option<Source<'_>> {
        Source::new(&self.icon_asset, &self.icon_url)
    }
}

/// A saved profile as everyone now sees it: the signed-in account after a
/// save here, or a `profile.updated` push for anyone (including you, from
/// another device). Applied to every retained copy of that person by account
/// ID. Absent names keep the copy's; absent picture fields clear the picture
/// (it was removed); the saved mascot only changes when one is sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonUpdate {
    pub admin: Option<bool>,
    pub id: String,
    pub username: Option<String>,
    pub display_name: Option<String>,
    pub avatar_id: Option<i32>,
    pub avatar_asset: Option<String>,
    pub avatar_url: Option<String>,
}

impl From<&Account> for PersonUpdate {
    fn from(account: &Account) -> Self {
        Self {
            admin: Some(account.feedback_team),
            id: account.id.clone(),
            username: account.username.clone(),
            display_name: account.display_name.clone(),
            avatar_id: account.avatar_id,
            avatar_asset: account.avatar_asset.clone(),
            avatar_url: account.avatar_url.clone(),
        }
    }
}

impl From<&Person> for PersonUpdate {
    fn from(person: &Person) -> Self {
        Self {
            admin: Some(person.admin),
            id: person.id.clone(),
            username: Some(person.username.clone()),
            display_name: Some(person.display_name.clone()),
            avatar_id: person.avatar_id,
            avatar_asset: person.avatar_asset.clone(),
            avatar_url: person.avatar_url.clone(),
        }
    }
}

impl PersonUpdate {
    /// Update one copy's fields if it is this person; `false` otherwise.
    fn apply(
        &self,
        id: &str,
        username: Option<&mut String>,
        display_name: &mut String,
        avatar_id: &mut Option<i32>,
        avatar_asset: &mut Option<String>,
        avatar_url: &mut Option<String>,
    ) -> bool {
        if id != self.id {
            return false;
        }
        if let (Some(target), Some(username)) = (username, &self.username) {
            target.clone_from(username);
        }
        if let Some(name) = &self.display_name {
            display_name.clone_from(name);
        }
        if self.avatar_id.is_some() {
            *avatar_id = self.avatar_id;
        }
        avatar_asset.clone_from(&self.avatar_asset);
        avatar_url.clone_from(&self.avatar_url);
        true
    }
}

/// `apply_person` on the person shapes that carry a username.
macro_rules! updatable {
    ($($kind:ty),* $(,)?) => {$(
        impl $kind {
            /// This person's saved name and picture, when the update is theirs.
            pub fn apply_person(&mut self, update: &PersonUpdate) -> bool {
                if self.id == update.id && let Some(admin) = update.admin {
                    self.admin = admin;
                }
                update.apply(
                    &self.id,
                    Some(&mut self.username),
                    &mut self.display_name,
                    &mut self.avatar_id,
                    &mut self.avatar_asset,
                    &mut self.avatar_url,
                )
            }
        }
    )*};
}

updatable!(DirectPeer, Member, Person);

impl BlockedAccount {
    pub fn apply_person(&mut self, update: &PersonUpdate) -> bool {
        update.apply(
            &self.id,
            Some(&mut self.username),
            &mut self.display_name,
            &mut self.avatar_id,
            &mut self.avatar_asset,
            &mut self.avatar_url,
        )
    }
}

impl Author {
    /// This person's saved name and picture on a message identity.
    pub fn apply_person(&mut self, update: &PersonUpdate) -> bool {
        if self.id == update.id
            && let Some(admin) = update.admin
        {
            self.admin = admin;
        }
        update.apply(
            &self.id,
            None,
            &mut self.name,
            &mut self.avatar_id,
            &mut self.avatar_asset,
            &mut self.avatar_url,
        )
    }
}

impl VoiceOccupant {
    pub fn apply_person(&mut self, update: &PersonUpdate) -> bool {
        update.apply(
            &self.id,
            None,
            &mut self.name,
            &mut self.avatar_id,
            &mut self.avatar_asset,
            &mut self.avatar_url,
        )
    }
}

impl Reactor {
    pub fn apply_person(&mut self, update: &PersonUpdate) -> bool {
        if self.id != update.id {
            return false;
        }
        if update.username.is_some() {
            self.username.clone_from(&update.username);
        }
        if update.display_name.is_some() {
            self.display_name.clone_from(&update.display_name);
        }
        if update.avatar_id.is_some() {
            self.avatar_id = update.avatar_id;
        }
        self.avatar_asset.clone_from(&update.avatar_asset);
        self.avatar_url.clone_from(&update.avatar_url);
        true
    }
}

impl Account {
    /// Always three: the server's list, filled from the defaults.
    pub fn quick_reactions(&self) -> Vec<String> {
        let mut quick: Vec<String> = self.quick_reactions.iter().take(3).cloned().collect();
        for default in DEFAULT_QUICK_REACTIONS {
            if quick.len() < 3 && !quick.iter().any(|emoji| emoji == default) {
                quick.push(default.to_owned());
            }
        }
        quick
    }

    /// Your own profile saved on another device.
    pub fn apply_person(&mut self, update: &PersonUpdate) -> bool {
        if self.id != update.id {
            return false;
        }
        if update.username.is_some() {
            self.username.clone_from(&update.username);
        }
        if update.display_name.is_some() {
            self.display_name.clone_from(&update.display_name);
        }
        if update.avatar_id.is_some() {
            self.avatar_id = update.avatar_id;
        }
        self.avatar_asset.clone_from(&update.avatar_asset);
        self.avatar_url.clone_from(&update.avatar_url);
        true
    }
}

impl Space {
    /// A `space.updated` push (or a save here): its name and icon. Other
    /// spaces are untouched; returns whether this was the one.
    pub fn apply_space(&mut self, update: &Space) -> bool {
        if self.id != update.id {
            return false;
        }
        self.name.clone_from(&update.name);
        self.icon_asset.clone_from(&update.icon_asset);
        self.icon_url.clone_from(&update.icon_url);
        true
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    #[serde(default)]
    pub avatar_id: Option<i32>,
    /// A custom picture replacing the mascot: `avatarAsset` is its stable
    /// cache key and `avatarUrl` its signed URL. Old servers omit both.
    #[serde(default)]
    pub avatar_asset: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    pub username: Option<String>,
    pub display_name: Option<String>,
    #[serde(default)]
    pub debug_enabled: bool,
    /// On the Caper feedback team: `GET /api/account/me` sends `true`, and
    /// omits it for everyone else. Shows the Feedback inbox.
    #[serde(default)]
    pub feedback_team: bool,
    /// The app-review account: `GET /api/account/me` sends `true`, and omits
    /// it for everyone else. Read-only channels say why it can't post.
    #[serde(default)]
    pub review_account: bool,
    /// The hover bar's reactions: the account's most used in the last 30
    /// days, then defaults. Old servers omit it; read it with
    /// [`Account::quick_reactions`].
    #[serde(default)]
    pub quick_reactions: Vec<String>,
    /// The account's own typing status. Old servers omit it.
    #[serde(default)]
    pub typing_status: Option<TypingStatus>,
}

/// `GET/PUT /api/account/typing-status`, `typingStatus` on
/// `/api/account/me` and on a `typing.updated` author: up to three Unicode
/// emoji shown instead of the typing dots, and a word that replaces "typing"
/// (`None` for the plain word). See [`crate::typing_status`].
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct TypingStatus {
    #[serde(default)]
    pub emojis: Vec<String>,
    #[serde(default)]
    pub verb: Option<String>,
}

/// The quick reactions for an account that hasn't reacted (and old servers).
pub const DEFAULT_QUICK_REACTIONS: [&str; 3] = ["\u{1f44d}", "\u{2764}\u{fe0f}", "\u{1f602}"];

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Inviter {
    pub username: String,
    pub display_name: String,
    #[serde(default)]
    pub admin: bool,
    #[serde(default)]
    pub avatar_id: Option<i32>,
    /// A custom picture replacing the mascot: `avatarAsset` is its stable
    /// cache key and `avatarUrl` its signed URL. Old servers omit both.
    #[serde(default)]
    pub avatar_asset: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UnreadChannel {
    pub id: String,
    pub last_seq: String,
    #[serde(default)]
    pub read_seq: Option<String>,
    #[serde(default)]
    pub unread_count: Option<u64>,
    /// Unread messages that @mention or reply to the reader.
    #[serde(default)]
    pub mention_count: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct UnreadSpace {
    pub id: String,
    pub channels: Vec<UnreadChannel>,
}

#[derive(Clone, Deserialize)]
pub struct UnreadSpaces {
    pub spaces: Vec<UnreadSpace>,
    #[serde(default, rename = "feedbackWaiting")]
    pub feedback_waiting: u64,
    /// Authoritative messages plus pending invitations/requests. Old servers omit it.
    #[serde(default, rename = "badgeCount")]
    pub badge_count: Option<u64>,
}

impl UnreadSpaces {
    /// `channel`'s read and last sequences while it has unread messages,
    /// and how many: where a visit's "New messages" divider goes, and its
    /// unread banner's count.
    pub fn boundary(&self, channel: &str) -> Option<(u64, u64, u64)> {
        self.spaces
            .iter()
            .flat_map(|space| &space.channels)
            .find(|entry| entry.id == channel)
            .and_then(|entry| {
                if entry.unread_count == Some(0) {
                    return None;
                }
                let read = sequence(entry.read_seq.as_deref()?).ok()?;
                let last = sequence(&entry.last_seq).ok()?;
                (read < last).then_some((read, last, entry.unread_count.unwrap_or(0)))
            })
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Space {
    pub id: String,
    pub name: String,
    pub owner_id: String,
    pub inviter: Option<Inviter>,
    #[serde(default)]
    pub demo: bool,
    /// The official Caper space, shown with an Official badge. Only the
    /// server sets it; old servers omit it.
    #[serde(default)]
    pub official: bool,
    /// A custom icon replacing the initial: `iconAsset` is its stable cache
    /// key and `iconUrl` its signed URL. Old servers omit both.
    #[serde(default)]
    pub icon_asset: Option<String>,
    #[serde(default)]
    pub icon_url: Option<String>,
    /// Your space permission bits (`permissions::bits`). Old servers and
    /// `space.updated` summaries omit them: `bits` falls back.
    #[serde(default, deserialize_with = "crate::permissions::optional_bits")]
    pub permissions: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Channel {
    pub id: String,
    pub space_id: String,
    pub name: String,
    pub private: bool,
    /// Older servers predate explicit channel membership; their channels were joined.
    #[serde(default = "default_joined")]
    pub joined: bool,
    /// The category the sidebar lists this channel under, if any.
    #[serde(default)]
    pub category_id: Option<String>,
    /// Your permission bits in this channel; old servers omit them.
    #[serde(default, deserialize_with = "crate::permissions::optional_bits")]
    pub permissions: Option<u64>,
}

/// An owner-named group of channels, titled with an optional emoji.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChannelCategory {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub emoji: Option<String>,
}

impl ChannelCategory {
    /// The heading text: the emoji, then the name.
    pub fn title(&self) -> String {
        match &self.emoji {
            Some(emoji) => format!("{emoji} {}", self.name),
            None => self.name.clone(),
        }
    }
}

fn default_joined() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChannelInvitation {
    pub channel: Channel,
    pub inviter: Inviter,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DirectPeer {
    #[serde(default)]
    pub admin: bool,
    pub id: String,
    pub username: String,
    pub display_name: String,
    #[serde(default)]
    pub avatar_id: Option<i32>,
    /// A custom picture replacing the mascot: `avatarAsset` is its stable
    /// cache key and `avatarUrl` its signed URL. Old servers omit both.
    #[serde(default)]
    pub avatar_asset: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    /// The server's "Caper" account: messages there reach the feedback team.
    /// Old servers omit it.
    #[serde(default)]
    pub team: bool,
}

/// Whether a DM is a message request. Old servers omit it: `Accepted`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DirectStatus {
    #[default]
    Accepted,
    /// You started it; they have not accepted yet.
    Outgoing,
    /// A request to you from someone you have no accepted DM with.
    Incoming,
}

fn direct_status<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<DirectStatus, D::Error> {
    Ok(
        match Option::<String>::deserialize(deserializer)?.as_deref() {
            Some("outgoing") => DirectStatus::Outgoing,
            Some("incoming") => DirectStatus::Incoming,
            _ => DirectStatus::Accepted,
        },
    )
}

/// A group DM's name and members (`GET /api/dms?groups=1`).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DirectGroup {
    /// `None` shows `title`, the other members' names.
    #[serde(default)]
    pub name: Option<String>,
    pub title: String,
    /// Who started it (or took over); only they remove others.
    pub owner_id: String,
    /// In join order, you included. They carry a DM peer's fields.
    pub members: Vec<DirectPeer>,
}

/// Groups hold up to ten people, you included.
pub const GROUP_MEMBER_LIMIT: usize = 10;
/// Under "No messages yet." in a group.
pub const GROUP_EMPTY_NOTE: &str = "Only the people in this group can read it.";
/// Under the Group settings name field.
pub const GROUP_NAME_NOTE: &str =
    "Leave it empty to show members’ names. Everyone in the group sees it.";
/// Under the Group settings username field.
pub const GROUP_ADD_NOTE: &str = "You can add people you already have a DM with.";
/// The Group settings username field once the group is full.
pub const GROUP_FULL_PLACEHOLDER: &str = "Groups hold up to 10 people";
/// In the "Leave <title>?" confirmation.
pub const LEAVE_GROUP_NOTE: &str = "You’ll stop getting its messages and it leaves your list. Your messages stay, and anyone in the group can add you back.";
/// When New message's people already make up one of your groups.
pub const EXISTING_GROUP_NOTE: &str = "You already have a group with these people.";
/// Under the New message title.
pub const NEW_MESSAGE_NOTE: &str = "Message one person, or add more to start a group of up to 10.";

impl DirectGroup {
    /// The group's picture as on web: two of its other members, the front
    /// one first (just one when you are alone with them, yourself when
    /// everyone else left).
    pub fn faces(&self, me: Option<&str>) -> Vec<&DirectPeer> {
        let others: Vec<&DirectPeer> = self
            .members
            .iter()
            .filter(|member| Some(member.id.as_str()) != me)
            .collect();
        let pool = if others.is_empty() {
            self.members.iter().collect()
        } else {
            others
        };
        pool.into_iter().take(2).collect()
    }

    pub fn is_owner(&self, me: Option<&str>) -> bool {
        me == Some(self.owner_id.as_str())
    }

    pub fn full(&self) -> bool {
        self.members.len() >= GROUP_MEMBER_LIMIT
    }

    /// "Members N of 10" in Group settings.
    pub fn count_label(&self) -> String {
        format!("{} of {GROUP_MEMBER_LIMIT}", self.members.len())
    }

    /// A Group settings member's second line: "@maya · Owner · You".
    pub fn member_detail(&self, member: &DirectPeer, me: Option<&str>) -> String {
        let mut detail = format!("@{}", member.username);
        if member.id == self.owner_id {
            detail.push_str(" · Owner");
        }
        if Some(member.id.as_str()) == me {
            detail.push_str(" · You");
        }
        detail
    }

    /// The owner removes anyone but themselves (who leave instead).
    pub fn can_remove(&self, member: &str, me: Option<&str>) -> bool {
        self.is_owner(me) && Some(member) != me
    }

    /// `@`-mention candidates: everyone in it but you.
    pub fn others(&self, me: Option<&str>) -> impl Iterator<Item = &DirectPeer> {
        self.members
            .iter()
            .filter(move |member| Some(member.id.as_str()) != me)
    }
}

/// The group whose current members are exactly these accounts (you
/// included), which New message offers to open instead of starting another.
pub fn group_with<'a>(
    conversations: &'a [DirectConversation],
    accounts: &[&str],
) -> Option<&'a DirectConversation> {
    let wanted: BTreeSet<&str> = accounts.iter().copied().collect();
    conversations.iter().find(|direct| {
        direct.group.as_ref().is_some_and(|group| {
            group.members.len() == wanted.len()
                && group
                    .members
                    .iter()
                    .all(|member| wanted.contains(member.id.as_str()))
        })
    })
}

/// A two-person DM (or your notes) has `peer`; a group DM has `group`
/// instead. Rows with neither are dropped when the list decodes.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DirectConversation {
    pub id: String,
    #[serde(default)]
    pub peer: Option<DirectPeer>,
    #[serde(default)]
    pub group: Option<DirectGroup>,
    pub last_seq: String,
    pub read_seq: String,
    /// Authoritative incoming timeline message count; old servers omit it.
    #[serde(default)]
    pub unread_count: Option<u64>,
    #[serde(default, deserialize_with = "direct_status")]
    pub status: DirectStatus,
    /// You blocked the peer (they are never told). Old servers omit it.
    #[serde(default)]
    pub blocked: bool,
}

/// Under "No messages yet." in the Caper DM.
pub const TEAM_DM_NOTE: &str = "Messages here go to the Caper team.";

/// "Who can message you" in Privacy settings: each choice's saved
/// value, label and the note under it.
pub const DM_PRIVACY: [(&str, &str, Option<&str>); 3] = [
    (
        "anyone",
        "Anyone",
        Some("New conversations start as message requests."),
    ),
    ("spaces", "People in my spaces", None),
    (
        "nobody",
        "No one new",
        Some("Existing conversations stay open."),
    ),
];

/// How to request account deletion, linked from Privacy settings (Google Play
/// requires an in-app path; requests go by email).
pub const DELETE_ACCOUNT_URL: &str = "https://caper.chat/privacy#delete-account";

/// Public legal pages, linked from Settings → About.
pub const PRIVACY_URL: &str = "https://caper.chat/privacy";
pub const TERMS_URL: &str = "https://caper.chat/terms";

impl DirectConversation {
    /// Messages past your read cursor. A known zero count overrides cursor
    /// activity (edits and reactions also advance it).
    pub fn has_unread(&self) -> bool {
        self.unread_count != Some(0)
            && sequence(&self.last_seq).unwrap_or(0) > sequence(&self.read_seq).unwrap_or(0)
    }

    /// The note after a DM row's name, as on web: you blocked them
    /// (`blocked` also counts a block this list does not show yet), or
    /// they haven't accepted yet.
    pub fn row_suffix(&self, blocked: bool) -> Option<&'static str> {
        if self.blocked || blocked {
            Some("Blocked")
        } else if self.status == DirectStatus::Outgoing {
            Some("Request sent")
        } else {
            None
        }
    }

    /// Under "No messages yet." in this DM (your own DM has its own line).
    pub fn empty_note(&self) -> String {
        match &self.peer {
            Some(peer) if peer.team => TEAM_DM_NOTE.to_owned(),
            Some(peer) => format!(
                "Only you and {} can read this conversation.",
                peer.display_name
            ),
            None => GROUP_EMPTY_NOTE.to_owned(),
        }
    }

    pub fn is_group(&self) -> bool {
        self.group.is_some()
    }

    /// What it is called: the peer's name, or the group's title.
    pub fn title(&self) -> &str {
        match (&self.group, &self.peer) {
            (Some(group), _) => &group.title,
            (None, Some(peer)) => &peer.display_name,
            (None, None) => "",
        }
    }

    /// The other person's account ID in a two-person DM; `None` in a group.
    pub fn peer_id(&self) -> Option<&str> {
        self.peer.as_ref().map(|peer| peer.id.as_str())
    }

    /// A two-person DM (or your notes, when `id` is yours) with this account.
    pub fn is_with(&self, id: &str) -> bool {
        self.peer_id() == Some(id)
    }

    /// Everyone named in the row: the peer, or the group's members.
    pub fn people(&self) -> impl Iterator<Item = &DirectPeer> {
        self.peer
            .iter()
            .chain(self.group.iter().flat_map(|group| &group.members))
    }

    /// Someone's saved name and picture on every copy this row holds.
    pub fn apply_person(&mut self, update: &PersonUpdate) -> bool {
        let mut changed = false;
        if let Some(peer) = &mut self.peer {
            changed |= peer.apply_person(update);
        }
        if let Some(group) = &mut self.group {
            for member in &mut group.members {
                changed |= member.apply_person(update);
            }
        }
        changed
    }

    /// The owner removed someone (`DELETE` answers without the row): the
    /// copy here drops them until the list reloads.
    pub fn without_member(&mut self, member: &str) {
        if let Some(group) = &mut self.group {
            group.members.retain(|item| item.id != member);
        }
    }
}

/// `GET /api/blocks` entry: an account you blocked.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BlockedAccount {
    pub id: String,
    pub username: String,
    pub display_name: String,
    #[serde(default)]
    pub avatar_id: Option<i32>,
    /// A custom picture replacing the mascot: `avatarAsset` is its stable
    /// cache key and `avatarUrl` its signed URL. Old servers omit both.
    #[serde(default)]
    pub avatar_asset: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
}

impl From<&DirectPeer> for BlockedAccount {
    /// The DM's other person, as Block and Unblock name them.
    fn from(peer: &DirectPeer) -> Self {
        Self {
            id: peer.id.clone(),
            username: peer.username.clone(),
            display_name: peer.display_name.clone(),
            avatar_id: peer.avatar_id,
            avatar_asset: peer.avatar_asset.clone(),
            avatar_url: peer.avatar_url.clone(),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Blocks {
    pub blocks: Vec<BlockedAccount>,
}

/// `GET/PUT /api/account/privacy`: who can start a DM with you, as
/// `anyone`, `spaces` or `nobody`.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Privacy {
    pub direct_messages: String,
}

/// An account, space or channel notification level. DMs use only `Nothing`
/// (notifications off). Unknown future values read as `Mentions`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationLevel {
    All,
    Mentions,
    Nothing,
}

impl NotificationLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Mentions => "mentions",
            Self::Nothing => "nothing",
        }
    }
}

impl<'de> Deserialize<'de> for NotificationLevel {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "all" => Self::All,
            "nothing" => Self::Nothing,
            _ => Self::Mentions,
        })
    }
}

/// `GET/PUT /api/notifications/settings`. Desktop never changes `mobile`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NotificationSettings {
    pub level: NotificationLevel,
    pub mobile: String,
    #[serde(default = "voice_started_default")]
    pub voice_started: bool,
    /// Do Not Disturb: `forever`, an RFC 3339 time, or `None` (off).
    #[serde(default)]
    pub paused_until: Option<String>,
    /// The status the account chose; Do Not Disturb is `paused_until`.
    #[serde(default)]
    pub presence: PresenceChoice,
    #[serde(default)]
    pub overrides: Vec<NotificationOverride>,
}

/// The account's chosen `presence`: `Online` follows activity (online or
/// idle), `Idle` always shows idle, `Invisible` shows offline to everyone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PresenceChoice {
    #[default]
    Online,
    Idle,
    Invisible,
}

impl PresenceChoice {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Online => "online",
            Self::Idle => "idle",
            Self::Invisible => "invisible",
        }
    }
}

impl<'de> Deserialize<'de> for PresenceChoice {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(
            match Option::<String>::deserialize(deserializer)?.as_deref() {
                Some("idle") => Self::Idle,
                Some("invisible") => Self::Invisible,
                _ => Self::Online,
            },
        )
    }
}

/// A space (`spaceId`), channel (`spaceId` + `channelId`) or DM
/// (`conversationId`) override. `mutedUntil` is an RFC 3339 time or `forever`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NotificationOverride {
    #[serde(default)]
    pub space_id: Option<String>,
    #[serde(default)]
    pub channel_id: Option<String>,
    #[serde(default)]
    pub conversation_id: Option<String>,
    #[serde(default)]
    pub level: Option<NotificationLevel>,
    #[serde(default)]
    pub muted_until: Option<String>,
    #[serde(default)]
    pub voice_started: Option<bool>,
    /// Spaces only: hide its muted channels from the channel list.
    #[serde(default)]
    pub hide_muted_channels: Option<bool>,
}

fn voice_started_default() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize)]
pub struct DirectConversations {
    #[serde(deserialize_with = "named_conversations")]
    pub conversations: Vec<DirectConversation>,
}

/// Drops a row with neither a peer nor a group, which nothing could name.
fn named_conversations<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<DirectConversation>, D::Error> {
    let mut conversations = Vec::<DirectConversation>::deserialize(deserializer)?;
    conversations.retain(|direct| direct.peer.is_some() || direct.group.is_some());
    Ok(conversations)
}

/// Spectators receive identity and status, never media track capabilities.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VoiceOccupant {
    pub id: String,
    #[serde(default)]
    pub avatar_id: Option<i32>,
    /// A custom picture replacing the mascot: `avatarAsset` is its stable
    /// cache key and `avatarUrl` its signed URL. Old servers omit both.
    #[serde(default)]
    pub avatar_asset: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    pub name: String,
    pub muted: bool,
    pub deafened: bool,
    /// Sharing their screen; rosters without screen sharing omit it.
    #[serde(default)]
    pub sharing: bool,
    /// Your own account's seat, on any of your devices. Only the per-channel
    /// spectator roster sends it; others omit it.
    #[serde(default)]
    pub own: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    #[serde(default)]
    pub admin: bool,
    pub id: String,
    #[serde(default)]
    pub avatar_id: Option<i32>,
    /// A custom picture replacing the mascot: `avatarAsset` is its stable
    /// cache key and `avatarUrl` its signed URL. Old servers omit both.
    #[serde(default)]
    pub avatar_asset: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    pub username: String,
    pub display_name: String,
    pub owner: bool,
    /// The roles they hold, never `@everyone`; old servers omit them.
    #[serde(default)]
    pub role_ids: Vec<String>,
}

/// A `GET /api/people` entry: someone who shares an active space or a DM with
/// you (never yourself), for DM `@` suggestions and the space invite and new
/// DM username fields.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    #[serde(default)]
    pub admin: bool,
    pub id: String,
    pub username: String,
    pub display_name: String,
    #[serde(default)]
    pub avatar_id: Option<i32>,
    /// A custom picture replacing the mascot: `avatarAsset` is its stable
    /// cache key and `avatarUrl` its signed URL. Old servers omit both.
    #[serde(default)]
    pub avatar_asset: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct People {
    pub people: Vec<Person>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Spaces {
    pub spaces: Vec<Space>,
    #[serde(default)]
    pub invitations: Vec<Space>,
    #[serde(default)]
    pub limits: Option<SpaceLimits>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SpaceLimits {
    pub owned_spaces: usize,
    pub total_spaces: usize,
    pub channels_per_space: usize,
}

// The server sends `channelInvitations`; the other fields are one word.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SpaceDetail {
    pub space: Space,
    pub channels: Vec<Channel>,
    #[serde(default)]
    pub categories: Vec<ChannelCategory>,
    pub members: Vec<Member>,
    #[serde(default)]
    pub channel_invitations: Vec<ChannelInvitation>,
    /// Private channels you can read: who can read each (owner and grants).
    #[serde(default)]
    pub channel_members: std::collections::BTreeMap<String, Vec<String>>,
    /// The public channel "joined the space" messages go to; `None` when
    /// they're off (and on old servers).
    #[serde(default)]
    pub join_channel_id: Option<String>,
    /// Everyone in the space. `members` holds only the first page when
    /// this is larger (`member_pages`); old servers send none.
    #[serde(default)]
    pub member_count: Option<i64>,
    /// Highest first, `@everyone` last; old servers send none.
    #[serde(default)]
    pub roles: Vec<Role>,
}

/// Pre-indexed colored role lookup for a [`SpaceDetail`].
pub struct RoleColors<'a> {
    by_id: std::collections::HashMap<&'a str, (i64, usize, u32)>,
}

impl RoleColors<'_> {
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// The color of `member`'s highest colored role, matching [`SpaceDetail::member_color`].
    pub fn color(&self, member: &Member) -> Option<u32> {
        if self.by_id.is_empty() || member.role_ids.is_empty() {
            return None;
        }
        member
            .role_ids
            .iter()
            .filter_map(|id| self.by_id.get(id.as_str()).copied())
            .max_by_key(|(position, index, _)| (*position, *index))
            .map(|(_, _, color)| color)
    }
}

/// A space role (`GET /api/spaces/{space}`'s `roles`).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Role {
    pub id: String,
    pub name: String,
    /// An RGB integer, or `None` for no color.
    #[serde(default)]
    pub color: Option<u32>,
    #[serde(default)]
    pub position: i64,
    #[serde(deserialize_with = "crate::permissions::bits")]
    pub permissions: u64,
    #[serde(default)]
    pub everyone: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum OverwriteKind {
    Role,
    Member,
}

impl OverwriteKind {
    /// The path segment: `role` or `member`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Role => "role",
            Self::Member => "member",
        }
    }
}

/// A channel permission overwrite for a role or a member.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Overwrite {
    #[serde(rename = "type")]
    pub kind: OverwriteKind,
    pub id: String,
    #[serde(deserialize_with = "crate::permissions::bits")]
    pub allow: u64,
    #[serde(deserialize_with = "crate::permissions::bits")]
    pub deny: u64,
    #[serde(default)]
    pub name: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Overwrites {
    pub overwrites: Vec<Overwrite>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AuditActor {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub display_name: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct AuditChange {
    pub key: String,
    #[serde(default)]
    pub old: serde_json::Value,
    #[serde(default)]
    pub new: serde_json::Value,
}

/// One audit log entry, newest first.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    pub id: String,
    pub action: String,
    #[serde(default)]
    pub actor: AuditActor,
    #[serde(default)]
    pub target_id: Option<String>,
    #[serde(default)]
    pub target_name: Option<String>,
    #[serde(default)]
    pub channel_id: Option<String>,
    #[serde(default)]
    pub channel_name: Option<String>,
    #[serde(default)]
    pub changes: Vec<AuditChange>,
    #[serde(default)]
    pub created_at: String,
}

/// `GET /api/spaces/{space}/audit-log`: 50 entries and the next page's
/// `before`, `None` at the end.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct AuditPage {
    pub entries: Vec<AuditEntry>,
    #[serde(default)]
    pub next: Option<String>,
}

/// `GET /api/spaces/{id}/members`: a page of members (or a search's
/// results), the next page's `after` (`None` at the end) and everyone in
/// the space.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MemberPage {
    pub members: Vec<Member>,
    #[serde(default)]
    pub next: Option<String>,
    #[serde(default)]
    pub member_count: Option<i64>,
}

/// `GET /api/official-space`: the official Caper space (`None` when there
/// is none), how many members it has, whether you are one, and whether to
/// show the one-time offer to join it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OfficialSpace {
    pub space: Option<Space>,
    #[serde(default)]
    pub member_count: u64,
    #[serde(default)]
    pub member: bool,
    #[serde(default)]
    pub offer: bool,
}

impl Space {
    pub fn is_owner(&self, me: Option<&str>) -> bool {
        me == Some(self.owner_id.as_str())
    }

    /// Your space bits: the server's, else every bit for the owner and the
    /// `@everyone` default for anyone else.
    pub fn bits(&self, me: Option<&str>) -> u64 {
        self.permissions
            .unwrap_or_else(|| crate::permissions::fallback(self.is_owner(me)))
    }

    /// You hold any of `flags` here. The demo space grants nothing.
    pub fn can(&self, me: Option<&str>, flags: u64) -> bool {
        !self.demo && self.bits(me) & flags != 0
    }
}

impl SpaceDetail {
    /// You hold any of the space bits `flags`.
    pub fn can(&self, me: Option<&str>, flags: u64) -> bool {
        self.space.can(me, flags)
    }

    /// No channel to browse and no invitation to accept: the empty stage
    /// points people at whoever can add channels instead of Browse.
    pub fn has_no_channels(&self) -> bool {
        self.channels.is_empty() && self.channel_invitations.is_empty()
    }

    /// The owner, unless that's `me`; the API lists them first.
    pub fn owner_other_than(&self, me: Option<&str>) -> Option<&Member> {
        self.members
            .iter()
            .find(|member| member.owner && Some(member.id.as_str()) != me)
    }

    /// Your bits in `channel`: the server's, else the fallback.
    pub fn channel_bits(&self, channel: &str, me: Option<&str>) -> u64 {
        self.channels
            .iter()
            .find(|item| item.id == channel)
            .and_then(|item| item.permissions)
            .unwrap_or_else(|| crate::permissions::fallback(self.space.is_owner(me)))
    }

    /// You hold any of the channel bits `flags` in `channel`.
    pub fn can_in(&self, channel: &str, me: Option<&str>, flags: u64) -> bool {
        !self.space.demo && self.channel_bits(channel, me) & flags != 0
    }

    /// A reload without bits (an older server) keeps the ones you had.
    pub fn keep_permissions(&mut self, previous: &SpaceDetail) {
        if previous.space.id != self.space.id {
            return;
        }
        if self.space.permissions.is_none() {
            self.space.permissions = previous.space.permissions;
        }
        for channel in &mut self.channels {
            if channel.permissions.is_none() {
                channel.permissions = previous
                    .channels
                    .iter()
                    .find(|item| item.id == channel.id)
                    .and_then(|item| item.permissions);
            }
        }
    }

    pub fn role(&self, id: &str) -> Option<&Role> {
        self.roles.iter().find(|role| role.id == id)
    }

    pub fn everyone_role(&self) -> Option<&Role> {
        self.roles.iter().find(|role| role.everyone)
    }

    /// A member's roles, highest first.
    pub fn member_roles(&self, member: &Member) -> Vec<&Role> {
        let mut roles: Vec<&Role> = self
            .roles
            .iter()
            .filter(|role| !role.everyone && member.role_ids.contains(&role.id))
            .collect();
        roles.sort_by_key(|role| std::cmp::Reverse(role.position));
        roles
    }

    /// The color of a member's highest colored role, for their name.
    pub fn member_color(&self, member: &Member) -> Option<u32> {
        if member.role_ids.is_empty() {
            return None;
        }
        self.roles
            .iter()
            .filter(|role| {
                !role.everyone && role.color.is_some() && member.role_ids.contains(&role.id)
            })
            .max_by_key(|role| role.position)
            .and_then(|role| role.color)
    }

    /// Pre-indexed colored role lookup for a space, avoiding repeated O(R * K)
    /// scans when coloring a list of members.
    pub fn role_colors(&self) -> RoleColors<'_> {
        let by_id = self
            .roles
            .iter()
            .enumerate()
            .filter_map(|(index, role)| {
                (!role.everyone)
                    .then_some(role.color)
                    .flatten()
                    .map(|color| (role.id.as_str(), (role.position, index, color)))
            })
            .collect();
        RoleColors { by_id }
    }

    /// Map of member ID to highest colored role color for all members in this
    /// space detail that have a colored role.
    pub fn member_colors(&self) -> std::collections::HashMap<&str, u32> {
        let lookup = self.role_colors();
        if lookup.is_empty() {
            return std::collections::HashMap::new();
        }
        self.members
            .iter()
            .filter_map(|member| {
                lookup
                    .color(member)
                    .map(|color| (member.id.as_str(), color))
            })
            .collect()
    }

    /// Your rank: the highest position among your roles (`@everyone` is
    /// 0); the owner outranks every role. `members` are any others known
    /// besides the first page (`member_pages`).
    pub fn rank<'a>(
        &'a self,
        me: Option<&str>,
        members: impl IntoIterator<Item = &'a Member>,
    ) -> i64 {
        if self.space.is_owner(me) {
            return i64::MAX;
        }
        let Some(me) = me else {
            return 0;
        };
        self.members
            .iter()
            .chain(members)
            .find(|member| member.id == me)
            .map_or(0, |member| self.member_rank(member))
    }

    /// A member's rank: their highest role's position, the owner above all.
    pub fn member_rank(&self, member: &Member) -> i64 {
        if member.owner || member.id == self.space.owner_id {
            return i64::MAX;
        }
        self.roles
            .iter()
            .filter(|role| !role.everyone && member.role_ids.contains(&role.id))
            .map(|role| role.position)
            .max()
            .unwrap_or(0)
    }

    /// You can remove `member` from the space: Remove members and a rank
    /// above theirs. Nobody removes the owner or themselves.
    pub fn can_remove(&self, member: &Member, me: Option<&str>, rank: i64) -> bool {
        Some(member.id.as_str()) != me
            && self.can(me, crate::permissions::REMOVE_MEMBERS)
            && rank > self.member_rank(member)
    }

    /// You can change `role`: Manage roles and a rank above it (anyone with
    /// Manage roles edits `@everyone`).
    pub fn can_edit_role(&self, role: &Role, me: Option<&str>, rank: i64) -> bool {
        self.can(me, crate::permissions::MANAGE_ROLES) && (role.everyone || role.position < rank)
    }

    /// The roles you can give or take away: below your rank.
    pub fn assignable_roles(&self, me: Option<&str>, rank: i64) -> Vec<&Role> {
        if !self.can(me, crate::permissions::MANAGE_ROLES) {
            return Vec::new();
        }
        self.roles
            .iter()
            .filter(|role| !role.everyone && role.position < rank)
            .collect()
    }

    /// The channel's overwrites in the list's order: `@everyone`, then
    /// roles highest first, then members. `@everyone` is always there,
    /// empty when the server has none for it.
    pub fn ordered_overwrites(&self, overwrites: &[Overwrite]) -> Vec<Overwrite> {
        let mut out = Vec::with_capacity(overwrites.len() + 1);
        if let Some(everyone) = self.everyone_role() {
            out.push(
                overwrites
                    .iter()
                    .find(|item| item.kind == OverwriteKind::Role && item.id == everyone.id)
                    .cloned()
                    .unwrap_or_else(|| Overwrite {
                        kind: OverwriteKind::Role,
                        id: everyone.id.clone(),
                        allow: 0,
                        deny: 0,
                        name: everyone.name.clone(),
                    }),
            );
        }
        let mut roles: Vec<&Overwrite> = overwrites
            .iter()
            .filter(|item| {
                item.kind == OverwriteKind::Role
                    && !out.iter().any(|seen: &Overwrite| seen.id == item.id)
            })
            .collect();
        roles.sort_by_key(|item| {
            std::cmp::Reverse(self.role(&item.id).map_or(i64::MIN, |role| role.position))
        });
        out.extend(roles.into_iter().cloned());
        out.extend(
            overwrites
                .iter()
                .filter(|item| item.kind == OverwriteKind::Member)
                .cloned(),
        );
        for item in &mut out {
            if let Some(role) = self
                .role(&item.id)
                .filter(|_| item.kind == OverwriteKind::Role)
            {
                item.name.clone_from(&role.name);
            }
        }
        out
    }

    /// The sidebar's joined channels in order: those outside any category
    /// first (`None`), then each category with its channels. Categories with no
    /// joined channels appear only when `include_empty` (owners fill them).
    pub fn channel_groups(
        &self,
        include_empty: bool,
    ) -> Vec<(Option<&ChannelCategory>, Vec<&Channel>)> {
        let joined = || self.channels.iter().filter(|channel| channel.joined);
        let known = |id: &Option<String>| {
            id.as_ref()
                .is_some_and(|id| self.categories.iter().any(|category| &category.id == id))
        };
        let mut groups = vec![(
            None,
            joined()
                .filter(|channel| !known(&channel.category_id))
                .collect::<Vec<_>>(),
        )];
        for category in &self.categories {
            let channels: Vec<&Channel> = joined()
                .filter(|channel| channel.category_id.as_deref() == Some(category.id.as_str()))
                .collect();
            if include_empty || !channels.is_empty() {
                groups.push((Some(category), channels));
            }
        }
        groups
    }

    /// A private channel's readers, then the rest of the space, each in the
    /// space's order; `None` for public channels and older APIs.
    pub fn member_groups(&self, channel: Option<&str>) -> Option<(Vec<&Member>, Vec<&Member>)> {
        let ids: std::collections::HashSet<&str> = self
            .channel_members
            .get(channel?)?
            .iter()
            .map(String::as_str)
            .collect();
        Some(
            self.members
                .iter()
                .partition(|member| ids.contains(member.id.as_str())),
        )
    }

    /// The members in the order the member list shows them for `channel`.
    pub fn member_order(&self, channel: Option<&str>) -> Vec<&Member> {
        self.member_groups(channel).map_or_else(
            || self.members.iter().collect(),
            |(readers, others)| readers.into_iter().chain(others).collect(),
        )
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Author {
    pub id: String,
    #[serde(default)]
    pub avatar_id: Option<i32>,
    /// A custom picture replacing the mascot: `avatarAsset` is its stable
    /// cache key and `avatarUrl` its signed URL. Old servers omit both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar_asset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar_url: Option<String>,
    pub name: String,
    pub is_guest: bool,
    /// A Caper admin (feedback team member) wrote it, stamped by the server
    /// at send time, so a look-alike display name can't claim it. Old servers
    /// omit it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub admin: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Content {
    pub version: u8,
    #[serde(rename = "type")]
    pub kind: String,
    pub text: String,
    /// Additive on version 1 `text` content. Malformed entries are skipped so
    /// one bad file never rejects a message or a history page.
    #[serde(
        default,
        deserialize_with = "tolerant_attachments",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub attachments: Vec<Attachment>,
    /// Server-resolved `@` mentions in first-appearance order. Older messages
    /// and older servers omit it.
    #[serde(
        default,
        deserialize_with = "mention_entries",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub mentions: Vec<Mention>,
    /// Link preview cards, stored by the server a moment after the message
    /// (docs/media.md "Link embeds"). Malformed cards are skipped, like files.
    #[serde(
        default,
        deserialize_with = "tolerant_embeds",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub embeds: Vec<Embed>,
    /// The author removed the composer's preview: no cards are made, and
    /// edits keep it.
    #[serde(
        default,
        rename = "suppressEmbeds",
        deserialize_with = "only_true",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub suppress_embeds: bool,
    /// A KLIPY GIF or sticker shown below the text (`type` stays `text`).
    /// Only values passing the shared rules are kept; anything else, or a
    /// newer shape, leaves the text alone and never rejects the message.
    #[serde(
        default,
        deserialize_with = "crate::klipy::tolerant",
        skip_serializing_if = "Option::is_none"
    )]
    pub gif: Option<crate::klipy::Gif>,
    /// `"joined"`: the server announced its author joining the space
    /// (`crate::joins`); `text` is the fallback older clients show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AttachmentKind {
    Image,
    Video,
    Audio,
    File,
}

/// Server-side processing state. Old payloads have none and are ready.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AttachmentStatus {
    Processing,
    #[default]
    Ready,
    Failed,
}

impl AttachmentStatus {
    fn is_ready(&self) -> bool {
        *self == Self::Ready
    }
}

impl AttachmentKind {
    fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "image" => Self::Image,
            "video" => Self::Video,
            "audio" => Self::Audio,
            "file" => Self::File,
            _ => return None,
        })
    }
}

/// A file on a message, as the API describes it. URLs are signed per response
/// and expire; `preview` only says a preview object exists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub id: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub spoiler: bool,
    pub kind: AttachmentKind,
    pub content_type: String,
    pub name: String,
    pub size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(
        skip_serializing_if = "std::ops::Not::not",
        serialize_with = "preview_marker"
    )]
    pub preview: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_url: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unavailable: bool,
    /// Absent (ready) is not written back, so old payloads round-trip.
    #[serde(skip_serializing_if = "AttachmentStatus::is_ready")]
    pub status: AttachmentStatus,
    /// A GIF or animated image stored as a silent looping MP4.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub animated: bool,
    /// A recorded voice message (`audio/mp4` once the server has normalised
    /// it), drawn as a voice player instead of a file card.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub voice: bool,
    /// Standard base64 of 1–256 peak bytes (0–255, normalised to the
    /// recording's loudest slice). Absent draws a flat placeholder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waveform: Option<String>,
    /// Absent or an unknown status: transcription is unavailable here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcript: Option<Transcript>,
    /// Latest ephemeral `attachment.progress` percent while processing.
    #[serde(skip)]
    pub progress: Option<u8>,
}

/// A voice message's automatic transcript (`transcript.status`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Transcript {
    Pending,
    Ready { text: String },
    Failed,
}

impl Transcript {
    /// Unknown future statuses and malformed values read as absent.
    pub fn parse(value: &serde_json::Value) -> Option<Self> {
        let object = value.as_object()?;
        Some(match object.get("status")?.as_str()? {
            "pending" => Self::Pending,
            "ready" => Self::Ready {
                text: object
                    .get("text")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            },
            "failed" => Self::Failed,
            _ => return None,
        })
    }
}

/// What a voice message shows under its player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranscriptView<'a> {
    /// `failed`, absent, unknown or empty: no transcript UI at all.
    Hidden,
    /// "Transcribing…"
    Pending,
    Text(&'a str),
}

/// Prefer a visible voice transcript when a quote has no typed text.
pub fn attachments_label(attachments: &[Attachment]) -> &str {
    for attachment in attachments {
        if attachment.kind == AttachmentKind::Audio
            && !attachment.spoiler
            && !attachment.unavailable
        {
            match attachment.transcript_view() {
                TranscriptView::Text(text) => return text,
                TranscriptView::Pending => return "Transcribing…",
                TranscriptView::Hidden => {}
            }
        }
    }
    if attachments.iter().any(|attachment| attachment.voice) {
        "Voice message"
    } else {
        "Attachment"
    }
}

fn preview_marker<S: serde::Serializer>(_: &bool, serializer: S) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeMap;
    serializer.serialize_map(Some(0))?.end()
}

impl Attachment {
    /// Reply quotes never reveal spoilers or download video/animated originals.
    pub fn reply_preview_source(&self) -> Option<&str> {
        if self.spoiler || self.unavailable || self.status != AttachmentStatus::Ready {
            return None;
        }
        if !matches!(self.kind, AttachmentKind::Image | AttachmentKind::Video) {
            return None;
        }
        self.preview_url.as_deref().or_else(|| {
            (self.kind == AttachmentKind::Image
                && !self.animated
                && matches!(
                    self.content_type.as_str(),
                    "image/png"
                        | "image/jpeg"
                        | "image/webp"
                        | "image/avif"
                        | "image/bmp"
                        | "image/tiff"
                ))
            .then_some(self.url.as_deref())
            .flatten()
        })
    }

    /// Mirrors web `isChatAttachment`: required strings and kind, optional
    /// non-negative numbers, and only http(s) URLs.
    pub fn parse(value: &serde_json::Value) -> Option<Self> {
        let object = value.as_object()?;
        let text = |name: &str| object.get(name)?.as_str().map(str::to_owned);
        let optional_number = |name: &str| -> Result<Option<u64>, ()> {
            match object.get(name) {
                None | Some(serde_json::Value::Null) => Ok(None),
                Some(value) => value
                    .as_u64()
                    .or_else(|| {
                        value
                            .as_f64()
                            .filter(|number| number.is_finite() && *number >= 0.0)
                            .map(|number| number.round() as u64)
                    })
                    .map(Some)
                    .ok_or(()),
            }
        };
        let optional_url = |name: &str| -> Result<Option<String>, ()> {
            match object.get(name) {
                None | Some(serde_json::Value::Null) => Ok(None),
                Some(serde_json::Value::String(url))
                    if url.starts_with("https://") || url.starts_with("http://") =>
                {
                    Ok(Some(url.clone()))
                }
                Some(_) => Err(()),
            }
        };
        let id = text("id").filter(|id| !id.is_empty())?;
        let size = object.get("size")?;
        let size = size.as_u64().or_else(|| {
            size.as_f64()
                .filter(|number| number.is_finite() && *number >= 0.0)
                .map(|number| number as u64)
        })?;
        let dimension = |name: &str| -> Result<Option<u32>, ()> {
            optional_number(name)?
                .map(|value| u32::try_from(value).map_err(|_| ()))
                .transpose()
        };
        Some(Self {
            id,
            spoiler: object.get("spoiler") == Some(&serde_json::Value::Bool(true)),
            kind: AttachmentKind::parse(object.get("kind")?.as_str()?)?,
            content_type: text("contentType")?,
            name: text("name")?,
            size,
            width: dimension("width").ok()?,
            height: dimension("height").ok()?,
            duration_ms: optional_number("durationMs").ok()?,
            preview: object
                .get("preview")
                .is_some_and(serde_json::Value::is_object),
            url: optional_url("url").ok()?,
            preview_url: optional_url("previewUrl").ok()?,
            unavailable: object.get("unavailable") == Some(&serde_json::Value::Bool(true)),
            // Unknown future states read as ready: the URLs decide what shows.
            status: match object.get("status").and_then(serde_json::Value::as_str) {
                Some("processing") => AttachmentStatus::Processing,
                Some("failed") => AttachmentStatus::Failed,
                _ => AttachmentStatus::Ready,
            },
            animated: object.get("animated") == Some(&serde_json::Value::Bool(true)),
            voice: object.get("voice") == Some(&serde_json::Value::Bool(true)),
            // Kept as sent; it is decoded (and resampled) where it is drawn.
            waveform: object
                .get("waveform")
                .and_then(serde_json::Value::as_str)
                .filter(|waveform| !waveform.is_empty())
                .map(str::to_owned),
            transcript: object.get("transcript").and_then(Transcript::parse),
            progress: None,
        })
    }

    /// The transcript UI for this attachment: none unless it is a voice
    /// message whose transcript is pending or has visible text.
    pub fn transcript_view(&self) -> TranscriptView<'_> {
        match &self.transcript {
            _ if !self.voice => TranscriptView::Hidden,
            Some(Transcript::Pending) => TranscriptView::Pending,
            Some(Transcript::Ready { text }) if !text.trim().is_empty() => {
                TranscriptView::Text(text.trim())
            }
            _ => TranscriptView::Hidden,
        }
    }
}

/// Never fails: a missing, null or non-array field is no attachments, and
/// malformed entries are dropped.
fn tolerant_attachments<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Attachment>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_array()
        .map(|items| items.iter().filter_map(Attachment::parse).collect())
        .unwrap_or_default())
}

/// A `content.mentions` entry: `user` (with `id`/`username`), `everyone`,
/// `here` or `feedback` (the message asked the Caper team, written `@feedback`
/// or `@caper`). Other types are future additions; readers ignore them.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Mention {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, alias = "name", skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
}

/// Mentions only decorate text, so a missing, `null` or unexpected list, or an
/// entry shaped differently by a newer server, never rejects the message.
fn mention_entries<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Mention>, D::Error> {
    Ok(match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Array(entries) => entries
            .into_iter()
            .filter_map(|entry| serde_json::from_value(entry).ok())
            .collect(),
        _ => Vec::new(),
    })
}

/// `true` only for a JSON `true`; anything else (absent, `null`, another
/// type) is `false` rather than a rejected message.
fn only_true<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    Ok(serde_json::Value::deserialize(deserializer)? == serde_json::Value::Bool(true))
}

/// A link preview card, version 1 (docs/media.md "Link embeds"; web
/// `apps/web/src/chat/embeds.ts`). Every string is plain text, and every link,
/// avatar and poster is http(s).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Embed {
    pub version: u8,
    /// The link as posted: what the card opens.
    pub url: String,
    pub site: EmbedSite,
    /// Drawn in order. Unknown and malformed blocks were skipped.
    pub blocks: Vec<EmbedBlock>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EmbedSite {
    pub name: String,
    /// From the posted URL, never the page, so it is always shown.
    pub domain: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum EmbedBlock {
    Author {
        name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        handle: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        url: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        icon: Option<String>,
    },
    Title {
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        url: Option<String>,
    },
    Text {
        text: String,
    },
    /// One to four images; `thumbnail` is one small image beside the text.
    Images {
        items: Vec<EmbedImage>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        thumbnail: bool,
    },
    /// A direct MP4/WebM; `gif` loops muted without controls.
    Video {
        url: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        poster: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        width: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        height: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        gif: bool,
    },
    /// A YouTube, Vimeo or Twitch player. Native apps load `play`, Caper's
    /// own page holding only that player, never the provider directly.
    Player {
        provider: String,
        id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        play: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        poster: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        width: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        height: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        start: Option<u64>,
    },
    Footer {
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        timestamp: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EmbedImage {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alt: Option<String>,
}

/// Web's field rules: a required string is non-empty; an optional one is
/// absent or any string; a link is http(s); a size is a finite number above 0.
struct Fields<'a>(&'a serde_json::Map<String, serde_json::Value>);

impl Fields<'_> {
    fn text(&self, name: &str) -> Option<String> {
        self.0
            .get(name)?
            .as_str()
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    }

    /// `Err` for a present field of the wrong type, which rejects the block.
    fn optional_text(&self, name: &str) -> Result<Option<String>, ()> {
        match self.0.get(name) {
            None => Ok(None),
            Some(serde_json::Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => Err(()),
        }
    }

    fn link(&self, name: &str) -> Option<String> {
        self.0
            .get(name)?
            .as_str()
            .filter(|url| http_link(url))
            .map(str::to_owned)
    }

    fn optional_link(&self, name: &str) -> Result<Option<String>, ()> {
        match self.0.get(name) {
            None => Ok(None),
            Some(_) => self.link(name).map(Some).ok_or(()),
        }
    }

    fn optional_size(&self, name: &str) -> Result<Option<f64>, ()> {
        match self.0.get(name) {
            None => Ok(None),
            Some(value) => value
                .as_f64()
                .filter(|size| size.is_finite() && *size > 0.0)
                .map(Some)
                .ok_or(()),
        }
    }

    fn optional_pixels(&self, name: &str) -> Result<Option<u32>, ()> {
        Ok(self
            .optional_size(name)?
            .map(|size| size.round().clamp(1.0, f64::from(u32::MAX)) as u32))
    }
}

/// Web's `/^https?:\/\//i`.
fn http_link(url: &str) -> bool {
    let scheme = |prefix: &str| {
        url.get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    };
    scheme("https://") || scheme("http://")
}

impl EmbedBlock {
    /// A block safe to draw, or `None` for unknown or malformed blocks.
    pub fn parse(value: &serde_json::Value) -> Option<Self> {
        let fields = Fields(value.as_object()?);
        Some(match fields.0.get("type")?.as_str()? {
            "author" => Self::Author {
                name: fields.text("name")?,
                handle: fields.optional_text("handle").ok()?,
                url: fields.optional_link("url").ok()?,
                icon: fields.optional_link("icon").ok()?,
            },
            "title" => Self::Title {
                text: fields.text("text")?,
                url: fields.optional_link("url").ok()?,
            },
            "text" => Self::Text {
                text: fields.text("text")?,
            },
            "images" => {
                let items: Vec<_> = fields
                    .0
                    .get("items")?
                    .as_array()?
                    .iter()
                    .filter_map(|image| {
                        let image = Fields(image.as_object()?);
                        Some(EmbedImage {
                            url: image.link("url")?,
                            width: image.optional_pixels("width").ok()?,
                            height: image.optional_pixels("height").ok()?,
                            alt: image.optional_text("alt").ok()?,
                        })
                    })
                    .take(4)
                    .collect();
                if items.is_empty() {
                    return None;
                }
                Self::Images {
                    items,
                    thumbnail: fields.0.get("thumbnail") == Some(&serde_json::Value::Bool(true)),
                }
            }
            "video" => Self::Video {
                url: fields.link("url")?,
                poster: fields.optional_link("poster").ok()?,
                width: fields.optional_pixels("width").ok()?,
                height: fields.optional_pixels("height").ok()?,
                duration_ms: fields
                    .optional_size("durationMs")
                    .ok()?
                    .map(|ms| ms.round() as u64),
                gif: fields.0.get("gif") == Some(&serde_json::Value::Bool(true)),
            },
            "player" => {
                let provider = fields.0.get("provider")?.as_str()?;
                if !matches!(provider, "youtube" | "vimeo" | "twitch") {
                    return None;
                }
                Self::Player {
                    provider: provider.to_owned(),
                    id: fields.text("id")?,
                    // Checked again (host and scheme) before anything loads it.
                    play: fields.optional_link("play").ok().flatten(),
                    poster: fields.optional_link("poster").ok()?,
                    width: fields.optional_pixels("width").ok()?,
                    height: fields.optional_pixels("height").ok()?,
                    start: fields
                        .optional_size("start")
                        .ok()?
                        .map(|seconds| seconds.floor() as u64),
                }
            }
            "footer" => {
                let text = fields.optional_text("text").ok()?;
                let timestamp = fields.optional_text("timestamp").ok()?;
                if text.as_deref().is_none_or(str::is_empty)
                    && timestamp.as_deref().is_none_or(str::is_empty)
                {
                    return None;
                }
                Self::Footer { text, timestamp }
            }
            _ => return None,
        })
    }
}

impl Embed {
    /// Web `embedOf`: a card with a bad version, link or site, or with no
    /// usable blocks left, is dropped.
    pub fn parse(value: &serde_json::Value) -> Option<Self> {
        let fields = Fields(value.as_object()?);
        if fields.0.get("version")?.as_f64()? != 1.0 {
            return None;
        }
        let url = fields.link("url")?;
        let site = Fields(fields.0.get("site")?.as_object()?);
        let site = EmbedSite {
            name: site.text("name")?,
            domain: site.text("domain")?,
        };
        let blocks: Vec<_> = fields
            .0
            .get("blocks")?
            .as_array()?
            .iter()
            .filter_map(EmbedBlock::parse)
            .collect();
        (!blocks.is_empty()).then_some(Self {
            version: 1,
            url,
            site,
            blocks,
        })
    }

    /// Every card in a list that parses; never fails.
    pub fn parse_list(value: &serde_json::Value) -> Vec<Self> {
        value
            .as_array()
            .map(|items| items.iter().filter_map(Self::parse).collect())
            .unwrap_or_default()
    }
}

fn tolerant_embeds<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Embed>, D::Error> {
    Ok(Embed::parse_list(&serde_json::Value::deserialize(
        deserializer,
    )?))
}

/// `message.embeds`: the cards for one revision of a message. Unsequenced and
/// sent once, so it is never a reason to resync; history, replays and pins
/// carry the stored copy for clients that missed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbedsUpdate {
    pub channel_id: String,
    pub message_id: String,
    pub revision: u64,
    pub embeds: Vec<Embed>,
}

impl EmbedsUpdate {
    /// Web `isChatEmbedsEvent`; malformed cards inside are skipped.
    pub fn parse(event: &serde_json::Value) -> Option<Self> {
        let text = |name: &str| {
            event[name]
                .as_str()
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        };
        if event["type"] != "message.embeds" || event["schemaVersion"] != 1 {
            return None;
        }
        // A JavaScript safe integer, at least 1.
        let revision = event["revision"]
            .as_u64()
            .filter(|revision| (1..=(1 << 53) - 1).contains(revision))?;
        Some(Self {
            channel_id: text("channelId")?,
            message_id: text("messageId")?,
            revision,
            embeds: event["embeds"]
                .is_array()
                .then(|| Embed::parse_list(&event["embeds"]))?,
        })
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Reaction {
    /// A Unicode emoji, or `custom:{id}` for a space's custom emoji.
    pub emoji: String,
    pub author_ids: Vec<String>,
    /// A custom emoji's name and picture (`crate::custom_emoji`). Old
    /// servers omit it, and a malformed one reads as absent.
    #[serde(
        default,
        deserialize_with = "crate::custom_emoji::lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub custom: Option<crate::custom_emoji::CustomEmoji>,
}

/// One person in a "who reacted" list. `id` is the public user ID used in
/// snapshot `authorIds`; either name may be missing.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Reactor {
    pub id: String,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub avatar_id: Option<i32>,
    /// A custom picture replacing the mascot: `avatarAsset` is its stable
    /// cache key and `avatarUrl` its signed URL. Old servers omit both.
    #[serde(default)]
    pub avatar_asset: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct ReactorGroup {
    pub emoji: String,
    /// In reaction order: the first person to react comes first.
    pub authors: Vec<Reactor>,
    /// A custom emoji with its current name.
    #[serde(default, deserialize_with = "crate::custom_emoji::lenient")]
    pub custom: Option<crate::custom_emoji::CustomEmoji>,
}

/// `GET /api/chat/channels/{channel}/messages/{message}/reactions`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Reactors {
    pub message_id: String,
    pub reaction_seq: String,
    pub reactions: Vec<ReactorGroup>,
}

/// A reactor's display name, else username, else "Someone" (web's `reactorName`).
pub fn reactor_name(author: &Reactor) -> String {
    let named = |value: &Option<String>| {
        value
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    named(&author.display_name)
        .or_else(|| named(&author.username))
        .unwrap_or_else(|| "Someone".into())
}

/// Known names projected onto a displayed reaction's IDs: the loaded group's
/// order first, then the rest in snapshot order. You need no name; anyone
/// else not yet loaded makes the list unknown (`None`).
pub fn reactor_list(
    groups: &[ReactorGroup],
    reaction: &Reaction,
    self_id: Option<&str>,
) -> Option<Vec<Reactor>> {
    let mut authors: Vec<_> = groups
        .iter()
        .find(|group| group.emoji == reaction.emoji)
        .into_iter()
        .flat_map(|group| &group.authors)
        .filter(|author| reaction.author_ids.contains(&author.id))
        .cloned()
        .collect();
    for id in &reaction.author_ids {
        if authors.iter().any(|author| author.id == *id) {
            continue;
        }
        if Some(id.as_str()) == self_id {
            authors.push(Reactor {
                id: id.clone(),
                username: None,
                display_name: None,
                avatar_id: None,
                avatar_asset: None,
                avatar_url: None,
            });
        } else {
            authors.push(
                groups
                    .iter()
                    .flat_map(|group| &group.authors)
                    .find(|author| author.id == *id)?
                    .clone(),
            );
        }
    }
    Some(authors)
}

/// Who reacted, worded identically on every Caper client: names in reaction
/// order with you first as "You", at most three names before "and N others".
pub fn reactor_summary(
    authors: &[Reactor],
    self_id: Option<&str>,
    emoji_name: Option<&str>,
    emoji: &str,
) -> String {
    let mut you = false;
    let mut names = Vec::new();
    for author in authors {
        if self_id == Some(author.id.as_str()) {
            you = true;
        } else {
            names.push(reactor_name(author));
        }
    }
    if you {
        names.insert(0, "You".into());
    }
    let people = match names.as_slice() {
        [] => "No one".to_owned(),
        [only] => only.clone(),
        [first, second] => format!("{first} and {second}"),
        [first, second, third] => format!("{first}, {second} and {third}"),
        [first, second, third, rest @ ..] => format!(
            "{first}, {second}, {third} and {} {}",
            rest.len(),
            if rest.len() == 1 { "other" } else { "others" }
        ),
    };
    format!("{people}{}", reacted_with(emoji_name, emoji))
}

/// The summary from the message snapshot alone, before names load or when
/// loading them fails.
pub fn reactor_fallback(
    author_ids: &[String],
    self_id: Option<&str>,
    emoji_name: Option<&str>,
    emoji: &str,
) -> String {
    let people = match author_ids {
        [only] if self_id == Some(only.as_str()) => "You".to_owned(),
        [_] => "1 person".to_owned(),
        _ => format!("{} people", author_ids.len()),
    };
    format!("{people}{}", reacted_with(emoji_name, emoji))
}

fn reacted_with(emoji_name: Option<&str>, emoji: &str) -> String {
    match emoji_name {
        Some(name) => format!(" reacted with :{name}:"),
        None => format!(" reacted with {emoji}"),
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReactionUpdate {
    #[serde(rename = "type")]
    pub kind: String,
    pub schema_version: u8,
    pub channel_id: String,
    pub seq: String,
    pub message_id: String,
    pub reactions: Vec<Reaction>,
}

/// `message.attachments`: the message's files after the media worker
/// produced a preview, finished or failed. Sequenced like reactions.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentUpdate {
    #[serde(rename = "type")]
    pub kind: String,
    pub schema_version: u8,
    pub channel_id: String,
    pub seq: String,
    pub message_id: String,
    #[serde(deserialize_with = "tolerant_attachments")]
    pub attachments: Vec<Attachment>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Pin {
    pub author: Author,
    pub created_at: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PinUpdate {
    #[serde(rename = "type")]
    pub kind: String,
    pub schema_version: u8,
    pub channel_id: String,
    pub seq: String,
    pub message: Message,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EditUpdate {
    #[serde(rename = "type")]
    pub kind: String,
    pub schema_version: u8,
    pub channel_id: String,
    pub seq: String,
    pub message: Message,
}

fn original_revision() -> u32 {
    1
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: String,
    pub channel_id: String,
    pub seq: String,
    pub created_at: String,
    pub client_message_id: String,
    pub author: Author,
    pub content: Content,
    #[serde(default)]
    pub reactions: Vec<Reaction>,
    #[serde(default)]
    pub reaction_seq: Option<String>,
    /// Sequence of the last `message.attachments` update folded into this
    /// payload, like `reaction_seq`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachments_seq: Option<String>,
    #[serde(default)]
    pub pin: Option<Pin>,
    #[serde(default)]
    pub pin_seq: Option<String>,
    #[serde(default)]
    pub thread_root_id: Option<String>,
    #[serde(default)]
    pub broadcast: bool,
    #[serde(default)]
    pub thread: Option<ThreadSummary>,
    #[serde(default)]
    pub forward: Option<Box<MessageForward>>,
    #[serde(default)]
    pub forward_seq: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<MessageReply>,
    #[serde(default = "original_revision")]
    pub revision: u32,
    #[serde(default)]
    pub edited_at: Option<String>,
    #[serde(default)]
    pub edit_seq: Option<String>,
    /// When the author deleted it: the message is then a tombstone with
    /// empty content, delivered as an edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<String>,
    /// A DM call's record (its author started the call): drawn as a system
    /// row, never edited or acted on. See [`crate::calls::call_line`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<CallRecord>,
}

/// `call` on a DM call's record message.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CallRecord {
    /// RFC 3339 once the room emptied; never goes back to `None`.
    #[serde(default)]
    pub ended_at: Option<String>,
    /// Someone other than the caller joined; final once ended.
    #[serde(default)]
    pub answered: bool,
}

/// `message.call`: a call record's final state when the call ended.
/// Sequenced like reactions.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CallUpdate {
    #[serde(rename = "type")]
    pub kind: String,
    pub schema_version: u8,
    pub channel_id: String,
    pub seq: String,
    pub message_id: String,
    pub call: CallRecord,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MessageReply {
    pub id: String,
    pub author: Author,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_text: Option<String>,
    pub has_attachments: bool,
    #[serde(
        default,
        deserialize_with = "tolerant_attachments",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub attachments: Vec<Attachment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_root_id: Option<String>,
    /// The quoted message was deleted; `text` is then empty.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    /// The quoted message's `content.mentions`, so the quote highlights the
    /// same tokens. Deleted quotes and older servers omit it.
    #[serde(
        default,
        deserialize_with = "mention_entries",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub mentions: Vec<Mention>,
    /// The quoted message's KLIPY GIF or sticker, projected at delivery.
    #[serde(
        default,
        deserialize_with = "crate::klipy::tolerant",
        skip_serializing_if = "Option::is_none"
    )]
    pub gif: Option<crate::klipy::Gif>,
    /// The quoted message's link preview cards, projected at delivery.
    #[serde(
        default,
        deserialize_with = "tolerant_embeds",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub embeds: Vec<Embed>,
    /// The quoted message's `content.event` (e.g. `"joined"`), projected at delivery.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
}

impl MessageReply {
    pub fn is_join(&self) -> bool {
        !self.deleted
            && (self.event.as_deref() == Some("joined") || self.text == "joined the space.")
    }

    pub fn from_message(message: &Message) -> Self {
        Self {
            id: message.id.clone(),
            author: message.author.clone(),
            text: if message.is_deleted() {
                String::new()
            } else if message.content.text.is_empty() && message.forward.is_some() {
                "Forwarded message".into()
            } else if let Some(gif) = message
                .content
                .gif
                .as_ref()
                .filter(|_| message.content.text.is_empty())
            {
                gif.label().into()
            } else {
                message.content.text.chars().take(200).collect()
            },
            full_text: (!message.is_deleted() && message.content.text.chars().count() > 200)
                .then(|| message.content.text.clone()),
            has_attachments: !message.is_deleted() && !message.content.attachments.is_empty(),
            attachments: if message.is_deleted() {
                Vec::new()
            } else {
                message.content.attachments.clone()
            },
            thread_root_id: message.thread_root_id.clone(),
            deleted: message.deleted_at.is_some(),
            mentions: if message.is_deleted() {
                Vec::new()
            } else {
                message.content.mentions.clone()
            },
            gif: if message.is_deleted() {
                None
            } else {
                message.content.gif.clone()
            },
            embeds: if message.is_deleted() || message.content.suppress_embeds {
                Vec::new()
            } else {
                message.content.embeds.clone()
            },
            event: if message.is_deleted() {
                None
            } else {
                message.content.event.clone()
            },
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct MessageForward {
    pub message: Option<Message>,
    pub seq: String,
    /// Where the original was posted; absent on an unavailable original.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<ForwardOrigin>,
}

/// Where a forwarded original was posted. Only a public channel is named:
/// everyone reading the forward sees this.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ForwardOrigin {
    Channel {
        name: String,
    },
    Private,
    Direct,
    /// A kind this build doesn't know yet.
    #[serde(other)]
    Other,
}

impl MessageForward {
    /// The forward card's label, such as `Forwarded from #general`.
    pub fn label(&self) -> String {
        match &self.origin {
            Some(ForwardOrigin::Channel { name }) => format!("Forwarded from #{name}"),
            Some(ForwardOrigin::Private) => "Forwarded from a private channel".into(),
            Some(ForwardOrigin::Direct) => "Forwarded from a direct message".into(),
            Some(ForwardOrigin::Other) | None => "Forwarded".into(),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForwardDestination {
    pub id: String,
    pub name: String,
    pub space_name: String,
    pub direct: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ForwardDestinations {
    pub destinations: Vec<ForwardDestination>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ForwardSource {
    pub space_id: Option<String>,
    pub message: Message,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForwardConversation {
    pub root: Option<Message>,
    pub messages: Vec<Message>,
    pub cursor: String,
    pub has_more: bool,
    pub source: Option<ForwardSource>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForwardUpdate {
    #[serde(rename = "type")]
    pub kind: String,
    pub schema_version: u8,
    pub channel_id: String,
    pub seq: String,
    pub message: Message,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ThreadSummary {
    pub reply_count: u64,
    pub participants: Vec<Author>,
    pub seq: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadHistory {
    pub root: Message,
    pub messages: Vec<Message>,
    pub cursor: String,
    pub has_more: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageContext {
    pub messages: Vec<Message>,
    pub root: Option<Message>,
    pub has_more: bool,
    pub has_newer: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageVersion {
    pub revision: u32,
    pub content: Content,
    pub created_at: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageVersions {
    pub message_id: String,
    pub versions: Vec<MessageVersion>,
    pub has_more: bool,
}

impl MessageVersions {
    pub fn valid(&self, message: &str, before: Option<u32>) -> bool {
        self.message_id == message
            && self.versions.len() <= 50
            && self.versions.iter().enumerate().all(|(index, version)| {
                version.revision > 0
                    && before.is_none_or(|before| version.revision < before)
                    && (index == 0 || version.revision < self.versions[index - 1].revision)
                    && version.content.version == 1
                    && version.content.kind == "text"
                    && crate::edits::valid_text(&version.content.text)
                    && chrono::DateTime::parse_from_rfc3339(&version.created_at).is_ok()
            })
    }
}

impl Message {
    /// The person's saved name and picture on every identity in the message:
    /// author, pinner, thread participants, reply reference and forwarded
    /// original. Text and sequence numbers never change.
    pub fn apply_person(&mut self, update: &PersonUpdate) {
        let author = |value: &mut Author| {
            value.apply_person(update);
        };
        author(&mut self.author);
        if let Some(pin) = &mut self.pin {
            author(&mut pin.author);
        }
        if let Some(thread) = &mut self.thread {
            thread.participants.iter_mut().for_each(author);
        }
        if let Some(reply) = &mut self.reply_to {
            author(&mut reply.author);
        }
        if let Some(original) = self
            .forward
            .as_mut()
            .and_then(|forward| forward.message.as_mut())
        {
            original.apply_person(update);
        }
    }

    pub fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    /// Take `embeds` when they belong to this revision (web `withEmbeds`):
    /// cards for another revision, or for a deleted message, are ignored.
    /// Returns whether anything changed.
    pub fn adopt_embeds(&mut self, revision: u64, embeds: &[Embed]) -> bool {
        if u64::from(self.revision) != revision
            || self.is_deleted()
            || self.content.embeds == embeds
        {
            return false;
        }
        self.content.embeds = embeds.to_vec();
        true
    }

    pub fn is_channel_message(&self) -> bool {
        self.thread_root_id.is_none() || self.broadcast
    }

    pub fn validate(&self) -> Result<(), String> {
        sequence(&self.seq)?;
        if let Some(reply) = &self.reply_to
            && (reply.id.is_empty()
                || reply.author.id.is_empty()
                || reply.text.chars().count() > 200
                || reply
                    .full_text
                    .as_ref()
                    .is_some_and(|text| text.chars().count() > 4000)
                || reply.thread_root_id.as_ref().is_some_and(String::is_empty))
        {
            return Err("invalid reply reference".into());
        }
        if let Some(forward) = &self.forward {
            sequence(&forward.seq)?;
            if let Some(original) = &forward.message {
                if original.forward.is_some() {
                    return Err("nested forward reference".into());
                }
                original.validate()?;
            }
        }
        if let Some(revision) = &self.forward_seq {
            sequence(revision)?;
        }
        if self.revision == 0 {
            return Err("invalid content revision".into());
        }
        if self.revision == 1 {
            if self.edited_at.is_some() || self.edit_seq.is_some() {
                return Err("unexpected edit metadata".into());
            }
        } else {
            let edited_at = self.edited_at.as_deref().ok_or("missing edit timestamp")?;
            chrono::DateTime::parse_from_rfc3339(edited_at)
                .map_err(|_| "invalid edit timestamp")?;
            let edit_seq = self.edit_seq.as_deref().ok_or("missing edit sequence")?;
            if sequence(edit_seq)? <= sequence(&self.seq)? {
                return Err("invalid edit sequence".into());
            }
        }
        if let Some(deleted_at) = &self.deleted_at {
            chrono::DateTime::parse_from_rfc3339(deleted_at)
                .map_err(|_| "invalid deletion timestamp")?;
        }
        if self.broadcast && self.thread_root_id.is_none() {
            return Err("invalid broadcast reply".into());
        }
        if let Some(summary) = &self.thread {
            sequence(&summary.seq)?;
            if summary.reply_count == 0
                || summary.participants.len() > 5
                || summary
                    .participants
                    .iter()
                    .map(|person| &person.id)
                    .collect::<BTreeSet<_>>()
                    .len()
                    != summary.participants.len()
            {
                return Err("invalid thread summary".into());
            }
        }
        if self.content.version != 1 || self.content.kind != "text" {
            return Err("unsupported message content".into());
        }
        for revision in [&self.reaction_seq, &self.attachments_seq]
            .into_iter()
            .flatten()
        {
            sequence(revision)?;
        }
        if let Some(revision) = &self.pin_seq {
            sequence(revision)?;
        }
        if !valid_reactions(&self.reactions) {
            return Err("invalid message reactions".into());
        }
        Ok(())
    }

    /// Take `attachments` when `seq` is newer than this message's
    /// `attachments_seq` (absent is "0").
    fn adopt_newer_attachments(&mut self, attachments: Vec<Attachment>, seq: Option<String>) {
        if revision(seq.as_deref()).unwrap_or(0)
            > revision(self.attachments_seq.as_deref()).unwrap_or(0)
        {
            self.content.attachments = attachments;
            self.attachments_seq = seq;
        }
    }

    fn merge_edit(&mut self, incoming: &Self) {
        if incoming.is_deleted()
            && let Some(reply) = &mut self.reply_to
            && reply.id == incoming.id
        {
            reply.deleted = true;
            reply.text.clear();
            reply.full_text = None;
            reply.has_attachments = false;
            reply.attachments.clear();
            reply.mentions.clear();
            reply.gif = None;
            reply.embeds.clear();
            reply.event = None;
        }
        if self.id == incoming.id
            && self.channel_id == incoming.channel_id
            && incoming.revision > self.revision
        {
            // Edits change text only; files follow `attachments_seq`, so an
            // older edit snapshot never turns ready files back into
            // processing ones.
            let attachments = std::mem::take(&mut self.content.attachments);
            let attachments_seq = self.attachments_seq.take();
            self.content.clone_from(&incoming.content);
            self.attachments_seq.clone_from(&incoming.attachments_seq);
            self.adopt_newer_attachments(attachments, attachments_seq);
            self.revision = incoming.revision;
            self.edited_at.clone_from(&incoming.edited_at);
            self.edit_seq.clone_from(&incoming.edit_seq);
            self.deleted_at.clone_from(&incoming.deleted_at);
            if incoming.deleted_at.is_some() {
                self.forward.clone_from(&incoming.forward);
                self.forward_seq.clone_from(&incoming.forward_seq);
            }
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct HistoryPlace {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    pub messages: Vec<Message>,
    #[serde(default)]
    pub pinned_messages: Vec<Message>,
    pub cursor: String,
    pub has_more: bool,
    /// A direct message has `space.id` `""` and `space.name` "Direct messages".
    pub space: HistoryPlace,
    pub channel: HistoryPlace,
    /// The viewer reads as the Caper team without being a member: a
    /// conversation where someone asked for feedback. Members never get it.
    #[serde(default)]
    pub visitor: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ChatSession {
    pub token: String,
    pub author: Author,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(from = "PresenceEntry")]
pub struct Presence {
    pub user_id: String,
    /// "online", "idle", "dnd" (connected with Do Not Disturb on, shown
    /// instead of online or idle) or "offline".
    pub status: String,
}

/// A presence snapshot's entry as the gateway sends it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PresenceEntry {
    user_id: String,
    status: String,
    #[serde(default)]
    do_not_disturb: bool,
}

impl From<PresenceEntry> for Presence {
    fn from(entry: PresenceEntry) -> Self {
        let status = if entry.do_not_disturb && entry.status != "offline" {
            "dnd".to_owned()
        } else {
            entry.status
        };
        Self {
            user_id: entry.user_id,
            status,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Members {
    pub members: Vec<Member>,
    #[serde(default)]
    pub invitations: Vec<Member>,
}

#[derive(Default)]
pub struct Timeline {
    cursor: u64,
    pin_snapshot_cursor: u64,
    messages: BTreeMap<u64, Message>,
    ids: BTreeMap<String, u64>,
    buffered: BTreeMap<u64, Message>,
    unseen_reactions: BTreeMap<String, ReactionUpdate>,
    unseen_attachments: BTreeMap<String, AttachmentUpdate>,
    unseen_pins: BTreeMap<String, Message>,
    /// Cards for messages not loaded yet, oldest first, taken when they load.
    unseen_embeds: std::collections::VecDeque<EmbedsUpdate>,
    forward_updates: BTreeMap<String, Message>,
    pinned: BTreeMap<u64, Message>,
    /// Secondary index (`message.id -> pin_seq`) so `merge()` avoids O(pins) scans.
    pinned_by_id: std::collections::HashMap<String, u64>,
    thread_summaries: BTreeMap<String, ThreadSummary>,
    /// Parents whose last reply was deleted, by that deletion's sequence, so
    /// an older copy of a reply cannot bring its summary back.
    emptied_threads: BTreeMap<String, u64>,
    edits: BTreeMap<String, Message>,
}

/// Presentation-only intents: snapshots and replay cursors remain authoritative.
#[derive(Default)]
pub struct MessageMutations {
    pub pins: BTreeMap<String, (Message, Option<Pin>)>,
    pub edits: BTreeMap<String, (String, u32)>,
}

impl MessageMutations {
    pub fn project<'a>(&self, message: &'a Message) -> std::borrow::Cow<'a, Message> {
        let pin = self.pins.get(&message.id);
        let edit = self
            .edits
            .get(&message.id)
            .filter(|(_, revision)| message.revision <= *revision);
        if pin.is_none() && edit.is_none() {
            return std::borrow::Cow::Borrowed(message);
        }
        let mut result = message.clone();
        if let Some((_, pin)) = pin {
            result.pin.clone_from(pin);
        }
        if let Some((text, _)) = edit {
            result.content.text.clone_from(text);
            result.content.mentions.clear();
        }
        std::borrow::Cow::Owned(result)
    }

    pub fn pinned(&self, timeline: &Timeline) -> Vec<Message> {
        let mut rows: BTreeMap<_, _> = timeline
            .pinned_messages()
            .map(|message| (message.id.clone(), message.clone()))
            .collect();
        for (id, (original, pin)) in &self.pins {
            if pin.is_none() {
                rows.remove(id);
            } else {
                let message = timeline
                    .get(id)
                    .or_else(|| rows.get(id))
                    .unwrap_or(original)
                    .clone();
                rows.insert(id.clone(), message);
            }
        }
        let mut rows: Vec<_> = rows
            .values()
            .map(|message| self.project(message).into_owned())
            .collect();
        rows.sort_by_key(|message| {
            std::cmp::Reverse(
                message
                    .pin_seq
                    .as_deref()
                    .and_then(|seq| seq.parse::<u64>().ok())
                    .unwrap_or(0),
            )
        });
        rows
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Apply {
    Applied,
    Duplicate,
    Buffered,
    Resync,
}

impl Timeline {
    /// [`Message::apply_person`] across retained history, buffered and
    /// pinned messages, pending updates and thread summaries; cursors stay.
    pub fn apply_person(&mut self, update: &PersonUpdate) {
        for message in self
            .messages
            .values_mut()
            .chain(self.buffered.values_mut())
            .chain(self.pinned.values_mut())
            .chain(self.unseen_pins.values_mut())
            .chain(self.forward_updates.values_mut())
            .chain(self.edits.values_mut())
        {
            message.apply_person(update);
        }
        for summary in self.thread_summaries.values_mut() {
            for author in &mut summary.participants {
                author.apply_person(update);
            }
        }
    }

    /// Validates an incoming history page without cloning its messages.
    pub fn validate_page(messages: &[Message], cursor: &str) -> Result<(), String> {
        let _ = sequence(cursor)?;
        for message in messages {
            message.validate()?;
        }
        Ok(())
    }

    pub fn reset(&mut self, messages: Vec<Message>, cursor: &str) -> Result<(), String> {
        self.cursor = sequence(cursor)?;
        self.pin_snapshot_cursor = 0;
        self.messages.clear();
        self.ids.clear();
        self.buffered.clear();
        self.unseen_reactions.clear();
        self.unseen_attachments.clear();
        self.unseen_pins.clear();
        self.unseen_embeds.clear();
        self.forward_updates.clear();
        self.pinned.clear();
        self.pinned_by_id.clear();
        self.thread_summaries.clear();
        self.emptied_threads.clear();
        self.edits.clear();
        for message in messages {
            self.merge(message)?;
        }
        Ok(())
    }

    pub fn apply(&mut self, message: Message) -> Result<Apply, String> {
        message.validate()?;
        let seq = sequence(&message.seq)?;
        if seq <= self.cursor {
            self.merge(message)?;
            return Ok(Apply::Duplicate);
        }
        if seq > self.cursor + 1 {
            if self.buffered.len() >= 256 {
                return Ok(Apply::Resync);
            }
            self.buffered.entry(seq).or_insert(message);
            return Ok(Apply::Buffered);
        }
        self.merge(message)?;
        self.cursor = seq;
        while let Some(next) = self.buffered.remove(&(self.cursor + 1)) {
            self.cursor += 1;
            self.merge(next)?;
        }
        Ok(Apply::Applied)
    }

    pub fn apply_sequence(&mut self, value: &str) -> Result<Apply, String> {
        let seq = sequence(value)?;
        if seq <= self.cursor {
            return Ok(Apply::Duplicate);
        }
        if seq != self.cursor + 1 {
            return Ok(Apply::Resync);
        }
        self.cursor = seq;
        while let Some(next) = self.buffered.remove(&(self.cursor + 1)) {
            self.cursor += 1;
            self.merge(next)?;
        }
        Ok(Apply::Applied)
    }

    pub fn apply_reactions(&mut self, update: ReactionUpdate) -> Result<Apply, String> {
        if !self.merge_reactions(&update)? {
            self.unseen_reactions.clear();
            return Ok(Apply::Resync);
        }
        let applied = self.apply_sequence(&update.seq)?;
        if applied == Apply::Resync {
            self.unseen_reactions.clear();
        }
        Ok(applied)
    }

    /// Same sequencing as [`Timeline::apply_reactions`].
    pub fn apply_attachments(&mut self, update: AttachmentUpdate) -> Result<Apply, String> {
        if !self.merge_attachments(&update)? {
            self.unseen_attachments.clear();
            return Ok(Apply::Resync);
        }
        let applied = self.apply_sequence(&update.seq)?;
        if applied == Apply::Resync {
            self.unseen_attachments.clear();
        }
        Ok(applied)
    }

    /// Updates ephemeral media-worker progress for a processing attachment.
    /// Returns the owning message ID when a loaded row changed so the host
    /// can redraw it.
    pub fn apply_attachment_progress(
        &mut self,
        attachment_id: &str,
        percent: u8,
    ) -> Option<String> {
        let clamped = percent.min(100);
        let mut changed_message = None;
        for message in self.messages.values_mut() {
            for attachment in &mut message.content.attachments {
                if attachment.id == attachment_id
                    && attachment.status == AttachmentStatus::Processing
                    && attachment.progress != Some(clamped)
                {
                    attachment.progress = Some(clamped);
                    changed_message = Some(message.id.clone());
                }
            }
        }
        for pinned in self
            .pinned
            .values_mut()
            .chain(self.unseen_pins.values_mut())
        {
            for attachment in &mut pinned.content.attachments {
                if attachment.id == attachment_id
                    && attachment.status == AttachmentStatus::Processing
                {
                    attachment.progress = Some(clamped);
                }
            }
        }
        changed_message
    }

    /// A call record's final state, on the loaded message only (a page
    /// carries it for one not loaded yet); sequenced like reactions.
    pub fn apply_call(&mut self, update: CallUpdate) -> Result<Apply, String> {
        sequence(&update.seq)?;
        if update.kind != "message.call"
            || update.schema_version != 1
            || update.channel_id.is_empty()
            || update.message_id.is_empty()
        {
            return Err("invalid call update".into());
        }
        if let Some(message) = self
            .ids
            .get(&update.message_id)
            .and_then(|seq| self.messages.get_mut(seq))
        {
            if message.channel_id != update.channel_id {
                return Err("call update is for another channel".into());
            }
            message.call = Some(update.call);
        }
        self.apply_sequence(&update.seq)
    }

    /// Replace a message's files when the update is newer than its
    /// `attachments_seq`; updates for unloaded messages wait for them.
    fn merge_attachments(&mut self, update: &AttachmentUpdate) -> Result<bool, String> {
        let seq = sequence(&update.seq)?;
        if update.kind != "message.attachments" || update.schema_version != 1 {
            return Err("unsupported attachment update".into());
        }
        if update.channel_id.is_empty() || update.message_id.is_empty() {
            return Err("invalid attachment update".into());
        }
        if let Some(message) = self
            .ids
            .get(&update.message_id)
            .and_then(|seq| self.messages.get_mut(seq))
        {
            if message.channel_id != update.channel_id {
                return Err("attachment update is for another channel".into());
            }
            if seq > revision(message.attachments_seq.as_deref())? {
                message.content.attachments.clone_from(&update.attachments);
                message.attachments_seq = Some(update.seq.clone());
            }
            self.merge_pinned_attachments(update);
            return Ok(true);
        }
        if self
            .messages
            .values()
            .next()
            .is_some_and(|message| message.channel_id != update.channel_id)
        {
            return Err("attachment update is for another channel".into());
        }
        self.merge_pinned_attachments(update);
        match self.unseen_attachments.get(&update.message_id) {
            Some(current) if seq <= sequence(&current.seq)? => {}
            None if self.unseen_attachments.len() >= 256 => return Ok(false),
            _ => {
                self.unseen_attachments
                    .insert(update.message_id.clone(), update.clone());
            }
        }
        Ok(true)
    }

    /// Pinned copies (including pins of unloaded messages) show the same
    /// files as the timeline.
    fn merge_pinned_attachments(&mut self, update: &AttachmentUpdate) {
        if let Some(pin_seq) = self.pinned_by_id.get(&update.message_id).copied()
            && let Some(pinned) = self.pinned.get_mut(&pin_seq)
        {
            pinned.adopt_newer_attachments(update.attachments.clone(), Some(update.seq.clone()));
        }
        if let Some(pinned) = self.unseen_pins.get_mut(&update.message_id) {
            pinned.adopt_newer_attachments(update.attachments.clone(), Some(update.seq.clone()));
        }
    }

    /// Link previews for one revision of a message, on its timeline row,
    /// pinned copies and remembered edit; any other revision ignores them. A
    /// message not loaded yet takes them when it arrives (at most
    /// [`MAX_UNSEEN_EMBEDS`] wait, the oldest giving way). Returns whether a
    /// loaded or pinned row changed.
    pub fn apply_embeds(&mut self, update: EmbedsUpdate) -> bool {
        let mut changed = false;
        let row = self
            .ids
            .get(&update.message_id)
            .and_then(|seq| self.messages.get_mut(seq));
        let loaded = row
            .as_ref()
            .is_some_and(|message| message.channel_id == update.channel_id);
        let pinned_row = self
            .pinned_by_id
            .get(&update.message_id)
            .copied()
            .and_then(|pin_seq| self.pinned.get_mut(&pin_seq));
        let unseen_pin_row = self.unseen_pins.get_mut(&update.message_id);
        let edit_row = self.edits.get_mut(&update.message_id);
        for message in row
            .into_iter()
            .chain(pinned_row)
            .chain(unseen_pin_row)
            .chain(edit_row)
            .filter(|message| message.channel_id == update.channel_id)
        {
            changed |= message.adopt_embeds(update.revision, &update.embeds);
        }
        if !loaded {
            self.unseen_embeds
                .retain(|unseen| unseen.message_id != update.message_id);
            if self.unseen_embeds.len() >= MAX_UNSEEN_EMBEDS {
                self.unseen_embeds.pop_front();
            }
            self.unseen_embeds.push_back(update);
        }
        changed
    }

    /// Merge an HTTP acknowledgement without moving the gateway replay cursor.
    pub fn merge_reaction_ack(&mut self, update: ReactionUpdate) -> Result<(), String> {
        if self.merge_reactions(&update)? {
            Ok(())
        } else {
            self.unseen_reactions.clear();
            Err("too many reactions for unloaded messages".into())
        }
    }

    pub fn reset_pins(&mut self, messages: Vec<Message>) -> Result<(), String> {
        self.pin_snapshot_cursor = self.cursor;
        self.pinned.clear();
        self.pinned_by_id.clear();
        for message in messages {
            self.merge_pin_message(message)?;
        }
        // HTTP confirmations newer than the captured history survive refresh.
        let newer: Vec<Message> = self
            .messages
            .values()
            .filter_map(
                |message| match message.pin_seq.as_deref().map(sequence).transpose() {
                    Ok(Some(seq)) if seq > self.pin_snapshot_cursor => Some(Ok(message.clone())),
                    Ok(_) => None,
                    Err(err) => Some(Err(err)),
                },
            )
            .collect::<Result<_, _>>()?;
        for message in newer {
            self.merge_pin_message(message)?;
        }
        let pin_snapshot_cursor = self.pin_snapshot_cursor;
        let pin_snapshot_str = (pin_snapshot_cursor > 0).then(|| pin_snapshot_cursor.to_string());
        let pinned_keys: std::collections::HashMap<String, u64> = self
            .pinned
            .iter()
            .map(|(&key, pin)| (pin.id.clone(), key))
            .collect();
        for message in self.messages.values_mut() {
            if let Some(pin_key) = pinned_keys.get(&message.id)
                && let Some(pinned) = self.pinned.get(pin_key)
            {
                overlay_reactions(message, pinned);
            }
            if pin_snapshot_cursor > 0
                && message
                    .pin_seq
                    .as_deref()
                    .map(sequence)
                    .transpose()?
                    .unwrap_or(0)
                    <= pin_snapshot_cursor
            {
                if let Some(pin_key) = pinned_keys.get(&message.id)
                    && let Some(snapshot) = self.pinned.get(pin_key)
                {
                    message.pin.clone_from(&snapshot.pin);
                    message.pin_seq.clone_from(&snapshot.pin_seq);
                } else {
                    message.pin = None;
                    message.pin_seq.clone_from(&pin_snapshot_str);
                }
            }
            if let Some(update) = self.unseen_pins.remove(&message.id) {
                let incoming = update
                    .pin_seq
                    .as_deref()
                    .map(sequence)
                    .transpose()?
                    .unwrap_or(0);
                let current = message
                    .pin_seq
                    .as_deref()
                    .map(sequence)
                    .transpose()?
                    .unwrap_or(0);
                if incoming > current {
                    message.pin = update.pin;
                    message.pin_seq = update.pin_seq;
                }
            }
            if let Some(pin_key) = pinned_keys.get(&message.id)
                && let Some(pinned) = self.pinned.get_mut(pin_key)
            {
                overlay_reactions(pinned, message);
            }
            if let Some(unseen) = self.unseen_pins.get_mut(&message.id) {
                overlay_reactions(unseen, message);
            }
        }
        Ok(())
    }

    pub fn apply_edit(&mut self, update: EditUpdate) -> Result<Apply, String> {
        if update.kind != "message.edited"
            || update.schema_version != 1
            || update.channel_id != update.message.channel_id
            || update.message.edit_seq.as_deref() != Some(update.seq.as_str())
            || update.message.revision <= 1
        {
            return Err("invalid edit update".into());
        }
        if !self.merge_edit_snapshot(update.message)? {
            return Ok(Apply::Resync);
        }
        self.apply_sequence(&update.seq)
    }

    /// HTTP confirmations merge content only, never gateway/read position or unloaded rows.
    pub fn merge_edit_ack(&mut self, message: Message) -> Result<(), String> {
        if self.merge_edit_snapshot(message)? {
            Ok(())
        } else {
            Err("too many edits for unloaded messages".into())
        }
    }

    fn merge_edit_snapshot(&mut self, message: Message) -> Result<bool, String> {
        message.validate()?;
        if !self.ids.contains_key(&message.id)
            && !self.edits.contains_key(&message.id)
            && self
                .edits
                .keys()
                .filter(|id| !self.ids.contains_key(*id))
                .count()
                >= 256
        {
            return Ok(false);
        }
        self.merge_deleted_reply(&message)?;
        let message = self.remember_edit(message);
        if let Some(snapshot) = self.forward_updates.get_mut(&message.id) {
            snapshot.merge_edit(&message);
        }
        if message.is_deleted() {
            // A deletion also updates `reply_to` snippets across other messages.
            for loaded in self
                .messages
                .values_mut()
                .chain(self.pinned.values_mut())
                .chain(self.unseen_pins.values_mut())
            {
                loaded.merge_edit(&message);
            }
        } else {
            if let Some(&seq) = self.ids.get(&message.id)
                && let Some(loaded) = self.messages.get_mut(&seq)
            {
                loaded.merge_edit(&message);
            }
            if let Some(&pin_seq) = self.pinned_by_id.get(&message.id)
                && let Some(pinned) = self.pinned.get_mut(&pin_seq)
            {
                pinned.merge_edit(&message);
            }
            if let Some(pinned) = self.unseen_pins.get_mut(&message.id) {
                pinned.merge_edit(&message);
            }
        }
        Ok(true)
    }

    /// Adopts `summary` for the thread under `root` unless a newer one, or the
    /// deletion that emptied the thread, is already known.
    fn merge_thread_summary(&mut self, root: &str, summary: &ThreadSummary) -> Result<(), String> {
        let seq = sequence(&summary.seq)?;
        if seq <= self.thread_sequence(root)? {
            return Ok(());
        }
        self.thread_summaries
            .insert(root.to_owned(), summary.clone());
        if let Some(loaded) = self
            .ids
            .get(root)
            .and_then(|seq| self.messages.get_mut(seq))
        {
            loaded.thread = Some(summary.clone());
        }
        Ok(())
    }

    /// A deleted reply carries its thread's summary without it. The last one
    /// carries none, and takes the summary off the parent.
    fn merge_deleted_reply(&mut self, reply: &Message) -> Result<(), String> {
        let Some(root) = reply
            .thread_root_id
            .as_deref()
            .filter(|_| reply.is_deleted())
        else {
            return Ok(());
        };
        if let Some(summary) = &reply.thread {
            return self.merge_thread_summary(root, summary);
        }
        let seq = reply
            .edit_seq
            .as_deref()
            .map(sequence)
            .transpose()?
            .unwrap_or(0);
        if seq <= self.thread_sequence(root)? {
            return Ok(());
        }
        self.emptied_threads.insert(root.to_owned(), seq);
        self.thread_summaries.remove(root);
        if let Some(loaded) = self
            .ids
            .get(root)
            .and_then(|seq| self.messages.get_mut(seq))
        {
            loaded.thread = None;
        }
        Ok(())
    }

    /// The sequence of the newest thing known about the thread under `root`:
    /// its summary, or the deletion that emptied it.
    fn thread_sequence(&self, root: &str) -> Result<u64, String> {
        let summary = self
            .thread_summaries
            .get(root)
            .map(|summary| sequence(&summary.seq))
            .transpose()?
            .unwrap_or(0);
        Ok(summary.max(self.emptied_threads.get(root).copied().unwrap_or(0)))
    }

    fn remember_edit(&mut self, mut message: Message) -> Message {
        if let Some(snapshot) = self.edits.get(&message.id) {
            message.merge_edit(snapshot);
        }
        if message.revision > 1 {
            self.edits.insert(message.id.clone(), message.clone());
        }
        message
    }

    pub fn apply_pin(&mut self, update: PinUpdate) -> Result<Apply, String> {
        self.merge_pin_update(update.clone())?;
        self.apply_sequence(&update.seq)
    }

    /// Merge an HTTP acknowledgement without moving the gateway replay cursor.
    pub fn merge_pin_ack(&mut self, update: PinUpdate) -> Result<(), String> {
        self.merge_pin_update(update)
    }

    fn merge_pin_update(&mut self, update: PinUpdate) -> Result<(), String> {
        if update.kind != "message.pin"
            || update.schema_version != 1
            || update.channel_id != update.message.channel_id
            || update.message.pin_seq.as_deref() != Some(update.seq.as_str())
        {
            return Err("invalid pin update".into());
        }
        update.message.validate()?;
        if let Some(seq) = &update.message.reaction_seq {
            self.merge_reaction_ack(ReactionUpdate {
                kind: "message.reactions".into(),
                schema_version: 1,
                channel_id: update.channel_id.clone(),
                message_id: update.message.id.clone(),
                seq: seq.clone(),
                reactions: update.message.reactions.clone(),
            })?;
        }
        let revision = sequence(&update.seq)?;
        if revision <= self.pin_snapshot_cursor {
            return Ok(());
        }
        let mut accepted = false;
        if let Some(existing) = self
            .ids
            .get(&update.message.id)
            .and_then(|seq| self.messages.get_mut(seq))
        {
            let current = existing
                .pin_seq
                .as_deref()
                .map(sequence)
                .transpose()?
                .unwrap_or(0);
            if revision > current {
                existing.pin.clone_from(&update.message.pin);
                existing.pin_seq.clone_from(&update.message.pin_seq);
                accepted = true;
            }
        } else {
            let replace = self
                .unseen_pins
                .get(&update.message.id)
                .and_then(|message| message.pin_seq.as_deref())
                .map(sequence)
                .transpose()?
                .is_none_or(|current| revision > current);
            if replace {
                self.unseen_pins
                    .insert(update.message.id.clone(), update.message.clone());
                accepted = true;
            }
        }
        if accepted {
            self.merge_pin_message(update.message)?;
        }
        Ok(())
    }

    fn merge_pin_message(&mut self, message: Message) -> Result<(), String> {
        message.validate()?;
        let mut message = self.remember_edit(message);
        if let Some(loaded) = self.get(&message.id) {
            message.adopt_newer_attachments(
                loaded.content.attachments.clone(),
                loaded.attachments_seq.clone(),
            );
        }
        for snapshot in self
            .messages
            .get(&sequence(&message.seq)?)
            .into_iter()
            .chain(self.pinned.values())
        {
            overlay_reactions(&mut message, snapshot);
        }
        if let Some(update) = self.unseen_reactions.get(&message.id)
            && sequence(&update.seq)? > sequence(message.reaction_seq.as_deref().unwrap_or("0"))?
        {
            message.reactions.clone_from(&update.reactions);
            message.reaction_seq = Some(update.seq.clone());
        }
        if let Some(loaded) = self.messages.get_mut(&sequence(&message.seq)?) {
            overlay_reactions(loaded, &message);
        }
        if let Some(old_rev) = self.pinned_by_id.remove(&message.id) {
            self.pinned.remove(&old_rev);
        }
        if message.pin.is_some() {
            let revision = message
                .pin_seq
                .as_deref()
                .map(sequence)
                .transpose()?
                .unwrap_or(0);
            if let Some(prev) = self.pinned.insert(revision, message)
                && self.pinned_by_id.get(&prev.id) == Some(&revision)
            {
                self.pinned_by_id.remove(&prev.id);
            }
            if let Some(inserted) = self.pinned.get(&revision) {
                self.pinned_by_id.insert(inserted.id.clone(), revision);
            }
        }
        Ok(())
    }

    fn merge_reactions(&mut self, update: &ReactionUpdate) -> Result<bool, String> {
        let seq = sequence(&update.seq)?;
        if update.kind != "message.reactions" || update.schema_version != 1 {
            return Err("unsupported reaction update".into());
        }
        if update.channel_id.is_empty()
            || update.message_id.is_empty()
            || !valid_reactions(&update.reactions)
        {
            return Err("invalid reaction update".into());
        }
        let loaded = self
            .ids
            .get(&update.message_id)
            .and_then(|seq| self.messages.get_mut(seq));
        let pinned_row = self
            .pinned_by_id
            .get(&update.message_id)
            .copied()
            .and_then(|pin_seq| self.pinned.get_mut(&pin_seq));
        for message in loaded
            .into_iter()
            .chain(pinned_row)
            .chain(self.unseen_pins.get_mut(&update.message_id))
        {
            if message.channel_id != update.channel_id {
                return Err("reaction update is for another channel".into());
            }
            let current = message
                .reaction_seq
                .as_deref()
                .map(sequence)
                .transpose()?
                .unwrap_or(0);
            if seq > current {
                message.reactions.clone_from(&update.reactions);
                message.reaction_seq = Some(update.seq.clone());
            }
        }
        if !self.ids.contains_key(&update.message_id) {
            if self
                .messages
                .values()
                .next()
                .is_some_and(|message| message.channel_id != update.channel_id)
            {
                return Err("reaction update is for another channel".into());
            }
            if let Some(current) = self.unseen_reactions.get(&update.message_id) {
                if seq > sequence(&current.seq)? {
                    self.unseen_reactions
                        .insert(update.message_id.clone(), update.clone());
                }
            } else {
                if self.unseen_reactions.len() >= 256 {
                    return Ok(false);
                }
                self.unseen_reactions
                    .insert(update.message_id.clone(), update.clone());
            }
        }
        Ok(true)
    }

    pub fn merge_sent(&mut self, message: Message) -> Result<(), String> {
        self.merge(message)
    }

    pub fn apply_forward(&mut self, update: ForwardUpdate) -> Result<Apply, String> {
        update.message.validate()?;
        if update.kind != "message.forward"
            || update.schema_version != 1
            || update.message.channel_id != update.channel_id
            || update.message.forward.is_none()
            || update.message.forward_seq.as_deref() != Some(&update.seq)
        {
            return Err("invalid forward event".into());
        }
        self.merge_forward(&update.message);
        self.apply_sequence(&update.seq)
    }

    fn merge_forward(&mut self, message: &Message) {
        if message.forward.is_none() {
            return;
        }
        let mut snapshot = message.clone();
        if let Some(previous) = self.forward_updates.get(&message.id) {
            overlay_forward(&mut snapshot, previous);
        }
        if self.forward_updates.len() >= 256 && !self.forward_updates.contains_key(&message.id) {
            self.forward_updates.pop_first();
        }
        self.forward_updates
            .insert(message.id.clone(), snapshot.clone());
        let loaded = self.ids.get(&message.id).copied();
        let pinned_row = self
            .pinned_by_id
            .get(&message.id)
            .copied()
            .and_then(|pin_seq| self.pinned.get_mut(&pin_seq));
        for visible in loaded
            .and_then(|seq| self.messages.get_mut(&seq))
            .into_iter()
            .chain(pinned_row)
        {
            overlay_forward(visible, &snapshot);
        }
    }

    pub fn prepend(&mut self, messages: Vec<Message>) -> Result<(), String> {
        for message in messages {
            self.merge(message)?;
        }
        Ok(())
    }

    pub fn cursor(&self) -> String {
        self.cursor.to_string()
    }

    pub fn messages(&self) -> impl Iterator<Item = &Message> {
        self.messages.values()
    }

    /// Loaded messages strictly after `seq`, in timeline order, in O(log N + K).
    pub fn messages_after(&self, seq: u64) -> impl Iterator<Item = &Message> {
        self.messages
            .range((std::ops::Bound::Excluded(seq), std::ops::Bound::Unbounded))
            .map(|(_, message)| message)
    }

    /// The loaded message with this ID, without scanning the timeline.
    pub fn get(&self, id: &str) -> Option<&Message> {
        self.ids.get(id).and_then(|seq| self.messages.get(seq))
    }

    pub fn pinned_messages(&self) -> impl DoubleEndedIterator<Item = &Message> {
        self.pinned.values().rev()
    }

    fn merge(&mut self, mut message: Message) -> Result<(), String> {
        message.validate()?;
        if let Some(update) = self.unseen_attachments.remove(&message.id) {
            if update.channel_id != message.channel_id {
                return Err("attachment update is for another channel".into());
            }
            if sequence(&update.seq)? > revision(message.attachments_seq.as_deref())? {
                message.content.attachments = update.attachments;
                message.attachments_seq = Some(update.seq);
            }
        }
        if let Some(pinned) = self
            .pinned_by_id
            .get(&message.id)
            .and_then(|key| self.pinned.get(key))
        {
            overlay_reactions(&mut message, pinned);
        }
        self.merge_forward(&message);
        if let Some(snapshot) = self.forward_updates.get(&message.id) {
            overlay_forward(&mut message, snapshot);
        }
        self.merge_deleted_reply(&message)?;
        message = self.remember_edit(message);
        if let Some(index) = self
            .unseen_embeds
            .iter()
            .position(|unseen| unseen.message_id == message.id)
            && let Some(update) = self.unseen_embeds.remove(index)
            && update.channel_id == message.channel_id
        {
            message.adopt_embeds(update.revision, &update.embeds);
        }
        if self.pin_snapshot_cursor > 0
            && message
                .pin_seq
                .as_deref()
                .map(sequence)
                .transpose()?
                .unwrap_or(0)
                <= self.pin_snapshot_cursor
        {
            if let Some(snapshot) = self
                .pinned_by_id
                .get(&message.id)
                .and_then(|key| self.pinned.get(key))
            {
                message.pin.clone_from(&snapshot.pin);
                message.pin_seq.clone_from(&snapshot.pin_seq);
            } else {
                message.pin = None;
                message.pin_seq = Some(self.pin_snapshot_cursor.to_string());
            }
        }
        if let Some(update) = self.unseen_pins.remove(&message.id) {
            let incoming = update
                .pin_seq
                .as_deref()
                .map(sequence)
                .transpose()?
                .unwrap_or(0);
            let current = message
                .pin_seq
                .as_deref()
                .map(sequence)
                .transpose()?
                .unwrap_or(0);
            if incoming > current {
                message.pin = update.pin;
                message.pin_seq = update.pin_seq;
            }
        }
        let root = message
            .thread_root_id
            .as_ref()
            .unwrap_or(&message.id)
            .clone();
        if let Some(summary) = &message.thread {
            self.merge_thread_summary(&root, summary)?;
        }
        // Without a known summary, the row's own is older than the deletion
        // that emptied its thread.
        message.thread = self.thread_summaries.get(&root).cloned();
        if let Some(update) = self.unseen_reactions.remove(&message.id) {
            if update.channel_id != message.channel_id {
                return Err("reaction update is for another channel".into());
            }
            let update_revision = sequence(&update.seq)?;
            let message_revision = message
                .reaction_seq
                .as_deref()
                .map(sequence)
                .transpose()?
                .unwrap_or(0);
            if update_revision > message_revision {
                message.reactions = update.reactions;
                message.reaction_seq = Some(update.seq);
            }
        }
        let seq = sequence(&message.seq)?;
        if let Some(existing) = self
            .messages
            .get_mut(&seq)
            .filter(|item| item.id == message.id)
        {
            let old_revision = existing
                .reaction_seq
                .as_deref()
                .map(sequence)
                .transpose()?
                .unwrap_or(0);
            let new_revision = message
                .reaction_seq
                .as_deref()
                .map(sequence)
                .transpose()?
                .unwrap_or(0);
            if old_revision > new_revision {
                message.reactions = std::mem::take(&mut existing.reactions);
                message.reaction_seq = existing.reaction_seq.take();
            }
            // A stale page or replay never turns ready files back into
            // processing ones.
            if revision(existing.attachments_seq.as_deref())?
                > revision(message.attachments_seq.as_deref())?
            {
                message.content.attachments = std::mem::take(&mut existing.content.attachments);
                message.attachments_seq = existing.attachments_seq.take();
            }
            let old_pin = existing
                .pin_seq
                .as_deref()
                .map(sequence)
                .transpose()?
                .unwrap_or(0);
            let new_pin = message
                .pin_seq
                .as_deref()
                .map(sequence)
                .transpose()?
                .unwrap_or(0);
            if old_pin > new_pin {
                message.pin = existing.pin.take();
                message.pin_seq = existing.pin_seq.take();
            }
            overlay_forward(&mut message, existing);
            // An ended call never reopens from an older copy.
            if existing
                .call
                .as_ref()
                .is_some_and(|call| call.ended_at.is_some())
                && message
                    .call
                    .as_ref()
                    .is_none_or(|call| call.ended_at.is_none())
            {
                message.call = existing.call.take();
            }
            // A page or replay read before the cards were stored keeps the
            // ones this revision already has; one that carries them fills
            // them in.
            if message.content.embeds.is_empty()
                && message.revision == existing.revision
                && !message.is_deleted()
            {
                message.content.embeds = std::mem::take(&mut existing.content.embeds);
            }
            *existing = message;
        } else if !self.messages.contains_key(&seq) && !self.ids.contains_key(&message.id) {
            self.ids.insert(message.id.clone(), seq);
            self.messages.insert(seq, message);
        }
        if let Some(message) = self.messages.get(&seq) {
            if let Some(&pin_seq) = self.pinned_by_id.get(&message.id)
                && let Some(pinned) = self.pinned.get_mut(&pin_seq)
            {
                overlay_reactions(pinned, message);
            }
            if let Some(pinned) = self.unseen_pins.get_mut(&message.id) {
                overlay_reactions(pinned, message);
            }
        }
        Ok(())
    }
}

/// Cards waiting for messages that are not loaded, like web's pending events.
const MAX_UNSEEN_EMBEDS: usize = 256;

/// An optional revision; absent is "0".
fn revision(value: Option<&str>) -> Result<u64, String> {
    value
        .map(sequence)
        .transpose()
        .map(Option::unwrap_or_default)
}

fn overlay_reactions(current: &mut Message, incoming: &Message) {
    if current.id == incoming.id
        && current.channel_id == incoming.channel_id
        && sequence(incoming.reaction_seq.as_deref().unwrap_or("0")).unwrap_or(0)
            > sequence(current.reaction_seq.as_deref().unwrap_or("0")).unwrap_or(0)
    {
        current.reactions.clone_from(&incoming.reactions);
        current.reaction_seq.clone_from(&incoming.reaction_seq);
    }
}

fn overlay_forward(current: &mut Message, incoming: &Message) {
    if current.deleted_at.is_some() {
        return;
    }
    let Some(next) = &incoming.forward else {
        return;
    };
    if current.forward.as_ref().is_none_or(|old| {
        next.message.is_none()
            || (old.message.is_some()
                && sequence(&next.seq).unwrap_or(0) >= sequence(&old.seq).unwrap_or(0))
    }) {
        current.forward.clone_from(&incoming.forward);
    }
    if sequence(incoming.forward_seq.as_deref().unwrap_or("0")).unwrap_or(0)
        > sequence(current.forward_seq.as_deref().unwrap_or("0")).unwrap_or(0)
    {
        current.forward_seq.clone_from(&incoming.forward_seq);
    }
}

fn valid_reactions(reactions: &[Reaction]) -> bool {
    let mut emojis = BTreeSet::new();
    reactions.iter().all(|reaction| {
        !reaction.emoji.is_empty()
            && !reaction.author_ids.is_empty()
            && emojis.insert(reaction.emoji.as_str())
            && reaction.author_ids.iter().all(|author| !author.is_empty())
            && reaction.author_ids.iter().collect::<BTreeSet<_>>().len()
                == reaction.author_ids.len()
    })
}

pub fn sequence(value: &str) -> Result<u64, String> {
    if value.is_empty()
        || !value.bytes().all(|byte| byte.is_ascii_digit())
        || (value.len() > 1 && value.starts_with('0'))
    {
        return Err("invalid message sequence".into());
    }
    value
        .parse::<i64>()
        .map(|number| number as u64)
        .map_err(|_| "invalid message sequence".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn do_not_disturb_replaces_a_connected_status_only() {
        let members: Vec<Presence> = serde_json::from_value(serde_json::json!([
            {"userId": "a", "status": "idle", "doNotDisturb": true},
            {"userId": "b", "status": "offline", "doNotDisturb": true},
            {"userId": "c", "status": "online"},
        ]))
        .unwrap();
        let statuses: Vec<&str> = members.iter().map(|m| m.status.as_str()).collect();
        assert_eq!(statuses, ["dnd", "offline", "online"]);
    }

    #[test]
    fn direct_rows_read_unread_and_suffix_like_web() {
        let mut direct: DirectConversation = serde_json::from_value(serde_json::json!({
            "id": "dm1",
            "peer": {"id": "p", "username": "maya", "displayName": "Maya"},
            "lastSeq": "12",
            "readSeq": "9",
            "status": "outgoing"
        }))
        .unwrap();
        // Old servers omit the count: the cursors decide.
        assert!(direct.has_unread());
        // A known zero wins over cursor activity (an edit or reaction).
        direct.unread_count = Some(0);
        assert!(!direct.has_unread());
        direct.unread_count = Some(2);
        direct.read_seq = "12".into();
        assert!(!direct.has_unread());
        assert_eq!(direct.row_suffix(false), Some("Request sent"));
        // A block (theirs listed, or one made here) outranks the request.
        assert_eq!(direct.row_suffix(true), Some("Blocked"));
        direct.status = DirectStatus::Accepted;
        assert_eq!(direct.row_suffix(false), None);
        assert_eq!(
            direct.empty_note(),
            "Only you and Maya can read this conversation."
        );
        direct.peer.as_mut().unwrap().team = true;
        assert_eq!(direct.empty_note(), TEAM_DM_NOTE);
    }

    #[test]
    fn group_rows_decode_without_a_peer_and_match_their_members() {
        let parsed: DirectConversations = serde_json::from_value(serde_json::json!({
            "conversations": [
                {"id": "grp1", "lastSeq": "4", "readSeq": "2", "unreadCount": 2,
                 "status": "accepted", "blocked": false,
                 "group": {"name": null, "title": "Maya, Alex", "ownerId": "me",
                    "members": [
                        {"id": "me", "username": "you", "displayName": "You", "avatarId": 1, "admin": false},
                        {"id": "maya", "username": "maya", "displayName": "Maya", "avatarId": 2,
                         "avatarAsset": "pic", "avatarUrl": "https://cdn.caper.chat/assets/pic", "admin": false},
                        {"id": "alex", "username": "alex", "displayName": "Alex", "avatarId": null, "admin": true}
                    ]}},
                {"id": "dm1", "lastSeq": "0", "readSeq": "0",
                 "peer": {"id": "maya", "username": "maya", "displayName": "Maya"}},
                {"id": "broken", "lastSeq": "0", "readSeq": "0"}
            ]
        }))
        .unwrap();
        assert_eq!(parsed.conversations.len(), 2, "a row naming no one drops");
        let group = &parsed.conversations[0];
        assert!(group.is_group() && group.peer.is_none());
        assert_eq!(group.title(), "Maya, Alex");
        assert!(group.has_unread());
        assert_eq!(group.empty_note(), GROUP_EMPTY_NOTE);
        assert!(!group.is_with("maya"), "a group is no DM with one person");
        assert!(parsed.conversations[1].is_with("maya"));
        let details = group.group.as_ref().unwrap();
        let faces: Vec<_> = details
            .faces(Some("me"))
            .iter()
            .map(|p| p.id.as_str())
            .collect();
        assert_eq!(faces, ["maya", "alex"]);
        assert!(details.faces(Some("me"))[0].picture().is_some());
        assert_eq!(
            details.member_detail(&details.members[0], Some("me")),
            "@you · Owner · You"
        );
        assert!(details.can_remove("maya", Some("me")));
        assert!(!details.can_remove("me", Some("me")), "you leave instead");
        assert!(
            !details.can_remove("me", Some("maya")),
            "only the owner removes"
        );
        assert_eq!(details.count_label(), "3 of 10");
        let others: Vec<_> = details.others(Some("me")).map(|p| p.id.as_str()).collect();
        assert_eq!(others, ["maya", "alex"]);

        let all = &parsed.conversations;
        assert_eq!(
            group_with(all, &["alex", "me", "maya"]).map(|d| d.id.as_str()),
            Some("grp1")
        );
        assert_eq!(group_with(all, &["me", "maya"]), None, "a pair is no group");
        assert_eq!(group_with(all, &["me", "maya", "alex", "sam"]), None);

        let mut renamed = group.clone();
        assert!(renamed.apply_person(&PersonUpdate {
            admin: None,
            id: "alex".into(),
            username: None,
            display_name: Some("Alex R".into()),
            avatar_id: None,
            avatar_asset: None,
            avatar_url: None,
        }));
        assert_eq!(
            renamed.group.as_ref().unwrap().members[2].display_name,
            "Alex R"
        );
        renamed.without_member("alex");
        assert_eq!(renamed.people().count(), 2);
    }

    #[test]
    fn spaces_default_missing_invitations_to_empty() {
        let spaces: Spaces = serde_json::from_value(serde_json::json!({
            "spaces": [],
            "limits": null
        }))
        .unwrap();
        assert!(spaces.invitations.is_empty());
    }

    #[test]
    fn invitation_decodes_inviter_and_legacy_metadata() {
        let legacy: Space = serde_json::from_value(serde_json::json!({
            "id": "space", "name": "Studio", "ownerId": "owner"
        }))
        .unwrap();
        assert!(legacy.inviter.is_none());
        let invitation: Space = serde_json::from_value(serde_json::json!({
            "id": "space", "name": "Studio", "ownerId": "owner",
            "inviter": { "username": "host_user", "displayName": "Space Host" }
        }))
        .unwrap();
        let inviter = invitation.inviter.unwrap();
        assert_eq!(inviter.username, "host_user");
        assert_eq!(inviter.display_name, "Space Host");
    }

    #[test]
    fn channel_membership_and_invitation_defaults_decode_safely() {
        let detail: SpaceDetail = serde_json::from_value(serde_json::json!({
            "space": {"id":"s", "name":"Studio", "ownerId":"owner"},
            "channels": [{"id":"c", "spaceId":"s", "name":"general", "private":false}],
            "members": []
        }))
        .unwrap();
        assert!(detail.channels[0].joined);
        assert!(detail.channel_invitations.is_empty());
        let members: Members = serde_json::from_value(serde_json::json!({"members":[]})).unwrap();
        assert!(members.invitations.is_empty());
    }

    #[test]
    fn avatar_id_is_optional_json() {
        let old: Account = serde_json::from_str(r#"{"id":"old"}"#).unwrap();
        let saved: Account = serde_json::from_str(r#"{"id":"saved","avatarId":16}"#).unwrap();
        assert_eq!(old.avatar_id, None);
        assert_eq!(saved.avatar_id, Some(16));
    }

    #[test]
    fn custom_pictures_and_space_icons_parse_and_stay_optional() {
        let url = "https://cdn.caper.chat/assets/pic00000001?exp=1790000000&sig=abc";
        let account: Account = serde_json::from_value(serde_json::json!({
            "id": "u1", "avatarId": 16, "avatarAsset": "pic00000001", "avatarUrl": url
        }))
        .unwrap();
        assert_eq!(
            account.picture(),
            Some(Source {
                asset: "pic00000001",
                url: Some(url)
            })
        );
        assert_eq!(account.avatar_id, Some(16), "the saved mascot stays");
        // Old servers, and servers without CDN signing.
        let old: Member = serde_json::from_value(serde_json::json!({
            "id": "u2", "avatarId": 3, "username": "maya", "displayName": "Maya", "owner": false
        }))
        .unwrap();
        assert_eq!(old.picture(), None);
        let unsigned: Person = serde_json::from_value(serde_json::json!({
            "id": "u3", "username": "alex", "displayName": "Alex", "avatarAsset": "pic3"
        }))
        .unwrap();
        assert_eq!(
            unsigned.picture(),
            Some(Source {
                asset: "pic3",
                url: None
            })
        );
        // Authors round-trip without adding fields old payloads never had.
        let author: Author = serde_json::from_value(serde_json::json!({
            "id": "u1", "name": "Ana", "isGuest": false, "avatarAsset": "pic1", "avatarUrl": url
        }))
        .unwrap();
        assert_eq!(author.avatar_asset.as_deref(), Some("pic1"));
        let plain: Author =
            serde_json::from_value(serde_json::json!({"id":"u2","name":"Bo","isGuest":false}))
                .unwrap();
        assert_eq!(
            serde_json::to_value(&plain).unwrap(),
            serde_json::json!({"id":"u2","avatarId":null,"name":"Bo","isGuest":false})
        );
        let reactors: Reactors = serde_json::from_value(serde_json::json!({
            "messageId": "m", "reactionSeq": "1",
            "reactions": [{"emoji": "👍", "authors": [{"id": "u1", "avatarAsset": "pic1"}]}]
        }))
        .unwrap();
        assert_eq!(
            reactors.reactions[0].authors[0].picture().unwrap().asset,
            "pic1"
        );
        let peer: DirectConversations = serde_json::from_value(serde_json::json!({
            "conversations": [{"id": "dm", "peer": {"id": "u1", "username": "ana",
                "displayName": "Ana", "avatarAsset": "pic1", "avatarUrl": url},
                "lastSeq": "1", "readSeq": "1"}]
        }))
        .unwrap();
        assert_eq!(
            peer.conversations[0]
                .peer
                .as_ref()
                .unwrap()
                .picture()
                .unwrap()
                .url,
            Some(url)
        );
        let roster: Vec<VoiceOccupant> = serde_json::from_value(serde_json::json!([
            {"id": "u1", "name": "Ana", "muted": false, "deafened": false, "avatarAsset": "pic1"}
        ]))
        .unwrap();
        assert!(roster[0].picture().is_some());
        // Spaces: the list, invitations (with the inviter's picture) and detail.
        let spaces: Spaces = serde_json::from_value(serde_json::json!({
            "spaces": [{"id": "s1", "name": "Studio", "ownerId": "u1",
                "iconAsset": "icon1", "iconUrl": url}],
            "invitations": [{"id": "s2", "name": "Den", "ownerId": "u2",
                "inviter": {"username": "bo", "displayName": "Bo", "avatarId": 4,
                    "avatarAsset": "pic2"}}]
        }))
        .unwrap();
        assert_eq!(
            spaces.spaces[0].icon(),
            Some(Source {
                asset: "icon1",
                url: Some(url)
            })
        );
        assert_eq!(spaces.invitations[0].icon(), None);
        let inviter = spaces.invitations[0].inviter.as_ref().unwrap();
        assert_eq!(
            (inviter.avatar_id, inviter.picture().unwrap().asset),
            (Some(4), "pic2")
        );
        let detail: SpaceDetail = serde_json::from_value(serde_json::json!({
            "space": {"id": "s1", "name": "Studio", "ownerId": "u1", "iconAsset": ""},
            "channels": [], "members": []
        }))
        .unwrap();
        assert_eq!(detail.space.icon(), None, "an empty asset is no icon");
    }

    #[test]
    fn profile_refresh_applies_and_clears_your_picture_on_own_identities() {
        let url = "https://cdn.caper.chat/assets/pic00000009?exp=1&sig=x";
        let mut account: Account = serde_json::from_value(serde_json::json!({
            "id": "author", "username": "ana", "displayName": "Ana", "avatarId": 4,
            "avatarAsset": "pic00000009", "avatarUrl": url
        }))
        .unwrap();
        let mut own = message("self", 3);
        let mut other = message("other", 4);
        other.author.id = "other".into();
        other.author.avatar_asset = Some("their-picture".into());
        other.reply_to = Some(MessageReply::from_message(&own));
        own.thread = Some(ThreadSummary {
            reply_count: 1,
            participants: vec![own.author.clone(), other.author.clone()],
            seq: "4".into(),
        });
        let mut timeline = Timeline::default();
        timeline.reset(vec![own, other], "4").unwrap();
        timeline.apply_person(&PersonUpdate::from(&account));
        let messages: Vec<_> = timeline.messages().collect();
        assert_eq!(messages[0].author.picture().unwrap().asset, "pic00000009");
        assert_eq!(
            messages[0].author.avatar_id,
            Some(4),
            "the saved mascot behind the picture"
        );
        let participants = &messages[0].thread.as_ref().unwrap().participants;
        assert_eq!(participants[0].avatar_url.as_deref(), Some(url));
        assert_eq!(
            participants[1].avatar_asset.as_deref(),
            Some("their-picture"),
            "other people keep theirs"
        );
        let reply = messages[1].reply_to.as_ref().unwrap();
        assert_eq!(reply.author.picture().unwrap().asset, "pic00000009");
        assert_eq!(
            messages[1].author.avatar_asset.as_deref(),
            Some("their-picture")
        );
        // Removing the picture returns every own identity to the mascot.
        account.avatar_asset = None;
        account.avatar_url = None;
        timeline.apply_person(&PersonUpdate::from(&account));
        let messages: Vec<_> = timeline.messages().collect();
        assert_eq!(messages[0].author.picture(), None);
        assert_eq!(
            messages[1].reply_to.as_ref().unwrap().author.picture(),
            None
        );
        assert_eq!(messages[0].author.name, "Ana");
        assert_eq!(timeline.cursor(), "4");
    }

    #[test]
    fn person_updates_apply_by_id_keep_missing_names_and_clear_removed_pictures() {
        let update = PersonUpdate::from(&Person {
            admin: false,
            id: "u1".into(),
            username: "maya_r".into(),
            display_name: "Maya R".into(),
            avatar_id: Some(312),
            avatar_asset: Some("pic1".into()),
            avatar_url: Some("https://cdn.caper.chat/assets/pic1?exp=1&sig=x".into()),
        });
        let mut member = Member {
            admin: false,
            id: "u1".into(),
            avatar_id: Some(3),
            avatar_asset: None,
            avatar_url: None,
            username: "maya".into(),
            display_name: "Maya".into(),
            owner: true,
            role_ids: Vec::new(),
        };
        assert!(member.apply_person(&update));
        assert_eq!(
            (
                member.username.as_str(),
                member.display_name.as_str(),
                member.avatar_id,
                member.picture().unwrap().asset,
                member.owner
            ),
            ("maya_r", "Maya R", Some(312), "pic1", true)
        );
        let mut someone_else = member.clone();
        someone_else.id = "u2".into();
        someone_else.display_name = "Alex".into();
        let before = someone_else.clone();
        assert!(!someone_else.apply_person(&update));
        assert_eq!(someone_else, before);
        let mut reactor = Reactor {
            id: "u1".into(),
            username: None,
            display_name: None,
            avatar_id: None,
            avatar_asset: Some("old".into()),
            avatar_url: None,
        };
        reactor.apply_person(&update);
        assert_eq!(reactor.display_name.as_deref(), Some("Maya R"));
        assert_eq!(reactor.avatar_asset.as_deref(), Some("pic1"));
        // An update without names keeps them; a removed picture clears it.
        let removed = PersonUpdate {
            admin: None,
            id: "u1".into(),
            username: None,
            display_name: None,
            avatar_id: None,
            avatar_asset: None,
            avatar_url: None,
        };
        let mut author = Author {
            id: "u1".into(),
            avatar_id: Some(3),
            avatar_asset: Some("pic1".into()),
            avatar_url: Some("https://cdn.caper.chat/assets/pic1".into()),
            name: "Maya R".into(),
            is_guest: false,
            admin: false,
        };
        author.apply_person(&removed);
        assert_eq!(author.name, "Maya R");
        assert_eq!(author.avatar_id, Some(3), "no mascot sent: kept");
        assert_eq!(author.picture(), None);
        let mut peer = DirectPeer {
            admin: false,
            id: "u1".into(),
            username: "maya".into(),
            display_name: "Maya".into(),
            avatar_id: None,
            avatar_asset: None,
            avatar_url: None,
            team: false,
        };
        peer.apply_person(&update);
        assert_eq!(peer.display_name, "Maya R");
        let mut occupant = VoiceOccupant {
            id: "u1".into(),
            avatar_id: None,
            avatar_asset: None,
            avatar_url: None,
            name: "Maya".into(),
            muted: true,
            deafened: false,
            sharing: false,
            own: false,
        };
        occupant.apply_person(&update);
        assert_eq!((occupant.name.as_str(), occupant.muted), ("Maya R", true));
        // Your own account: only from your own updates.
        let mut account: Account =
            serde_json::from_value(serde_json::json!({"id": "me", "displayName": "Me"})).unwrap();
        assert!(!account.apply_person(&update));
        assert_eq!(account.display_name.as_deref(), Some("Me"));
    }

    #[test]
    fn person_updates_reach_nested_message_identities_without_touching_text() {
        let update = PersonUpdate {
            admin: Some(true),
            id: "author".into(),
            username: Some("ana".into()),
            display_name: Some("Ana".into()),
            avatar_id: None,
            avatar_asset: Some("pic".into()),
            avatar_url: None,
        };
        let mut original = message("original", 1);
        original.pin = Some(Pin {
            author: original.author.clone(),
            created_at: "2026-10-14T00:00:00Z".into(),
        });
        let mut wrapper = message("wrapper", 2);
        wrapper.author.id = "other".into();
        wrapper.reply_to = Some(MessageReply::from_message(&original));
        wrapper.forward = Some(Box::new(MessageForward {
            message: Some(original.clone()),
            seq: "2".into(),
            origin: None,
        }));
        wrapper.thread = Some(ThreadSummary {
            reply_count: 2,
            participants: vec![original.author.clone(), wrapper.author.clone()],
            seq: "2".into(),
        });
        wrapper.apply_person(&update);
        assert_eq!(wrapper.author.name, "A", "someone else's message");
        assert!(!wrapper.author.admin);
        assert_eq!(wrapper.reply_to.as_ref().unwrap().author.name, "Ana");
        assert!(wrapper.reply_to.as_ref().unwrap().author.admin);
        let forwarded = wrapper.forward.as_ref().unwrap().message.as_ref().unwrap();
        assert!(forwarded.author.admin);
        assert_eq!(forwarded.author.picture().unwrap().asset, "pic");
        assert_eq!(forwarded.pin.as_ref().unwrap().author.name, "Ana");
        assert!(forwarded.pin.as_ref().unwrap().author.admin);
        assert_eq!(forwarded.content.text, "original");
        let participants = &wrapper.thread.as_ref().unwrap().participants;
        assert!(participants[0].admin && !participants[1].admin);
        assert_eq!(
            (participants[0].name.as_str(), participants[1].name.as_str()),
            ("Ana", "A")
        );
    }

    #[test]
    fn space_updates_rename_and_reicon_only_their_space() {
        let mut spaces: Vec<Space> = serde_json::from_value(serde_json::json!([
            {"id": "s1", "name": "Studio", "ownerId": "u1", "iconAsset": "old"},
            {"id": "s2", "name": "Den", "ownerId": "u2"}
        ]))
        .unwrap();
        let update: Space = serde_json::from_value(serde_json::json!(
            {"id": "s1", "name": "Friends", "ownerId": "u1"}
        ))
        .unwrap();
        let applied: Vec<bool> = spaces
            .iter_mut()
            .map(|space| space.apply_space(&update))
            .collect();
        assert_eq!(applied, [true, false]);
        assert_eq!(spaces[0].name, "Friends");
        assert_eq!(spaces[0].icon(), None, "a removed icon clears");
        assert_eq!(spaces[1].name, "Den");
    }

    fn message(id: &str, seq: u64) -> Message {
        Message {
            id: id.into(),
            channel_id: "channel".into(),
            seq: seq.to_string(),
            created_at: "2026-01-01T00:00:00Z".into(),
            client_message_id: format!("client-{id}"),
            author: Author {
                id: "author".into(),
                avatar_id: None,
                avatar_asset: None,
                avatar_url: None,
                name: "A".into(),
                is_guest: false,
                admin: false,
            },
            content: Content {
                version: 1,
                kind: "text".into(),
                text: id.into(),
                attachments: Vec::new(),
                mentions: Vec::new(),
                gif: None,
                embeds: Vec::new(),
                suppress_embeds: false,
                event: None,
            },
            reactions: Vec::new(),
            reaction_seq: None,
            attachments_seq: None,
            pin: None,
            pin_seq: None,
            thread_root_id: None,
            broadcast: false,
            thread: None,
            forward: None,
            forward_seq: None,
            reply_to: None,
            revision: 1,
            edited_at: None,
            edit_seq: None,
            deleted_at: None,
            call: None,
        }
    }

    fn edit_update(mut message: Message, seq: u64, revision: u32) -> EditUpdate {
        message.content.text = "corrected".into();
        message.revision = revision;
        message.edited_at = Some("2026-10-06T00:00:00Z".into());
        message.edit_seq = Some(seq.to_string());
        EditUpdate {
            kind: "message.edited".into(),
            schema_version: 1,
            channel_id: message.channel_id.clone(),
            seq: seq.to_string(),
            message,
        }
    }

    #[test]
    fn optimistic_mutations_are_cursor_neutral_and_rollback_to_latest_shared_state() {
        let mut original = message("target", 1);
        original.content.text = "@peer target".into();
        original.content.mentions = vec![Mention {
            kind: "user".into(),
            id: Some("peer".into()),
            username: Some("peer".into()),
            color: None,
        }];
        let pin = Pin {
            author: original.author.clone(),
            created_at: "2026-10-08T00:00:00Z".into(),
        };
        let mut timeline = Timeline::default();
        timeline.reset(vec![original.clone()], "1").unwrap();
        let mut mutations = MessageMutations::default();
        mutations
            .pins
            .insert(original.id.clone(), (original.clone(), Some(pin.clone())));
        mutations
            .edits
            .insert(original.id.clone(), ("local draft".into(), 1));
        let projected = mutations.project(timeline.messages().next().unwrap());
        assert_eq!(projected.pin, Some(pin.clone()));
        assert_eq!(projected.content.text, "local draft");
        assert_eq!(projected.revision, 1);
        assert_eq!(projected.edit_seq, None);
        assert_eq!(projected.pin_seq, None);
        assert!(projected.content.mentions.is_empty());
        assert_eq!(
            timeline.messages().next().unwrap().content.mentions,
            original.content.mentions
        );
        assert_eq!(mutations.pinned(&timeline)[0].content.text, "local draft");
        assert_eq!(timeline.cursor(), "1");
        assert_eq!(
            timeline.messages().next().unwrap().content.text,
            "@peer target"
        );
        assert!(timeline.pinned_messages().next().is_none());
        let edit = edit_update(original.clone(), 2, 2);
        let remote_text = edit.message.content.text.clone();
        timeline.apply_edit(edit).unwrap();
        timeline
            .apply_pin(pin_update(original.clone(), 3, true))
            .unwrap();
        assert_eq!(
            mutations
                .project(timeline.messages().next().unwrap())
                .content
                .text,
            remote_text
        );
        mutations
            .pins
            .insert(original.id.clone(), (original.clone(), None));
        assert!(mutations.pinned(&timeline).is_empty());
        assert!(
            mutations
                .project(timeline.messages().next().unwrap())
                .pin
                .is_none()
        );
        mutations = MessageMutations::default();
        let restored = mutations.pinned(&timeline);
        assert_eq!(restored[0].content.text, remote_text);
        assert_eq!(restored[0].pin_seq.as_deref(), Some("3"));
        assert_eq!(timeline.cursor(), "3");
        // An unloaded pin is a separate collection, never a page insertion.
        timeline.reset(vec![], "3").unwrap();
        timeline.reset_pins(restored.clone()).unwrap();
        mutations
            .pins
            .insert(original.id, (restored[0].clone(), None));
        assert!(mutations.pinned(&timeline).is_empty());
        assert_eq!(timeline.messages().count(), 0);
        mutations.pins.clear();
        assert_eq!(mutations.pinned(&timeline), restored);
    }

    #[test]
    fn http_edit_snapshots_do_not_skip_replay_or_insert_unloaded_rows() {
        let original = message("one", 3);
        let mut timeline = Timeline::default();
        timeline.reset(vec![original.clone()], "10").unwrap();
        let corrected = edit_update(original.clone(), 12, 2).message;
        timeline.merge_edit_ack(corrected).unwrap();
        assert_eq!(timeline.cursor(), "10");
        assert_eq!(
            timeline.messages().next().unwrap().content.text,
            "corrected"
        );
        timeline.merge_edit_ack(original).unwrap();
        assert_eq!(timeline.messages().next().unwrap().revision, 2);
        let unloaded = message("unloaded", 2);
        timeline
            .merge_edit_ack(edit_update(unloaded.clone(), 13, 3).message)
            .unwrap();
        assert_eq!(timeline.messages().count(), 1);
        timeline.prepend(vec![unloaded]).unwrap();
        assert_eq!(timeline.messages().next().unwrap().revision, 3);
        assert_eq!(timeline.cursor(), "10");
        assert_eq!(
            timeline.apply_edit(edit_update(message("earlier", 5), 11, 2)),
            Ok(Apply::Applied)
        );
        assert_eq!(
            timeline.cursor(),
            "11",
            "The earlier event must remain replayable after the HTTP snapshot"
        );
    }

    #[test]
    fn edits_preserve_identity_and_independent_revisions_on_loaded_and_pinned_rows() {
        let mut original = message("one", 3);
        original.reaction_seq = Some("12".into());
        original.reactions = vec![Reaction {
            emoji: "👍".into(),
            author_ids: vec!["other".into()],
            custom: None,
        }];
        original.pin_seq = Some("13".into());
        original.pin = Some(Pin {
            author: original.author.clone(),
            created_at: "2026-10-05T00:00:00Z".into(),
        });
        original.thread_root_id = Some("root".into());
        original.broadcast = true;
        original.thread = Some(ThreadSummary {
            reply_count: 4,
            participants: vec![original.author.clone()],
            seq: "11".into(),
        });
        let mut timeline = Timeline::default();
        timeline.reset(vec![original.clone()], "13").unwrap();
        timeline.reset_pins(vec![original.clone()]).unwrap();
        let mut update = edit_update(original.clone(), 14, 2);
        update.message.reactions.clear();
        update.message.reaction_seq = None;
        update.message.pin = None;
        update.message.pin_seq = None;
        update.message.thread = None;
        assert_eq!(timeline.apply_edit(update), Ok(Apply::Applied));
        assert_eq!(timeline.cursor(), "14");
        let current = timeline.messages().next().unwrap();
        assert_eq!(current.content.text, "corrected");
        assert_eq!(current.seq, "3");
        assert_eq!(current.created_at, "2026-01-01T00:00:00Z");
        assert_eq!(current.reaction_seq.as_deref(), Some("12"));
        assert_eq!(current.reactions[0].author_ids, ["other"]);
        assert_eq!(current.pin_seq.as_deref(), Some("13"));
        assert_eq!(current.thread.as_ref().unwrap().seq, "11");
        assert!(current.broadcast);
        assert_eq!(
            timeline.pinned_messages().next().unwrap().content.text,
            "corrected"
        );
        timeline.prepend(vec![original.clone()]).unwrap();
        timeline.reset_pins(vec![original]).unwrap();
        assert_eq!(timeline.messages().next().unwrap().revision, 2);
        assert_eq!(
            timeline.pinned_messages().next().unwrap().content.text,
            "corrected"
        );
        assert_eq!(timeline.cursor(), "14");
    }

    #[test]
    fn unloaded_edits_do_not_insert_ghost_messages_and_overlay_later_thread_pages() {
        let mut timeline = Timeline::default();
        timeline.reset(vec![message("recent", 10)], "10").unwrap();
        let mut older = message("older", 3);
        older.thread_root_id = Some("root".into());
        assert_eq!(
            timeline.apply_edit(edit_update(older.clone(), 11, 2)),
            Ok(Apply::Applied)
        );
        assert_eq!(timeline.messages().count(), 1);
        timeline.prepend(vec![older.clone()]).unwrap();
        let loaded = timeline.messages().next().unwrap();
        assert_eq!(loaded.content.text, "corrected");
        assert_eq!(loaded.seq, "3");
        assert_eq!(loaded.thread_root_id.as_deref(), Some("root"));
        assert_eq!(timeline.cursor(), "11");
        assert_eq!(
            timeline.apply_edit(edit_update(older.clone(), 11, 2)),
            Ok(Apply::Duplicate)
        );
        assert_eq!(
            timeline.apply_edit(edit_update(older, 13, 3)),
            Ok(Apply::Resync)
        );
    }

    #[test]
    fn edit_sequence_is_not_creation_sequence_and_old_messages_default_to_revision_one() {
        let mut value = serde_json::to_value(message("one", 3)).unwrap();
        value.as_object_mut().unwrap().remove("revision");
        assert_eq!(
            serde_json::from_value::<Message>(value).unwrap().revision,
            1
        );
        let mut timeline = Timeline::default();
        let mut invalid = edit_update(message("one", 3), 4, 2);
        invalid.seq = "3".into();
        assert!(timeline.apply_edit(invalid).is_err());
        assert!(
            edit_update(message("one", 3), 3, 2)
                .message
                .validate()
                .is_err()
        );
    }

    #[test]
    fn forward_labels_name_only_public_channels() {
        let label = |origin: serde_json::Value| {
            serde_json::from_value::<MessageForward>(
                serde_json::json!({"message":null,"seq":"0","origin":origin}),
            )
            .unwrap()
            .label()
        };
        assert_eq!(
            label(serde_json::json!({"kind":"channel","name":"general"})),
            "Forwarded from #general"
        );
        assert_eq!(
            label(serde_json::json!({"kind":"private"})),
            "Forwarded from a private channel"
        );
        assert_eq!(
            label(serde_json::json!({"kind":"direct"})),
            "Forwarded from a direct message"
        );
        // A newer server's kind, or none from an older one, still parses.
        assert_eq!(label(serde_json::json!({"kind":"thread"})), "Forwarded");
        assert_eq!(label(serde_json::Value::Null), "Forwarded");
    }

    #[test]
    fn forward_source_and_destination_revisions_merge_independently() {
        let mut wrapper = message("wrapper", 1);
        let mut source = message("original", 89);
        source.channel_id = "private-source".into();
        wrapper.forward = Some(Box::new(MessageForward {
            message: Some(source.clone()),
            seq: "9007199254740995".into(),
            origin: None,
        }));
        wrapper.forward_seq = Some("1".into());
        // Deleting a wrapper is an edit, not a source-forward revision.
        let mut deleted = wrapper.clone();
        deleted.revision = 2;
        deleted.edit_seq = Some("4".into());
        deleted.edited_at = Some("2026-10-06T12:02:00Z".into());
        deleted.deleted_at = Some("2026-10-06T12:02:00Z".into());
        deleted.forward = Some(Box::new(MessageForward {
            message: None,
            seq: "0".into(),
            origin: None,
        }));
        deleted.forward_seq = Some("4".into());
        let mut deletion_timeline = Timeline::default();
        deletion_timeline.reset(vec![wrapper.clone()], "1").unwrap();
        deletion_timeline.merge_edit_snapshot(deleted).unwrap();
        deletion_timeline.merge_forward(&wrapper);
        deletion_timeline.prepend(vec![wrapper.clone()]).unwrap();
        let tombstone = deletion_timeline.messages().next().unwrap();
        assert!(tombstone.forward.as_ref().unwrap().message.is_none());
        assert_eq!(tombstone.forward_seq.as_deref(), Some("4"));
        let mut timeline = Timeline::default();
        timeline.reset(vec![wrapper.clone()], "1").unwrap();
        let mut stale = wrapper.clone();
        stale.forward.as_mut().unwrap().seq = "9007199254740993".into();
        stale
            .forward
            .as_mut()
            .unwrap()
            .message
            .as_mut()
            .unwrap()
            .content
            .text = "stale".into();
        stale.forward_seq = Some("2".into());
        assert_eq!(
            timeline
                .apply_forward(ForwardUpdate {
                    kind: "message.forward".into(),
                    schema_version: 1,
                    channel_id: "channel".into(),
                    seq: "2".into(),
                    message: stale
                })
                .unwrap(),
            Apply::Applied
        );
        let visible = timeline.messages().next().unwrap();
        assert_eq!(
            visible
                .forward
                .as_ref()
                .unwrap()
                .message
                .as_ref()
                .unwrap()
                .content
                .text,
            "original"
        );
        assert_eq!(visible.forward_seq.as_deref(), Some("2"));
        assert_eq!(visible.seq, "1");
        assert_eq!(timeline.cursor(), "2");
        wrapper.id = "unloaded".into();
        wrapper.forward_seq = Some("3".into());
        timeline
            .apply_forward(ForwardUpdate {
                kind: "message.forward".into(),
                schema_version: 1,
                channel_id: "channel".into(),
                seq: "3".into(),
                message: wrapper.clone(),
            })
            .unwrap();
        assert_eq!(timeline.messages().count(), 1);
        let mut old_page = wrapper;
        old_page.seq = "0".into();
        old_page.forward.as_mut().unwrap().seq = "89".into();
        old_page
            .forward
            .as_mut()
            .unwrap()
            .message
            .as_mut()
            .unwrap()
            .content
            .text = "old page".into();
        timeline.prepend(vec![old_page]).unwrap();
        assert_eq!(
            timeline
                .messages()
                .next()
                .unwrap()
                .forward
                .as_ref()
                .unwrap()
                .message
                .as_ref()
                .unwrap()
                .content
                .text,
            "original"
        );
    }

    #[test]
    fn deduplicates_and_closes_asymmetric_gap() {
        let mut timeline = Timeline::default();
        timeline.reset(vec![message("one", 1)], "1").unwrap();
        assert_eq!(
            timeline.apply(message("three", 3)).unwrap(),
            Apply::Buffered
        );
        assert_eq!(timeline.apply(message("two", 2)).unwrap(), Apply::Applied);
        assert_eq!(
            timeline.apply(message("three-copy", 3)).unwrap(),
            Apply::Duplicate
        );
        assert_eq!(timeline.cursor(), "3");
        assert_eq!(
            timeline
                .messages()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            ["one", "two", "three"]
        );
    }

    #[test]
    fn rejects_noncanonical_cursor() {
        assert!(sequence("01").is_err());
        assert!(sequence("-1").is_err());
        assert!(sequence("+1").is_err());
        assert!(sequence("١").is_err());
        assert!(sequence("9223372036854775808").is_err());
        assert_eq!(sequence("9223372036854775807"), Ok(i64::MAX as u64));
        assert_eq!(sequence("0"), Ok(0));
    }

    #[test]
    fn unsupported_content_does_not_advance_cursor_or_render() {
        let mut timeline = Timeline::default();
        let mut invalid = message("bad", 1);
        invalid.content.version = 2;
        assert!(timeline.apply(invalid.clone()).is_err());
        invalid.content.version = 1;
        invalid.content.kind = "attachment".into();
        assert!(timeline.merge_sent(invalid).is_err());
        assert_eq!(timeline.cursor(), "0");
        assert_eq!(timeline.messages().count(), 0);
    }

    fn wire_message(attachments: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "id": "m1", "channelId": "channel", "seq": "1", "createdAt": "2026-10-03T00:00:00Z",
            "clientMessageId": "client", "author": {"id": "u", "name": "U", "isGuest": false},
            "content": {"version": 1, "type": "text", "text": "", "attachments": attachments}
        })
    }

    #[test]
    fn attachments_parse_tolerantly_without_rejecting_messages() {
        let message: Message = serde_json::from_value(wire_message(serde_json::json!([
            {"id": "img", "kind": "image", "contentType": "image/png", "name": "a.png", "size": 1200,
             "width": 640, "height": 480, "preview": {}, "url": "https://cdn.caper.chat/original/img?exp=9&sig=s",
             "previewUrl": "https://cdn.caper.chat/preview/img?exp=9&sig=p", "futureField": 1},
            {"id": "gone", "kind": "file", "contentType": "application/pdf", "name": "a.pdf", "size": 9,
             "unavailable": true},
            {"id": "video", "kind": "video", "contentType": "video/mp4", "name": "v.mp4", "size": 2.0,
             "durationMs": 1500.4},
            {"id": "bad-kind", "kind": "hologram", "contentType": "x/y", "name": "x", "size": 1},
            {"id": "bad-url", "kind": "file", "contentType": "x/y", "name": "x", "size": 1, "url": "javascript:alert(1)"},
            {"id": "bad-width", "kind": "image", "contentType": "image/png", "name": "x", "size": 1, "width": -4},
            {"kind": "file", "contentType": "x/y", "name": "missing id", "size": 1},
            {"id": "no-size", "kind": "file", "contentType": "x/y", "name": "x"},
            "not an object",
            null
        ])))
        .unwrap();
        message.validate().unwrap();
        let ids: Vec<_> = message
            .content
            .attachments
            .iter()
            .map(|item| item.id.as_str())
            .collect();
        assert_eq!(ids, ["img", "gone", "video"]);
        let image = &message.content.attachments[0];
        assert_eq!(image.kind, AttachmentKind::Image);
        assert_eq!((image.width, image.height), (Some(640), Some(480)));
        assert!(image.preview);
        assert!(image.preview_url.is_some());
        assert!(message.content.attachments[1].unavailable);
        assert_eq!(message.content.attachments[2].duration_ms, Some(1500));

        // A non-array field is no attachments, never a failed message.
        for value in [
            serde_json::json!({"id": "x"}),
            serde_json::json!("text"),
            serde_json::Value::Null,
        ] {
            let message: Message = serde_json::from_value(wire_message(value)).unwrap();
            assert!(message.content.attachments.is_empty());
        }
        let mut legacy = wire_message(serde_json::Value::Null);
        legacy["content"]
            .as_object_mut()
            .unwrap()
            .remove("attachments");
        let message: Message = serde_json::from_value(legacy).unwrap();
        assert!(message.content.attachments.is_empty());
    }

    #[test]
    fn attachments_round_trip_through_serialization() {
        let message: Message = serde_json::from_value(wire_message(serde_json::json!([
            {"id": "img", "kind": "image", "contentType": "image/png", "name": "a.png", "size": 3,
             "preview": {}, "url": "https://cdn.caper.chat/original/img?exp=9&sig=s"}
        ])))
        .unwrap();
        let encoded = serde_json::to_value(&message).unwrap();
        assert_eq!(
            encoded["content"]["attachments"][0],
            serde_json::json!({"id": "img", "kind": "image", "contentType": "image/png", "name": "a.png",
                "size": 3, "preview": {}, "url": "https://cdn.caper.chat/original/img?exp=9&sig=s"})
        );
        let decoded: Message = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, message);
        let plain = serde_json::to_value(message_without_attachments()).unwrap();
        assert!(plain["content"].get("attachments").is_none());
    }

    fn message_without_attachments() -> Message {
        message("plain", 1)
    }

    fn voice_note(transcript: serde_json::Value) -> serde_json::Value {
        let mut file = serde_json::json!({
            "id": "voice", "kind": "audio", "contentType": "audio/mp4",
            "name": "Voice message.m4a", "size": 31337, "durationMs": 4200,
            "url": "https://cdn.caper.chat/original/voice?exp=9&sig=s",
            "voice": true, "waveform": "AAECAw=="
        });
        if !transcript.is_null() {
            file["transcript"] = transcript;
        }
        file
    }

    #[test]
    fn voice_attachments_parse_transcript_states_tolerantly() {
        let parse = |value| Attachment::parse(&value).unwrap();
        let pending = parse(voice_note(serde_json::json!({"status": "pending"})));
        assert!(pending.voice);
        assert_eq!(pending.waveform.as_deref(), Some("AAECAw=="));
        assert_eq!(pending.duration_ms, Some(4200));
        assert_eq!(pending.transcript, Some(Transcript::Pending));
        assert_eq!(pending.transcript_view(), TranscriptView::Pending);

        let ready = parse(voice_note(
            serde_json::json!({"status": "ready", "text": "  Yo what's going on  "}),
        ));
        assert_eq!(
            ready.transcript_view(),
            TranscriptView::Text("Yo what's going on")
        );
        for hidden in [
            serde_json::json!({"status": "ready", "text": "   "}),
            serde_json::json!({"status": "ready"}),
            serde_json::json!({"status": "failed"}),
            serde_json::json!({"status": "summarising", "text": "future"}),
            serde_json::json!({"status": 3}),
            serde_json::json!("ready"),
            serde_json::Value::Null,
        ] {
            let file = parse(voice_note(hidden.clone()));
            assert_eq!(file.transcript_view(), TranscriptView::Hidden, "{hidden}");
        }
        assert_eq!(
            parse(voice_note(serde_json::json!({"status": "summarising"}))).transcript,
            None,
            "unknown statuses read as absent"
        );
        // Only `voice: true` attachments ever show a transcript.
        let mut plain = voice_note(serde_json::json!({"status": "ready", "text": "hi"}));
        plain["voice"] = serde_json::json!("yes");
        let plain = parse(plain);
        assert!(!plain.voice);
        assert_eq!(plain.transcript_view(), TranscriptView::Hidden);
        // An empty or non-string waveform draws the placeholder.
        let mut flat = voice_note(serde_json::Value::Null);
        flat["waveform"] = serde_json::json!("");
        assert_eq!(parse(flat).waveform, None);
        let mut odd = voice_note(serde_json::Value::Null);
        odd["waveform"] = serde_json::json!([1, 2]);
        assert_eq!(parse(odd).waveform, None);
    }

    #[test]
    fn voice_fields_round_trip_and_ordinary_files_stay_unchanged() {
        let message: Message =
            serde_json::from_value(wire_message(serde_json::json!([voice_note(
                serde_json::json!({"status": "ready", "text": "Hello"})
            )])))
            .unwrap();
        let encoded = serde_json::to_value(&message).unwrap();
        let file = &encoded["content"]["attachments"][0];
        assert_eq!(file["voice"], true);
        assert_eq!(file["waveform"], "AAECAw==");
        assert_eq!(
            file["transcript"],
            serde_json::json!({"status": "ready", "text": "Hello"})
        );
        let decoded: Message = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, message);
        let pending = serde_json::to_value(Transcript::Pending).unwrap();
        assert_eq!(pending, serde_json::json!({"status": "pending"}));
        let ordinary: Message = serde_json::from_value(wire_message(serde_json::json!([
            {"id": "a", "kind": "audio", "contentType": "audio/flac", "name": "a.flac", "size": 3}
        ])))
        .unwrap();
        let encoded = serde_json::to_value(&ordinary).unwrap();
        let file = encoded["content"]["attachments"][0].as_object().unwrap();
        for absent in ["voice", "waveform", "transcript"] {
            assert!(!file.contains_key(absent), "{absent} is not written back");
        }
        assert_eq!(
            attachments_label(&ordinary.content.attachments),
            "Attachment"
        );
        assert_eq!(attachments_label(&message.content.attachments), "Hello");
        let mut concealed = message.content.attachments.clone();
        concealed[0].spoiler = true;
        assert_eq!(attachments_label(&concealed), "Voice message");
    }

    #[test]
    fn transcript_updates_replace_voice_files_without_losing_their_fields() {
        let mut timeline = Timeline::default();
        let mut sent: Message =
            serde_json::from_value(wire_message(serde_json::json!([voice_note(
                serde_json::json!({"status": "pending"})
            )])))
            .unwrap();
        sent.attachments_seq = Some("1".into());
        timeline.reset(vec![sent], "1").unwrap();
        let update: AttachmentUpdate = serde_json::from_value(serde_json::json!({
            "type": "message.attachments", "schemaVersion": 1, "channelId": "channel",
            "seq": "2", "messageId": "m1",
            "attachments": [voice_note(serde_json::json!({"status": "ready", "text": "Yo"}))]
        }))
        .unwrap();
        assert_eq!(timeline.apply_attachments(update), Ok(Apply::Applied));
        let file = &timeline
            .messages()
            .find(|message| message.id == "m1")
            .unwrap()
            .content
            .attachments[0];
        assert!(file.voice);
        assert_eq!(file.waveform.as_deref(), Some("AAECAw=="));
        assert_eq!(file.duration_ms, Some(4200));
        assert_eq!(file.transcript_view(), TranscriptView::Text("Yo"));
    }

    #[test]
    fn http_confirmation_does_not_advance_replay_cursor() {
        let mut timeline = Timeline::default();
        timeline.reset(vec![message("ten", 10)], "10").unwrap();
        timeline.merge_sent(message("twelve", 12)).unwrap();
        assert_eq!(
            timeline.cursor(),
            "10",
            "only ordered gateway replay advances the cursor"
        );
        assert_eq!(
            timeline.apply(message("eleven", 11)).unwrap(),
            Apply::Applied
        );
        assert_eq!(
            timeline.apply(message("twelve", 12)).unwrap(),
            Apply::Applied
        );
        assert_eq!(timeline.cursor(), "12");
    }

    #[test]
    fn reaction_sequences_bridge_messages_and_reject_gaps() {
        let mut timeline = Timeline::default();
        assert_eq!(timeline.apply(message("one", 1)).unwrap(), Apply::Applied);
        assert_eq!(timeline.apply_sequence("2").unwrap(), Apply::Applied);
        assert_eq!(timeline.apply_sequence("2").unwrap(), Apply::Duplicate);
        assert_eq!(timeline.apply(message("three", 3)).unwrap(), Apply::Applied);
        assert_eq!(timeline.apply_sequence("5").unwrap(), Apply::Resync);
        assert_eq!(timeline.cursor(), "3");
        assert_eq!(
            timeline.messages().count(),
            2,
            "reaction does not manufacture a message"
        );
    }

    #[test]
    fn reaction_updates_are_revisioned_and_http_ack_does_not_move_cursor() {
        let mut timeline = Timeline::default();
        timeline.apply(message("one", 1)).unwrap();
        let update = |seq: &str, authors: &[&str]| ReactionUpdate {
            kind: "message.reactions".into(),
            schema_version: 1,
            channel_id: "channel".into(),
            seq: seq.into(),
            message_id: "one".into(),
            reactions: vec![Reaction {
                emoji: "👍".into(),
                author_ids: authors.iter().map(|id| (*id).into()).collect(),
                custom: None,
            }],
        };
        timeline.merge_reaction_ack(update("3", &["me"])).unwrap();
        assert_eq!(timeline.cursor(), "1");
        timeline
            .merge_reaction_ack(update("2", &["other"]))
            .unwrap();
        let reaction = &timeline.messages().next().unwrap().reactions[0];
        assert_eq!(reaction.author_ids, ["me"]);
        assert_eq!(timeline.apply_sequence("2"), Ok(Apply::Applied));
        assert_eq!(
            timeline.apply_reactions(update("3", &["me"])),
            Ok(Apply::Applied)
        );
        assert_eq!(timeline.cursor(), "3");
    }

    #[test]
    fn stale_history_cannot_erase_newer_reactions() {
        let mut timeline = Timeline::default();
        let mut current = message("one", 1);
        current.reaction_seq = Some("8".into());
        current.reactions = vec![Reaction {
            emoji: "❤️".into(),
            author_ids: vec!["me".into()],
            custom: None,
        }];
        timeline.reset(vec![current], "8").unwrap();
        timeline.prepend(vec![message("one", 1)]).unwrap();
        assert_eq!(
            timeline.messages().next().unwrap().reaction_seq.as_deref(),
            Some("8")
        );
        assert_eq!(timeline.messages().next().unwrap().reactions.len(), 1);
    }

    fn reaction_update(message_id: &str, seq: u64, author: &str) -> ReactionUpdate {
        ReactionUpdate {
            kind: "message.reactions".into(),
            schema_version: 1,
            channel_id: "channel".into(),
            seq: seq.to_string(),
            message_id: message_id.into(),
            reactions: vec![Reaction {
                emoji: "👍".into(),
                author_ids: vec![author.into()],
                custom: None,
            }],
        }
    }

    fn pin_update(mut message: Message, seq: u64, active: bool) -> PinUpdate {
        message.pin = active.then(|| Pin {
            author: message.author.clone(),
            created_at: "2026-01-02T00:00:00Z".into(),
        });
        message.pin_seq = Some(seq.to_string());
        PinUpdate {
            kind: "message.pin".into(),
            schema_version: 1,
            channel_id: "channel".into(),
            seq: seq.to_string(),
            message,
        }
    }

    #[test]
    fn old_pins_stay_separate_and_gateway_sequence_advances() {
        let mut timeline = Timeline::default();
        timeline.reset(vec![message("new", 10)], "10").unwrap();
        let update = pin_update(message("old", 1), 11, true);
        assert_eq!(timeline.apply_pin(update), Ok(Apply::Applied));
        assert_eq!(timeline.cursor(), "11");
        assert_eq!(
            timeline.messages().count(),
            1,
            "an old pin does not enter paginated history"
        );
        assert_eq!(timeline.pinned_messages().next().unwrap().id, "old");
    }

    #[test]
    fn profile_refresh_changes_identity_by_id_without_rewriting_history_or_cursor() {
        let account: Account = serde_json::from_value(serde_json::json!({
            "id": "author", "username": "new_user", "displayName": "New Name"
        }))
        .unwrap();
        let mut own = message("self", 3);
        own.content.text = "Keep @old_user".into();
        let mut other = message("other", 5);
        other.author.id = "other".into();
        own.thread = Some(ThreadSummary {
            reply_count: 1,
            participants: vec![own.author.clone(), other.author.clone()],
            seq: "5".into(),
        });
        other.forward = Some(Box::new(MessageForward {
            message: Some(own.clone()),
            seq: "5".into(),
            origin: None,
        }));
        let mut timeline = Timeline::default();
        timeline.reset(vec![own, other], "5").unwrap();
        timeline
            .apply_pin(pin_update(message("old", 1), 6, true))
            .unwrap();
        timeline.apply_person(&PersonUpdate::from(&account));
        let messages: Vec<_> = timeline.messages().collect();
        assert_eq!(messages[0].author.name, "New Name");
        assert_eq!(messages[0].content.text, "Keep @old_user");
        assert_eq!(
            messages[0].thread.as_ref().unwrap().participants[1].name,
            "A"
        );
        assert_eq!(messages[1].author.name, "A");
        assert_eq!(
            messages[1]
                .forward
                .as_ref()
                .unwrap()
                .message
                .as_ref()
                .unwrap()
                .author
                .name,
            "New Name"
        );
        let pin = timeline.pinned_messages().next().unwrap();
        assert_eq!(pin.author.name, "New Name");
        assert_eq!(pin.pin.as_ref().unwrap().author.name, "New Name");
        assert_eq!(timeline.cursor(), "6");
        assert_eq!(messages.len(), 2);
    }

    #[test]
    fn pinned_reactions_survive_delayed_pin_acknowledgements_and_history() {
        for loaded in [false, true] {
            let mut timeline = Timeline::default();
            let original = pin_update(message("old", 1), 2, true).message;
            let mut page = vec![message("new", 10)];
            if loaded {
                page.push(original.clone());
            }
            timeline.reset(page, "10").unwrap();
            timeline.reset_pins(vec![original.clone()]).unwrap();
            timeline
                .merge_reaction_ack(reaction_update("old", 12, "alice"))
                .unwrap();
            assert_eq!(timeline.cursor(), "10");
            assert_eq!(
                timeline.pinned_messages().next().unwrap().reactions[0].author_ids,
                ["alice"]
            );
            timeline
                .apply_reactions(reaction_update("old", 11, "stale"))
                .unwrap();
            timeline
                .merge_pin_ack(pin_update(original.clone(), 13, true))
                .unwrap();
            assert_eq!(
                timeline
                    .pinned_messages()
                    .next()
                    .unwrap()
                    .reaction_seq
                    .as_deref(),
                Some("12")
            );
            timeline.prepend(vec![original.clone()]).unwrap();
            assert_eq!(
                timeline.messages().next().unwrap().reactions[0].author_ids,
                ["alice"]
            );
            let mut removed = reaction_update("old", 14, "alice");
            removed.reactions.clear();
            timeline.merge_reaction_ack(removed).unwrap();
            timeline
                .merge_pin_ack(pin_update(original, 13, true))
                .unwrap();
            assert!(
                timeline
                    .pinned_messages()
                    .next()
                    .unwrap()
                    .reactions
                    .is_empty()
            );
            assert_eq!(
                timeline
                    .pinned_messages()
                    .next()
                    .unwrap()
                    .reaction_seq
                    .as_deref(),
                Some("14")
            );
            assert_eq!(timeline.messages().count(), 2);
            let mut noop = pin_update(message("old", 1), 2, true);
            noop.message.reaction_seq = Some("15".into());
            noop.message.reactions = reaction_update("old", 15, "carol").reactions;
            timeline.merge_pin_ack(noop).unwrap();
            let pinned = timeline.pinned_messages().next().unwrap();
            assert_eq!(pinned.pin_seq.as_deref(), Some("13"));
            assert_eq!(pinned.reactions[0].author_ids, ["carol"]);
            assert_eq!(
                timeline.messages().next().unwrap().reaction_seq.as_deref(),
                Some("15")
            );
        }
    }

    #[test]
    fn pins_share_reactions_without_entering_channel_pagination() {
        for loaded in [false, true] {
            let mut timeline = Timeline::default();
            let pinned = pin_update(message("old", 1), 8, true).message;
            let mut messages = vec![message("new", 10)];
            if loaded {
                messages.push(pinned.clone());
            }
            timeline.reset(messages, "10").unwrap();
            timeline.reset_pins(vec![pinned.clone()]).unwrap();
            timeline
                .apply_reactions(reaction_update("old", 11, "peer"))
                .unwrap();
            assert_eq!(
                timeline.pinned_messages().next().unwrap().reactions[0].author_ids,
                ["peer"]
            );
            assert_eq!(timeline.messages().count(), if loaded { 2 } else { 1 });
            let mut removed = reaction_update("old", 14, "peer");
            removed.reactions.clear();
            timeline.merge_reaction_ack(removed).unwrap();
            timeline
                .apply_pin(pin_update(pinned.clone(), 12, false))
                .unwrap();
            timeline
                .apply_pin(pin_update(pinned.clone(), 13, true))
                .unwrap();
            let latest = timeline.pinned_messages().next().unwrap();
            assert_eq!(latest.reaction_seq.as_deref(), Some("14"));
            assert!(latest.reactions.is_empty());
            assert_eq!(timeline.cursor(), "13");
            timeline.prepend(vec![pinned]).unwrap();
            let latest = timeline.messages().next().unwrap();
            assert_eq!(latest.reaction_seq.as_deref(), Some("14"));
            assert!(latest.reactions.is_empty());
        }
    }

    #[test]
    fn first_pin_overlays_unseen_reactions_and_stale_pin_revisions_can_carry_newer_reactions() {
        let mut timeline = Timeline::default();
        timeline.reset(vec![message("new", 10)], "10").unwrap();
        timeline
            .apply_reactions(reaction_update("old", 11, "peer"))
            .unwrap();
        timeline
            .apply_pin(pin_update(message("old", 1), 12, true))
            .unwrap();
        assert_eq!(
            timeline
                .pinned_messages()
                .next()
                .unwrap()
                .reaction_seq
                .as_deref(),
            Some("11")
        );
        let mut snapshot = pin_update(message("old", 1), 12, true);
        snapshot.message.reaction_seq = Some("15".into());
        timeline.merge_pin_ack(snapshot).unwrap();
        assert!(
            timeline
                .pinned_messages()
                .next()
                .unwrap()
                .reactions
                .is_empty()
        );
        timeline.prepend(vec![message("old", 1)]).unwrap();
        assert_eq!(
            timeline.messages().next().unwrap().reaction_seq.as_deref(),
            Some("15")
        );
        assert_eq!(timeline.cursor(), "12");
    }

    #[test]
    fn stale_history_cannot_resurrect_an_unpin() {
        let mut timeline = Timeline::default();
        timeline.reset(vec![message("new", 10)], "10").unwrap();
        timeline
            .merge_pin_ack(pin_update(message("old", 1), 15, false))
            .unwrap();
        let mut stale = message("old", 1);
        stale.pin = Some(Pin {
            author: stale.author.clone(),
            created_at: stale.created_at.clone(),
        });
        stale.pin_seq = Some("12".into());
        timeline.prepend(vec![stale]).unwrap();
        let old = timeline
            .messages()
            .find(|message| message.id == "old")
            .unwrap();
        assert!(old.pin.is_none());
        assert_eq!(old.pin_seq.as_deref(), Some("15"));
        assert_eq!(timeline.pinned_messages().count(), 0);
    }

    #[test]
    fn pin_http_ack_does_not_advance_gateway_cursor() {
        let mut timeline = Timeline::default();
        timeline.reset(vec![message("one", 1)], "1").unwrap();
        timeline
            .merge_pin_ack(pin_update(message("one", 1), 3, true))
            .unwrap();
        assert_eq!(timeline.cursor(), "1");
        assert_eq!(timeline.apply_sequence("2"), Ok(Apply::Applied));
        assert_eq!(
            timeline.apply_pin(pin_update(message("one", 1), 3, true)),
            Ok(Apply::Applied)
        );
        assert_eq!(timeline.cursor(), "3");
    }

    #[test]
    fn complete_pin_snapshot_rejects_old_ack_and_stale_page() {
        let mut timeline = Timeline::default();
        let stale = pin_update(message("old", 1), 4, true);
        timeline.reset(vec![message("new", 50)], "60").unwrap();
        timeline.reset_pins(vec![]).unwrap();
        timeline.merge_pin_ack(stale.clone()).unwrap();
        assert_eq!(timeline.pinned_messages().count(), 0);
        timeline.prepend(vec![stale.message]).unwrap();
        assert!(
            timeline
                .messages()
                .find(|message| message.id == "old")
                .unwrap()
                .pin
                .is_none()
        );
        assert_eq!(
            timeline.apply_pin(pin_update(message("old", 1), 61, true)),
            Ok(Apply::Applied)
        );
        assert!(
            timeline
                .messages()
                .find(|message| message.id == "old")
                .unwrap()
                .pin
                .is_some()
        );
        assert_eq!(timeline.pinned_messages().count(), 1);
    }

    #[test]
    fn reaction_arriving_before_older_page_is_overlaid() {
        let mut timeline = Timeline::default();
        timeline.reset(vec![message("newer", 10)], "10").unwrap();
        assert_eq!(
            timeline
                .apply_reactions(reaction_update("older", 11, "live"))
                .unwrap(),
            Apply::Applied
        );
        timeline.prepend(vec![message("older", 1)]).unwrap();
        let older = timeline
            .messages()
            .find(|message| message.id == "older")
            .unwrap();
        assert_eq!(older.reaction_seq.as_deref(), Some("11"));
        assert_eq!(older.reactions[0].author_ids, ["live"]);
    }

    #[test]
    fn stale_older_page_does_not_erase_unseen_reaction() {
        let mut timeline = Timeline::default();
        timeline.reset(vec![message("newer", 10)], "10").unwrap();
        timeline
            .merge_reaction_ack(reaction_update("older", 15, "live"))
            .unwrap();
        let mut stale = message("older", 1);
        stale.reaction_seq = Some("12".into());
        stale.reactions = vec![Reaction {
            emoji: "👍".into(),
            author_ids: vec!["stale".into()],
            custom: None,
        }];
        timeline.prepend(vec![stale]).unwrap();
        let older = timeline
            .messages()
            .find(|message| message.id == "older")
            .unwrap();
        assert_eq!(older.reaction_seq.as_deref(), Some("15"));
        assert_eq!(older.reactions[0].author_ids, ["live"]);
    }

    #[test]
    fn too_many_unseen_reactions_trigger_resync_and_clear_cache() {
        let mut timeline = Timeline::default();
        for seq in 1..=256 {
            assert_eq!(
                timeline
                    .apply_reactions(reaction_update(&format!("message-{seq}"), seq, "author"))
                    .unwrap(),
                Apply::Applied
            );
        }
        assert_eq!(
            timeline
                .apply_reactions(reaction_update("overflow", 257, "author"))
                .unwrap(),
            Apply::Resync
        );
        timeline.prepend(vec![message("message-1", 1)]).unwrap();
        assert!(timeline.messages().next().unwrap().reactions.is_empty());
    }

    fn reactor(id: &str, display_name: Option<&str>, username: Option<&str>) -> Reactor {
        Reactor {
            id: id.into(),
            username: username.map(str::to_owned),
            display_name: display_name.map(str::to_owned),
            avatar_id: None,
            avatar_asset: None,
            avatar_url: None,
        }
    }

    #[test]
    fn reactor_summary_matches_shared_wording() {
        let me = reactor("me", Some("Me Myself"), Some("me"));
        let alice = reactor("alice", Some("Alice A"), Some("alice"));
        let bob = reactor("bob", Some("Bob B"), Some("bob"));
        let carol = reactor("carol", Some("Carol C"), Some("carol"));
        let dave = reactor("dave", Some("Dave D"), Some("dave"));
        let erin = reactor("erin", Some("Erin E"), Some("erin"));
        let summary = |authors: &[Reactor], name: Option<&str>, emoji: &str| {
            reactor_summary(authors, Some("me"), name, emoji)
        };
        assert_eq!(
            summary(std::slice::from_ref(&me), Some("thumbs-up"), "👍"),
            "You reacted with :thumbs-up:"
        );
        assert_eq!(
            summary(&[bob.clone(), me.clone()], Some("thumbs-up"), "👍"),
            "You and Bob B reacted with :thumbs-up:",
            "you move to the front"
        );
        assert_eq!(
            summary(
                &[alice.clone(), bob.clone(), carol.clone()],
                Some("party-popper"),
                "🎉"
            ),
            "Alice A, Bob B and Carol C reacted with :party-popper:"
        );
        assert_eq!(
            summary(
                &[
                    alice.clone(),
                    bob.clone(),
                    me.clone(),
                    carol.clone(),
                    dave.clone()
                ],
                Some("thumbs-up"),
                "👍"
            ),
            "You, Alice A, Bob B and 2 others reacted with :thumbs-up:"
        );
        assert_eq!(
            summary(
                &[alice.clone(), bob.clone(), carol.clone(), dave],
                Some("thumbs-up"),
                "👍"
            ),
            "Alice A, Bob B, Carol C and 1 other reacted with :thumbs-up:"
        );
        assert_eq!(
            summary(&[alice.clone(), erin], None, "🫨"),
            "Alice A and Erin E reacted with 🫨",
            "unknown emoji names fall back to the glyph"
        );
        assert_eq!(
            reactor_summary(&[me, alice], None, Some("red-heart"), "❤️"),
            "Me Myself and Alice A reacted with :red-heart:",
            "signed-out readers see every name"
        );
    }

    #[test]
    fn reactor_names_fall_back_to_username_then_someone() {
        let authors = [
            reactor("one", None, Some("only_username")),
            reactor("two", Some("  "), None),
            reactor("three", None, None),
        ];
        assert_eq!(
            reactor_summary(&authors, None, Some("eyes"), "👀"),
            "only_username, Someone and Someone reacted with :eyes:"
        );
    }

    #[test]
    fn space_detail_reads_the_servers_channel_invitations() {
        let detail: SpaceDetail = serde_json::from_str(
            r#"{"space":{"id":"s","name":"Studio","ownerId":"o"},"channels":[],"members":[],
            "channelInvitations":[{"channel":{"id":"c","spaceId":"s","name":"plans","private":true,"joined":false},
            "inviter":{"username":"host","displayName":"Host"}}]}"#,
        )
        .unwrap();
        assert_eq!(detail.channel_invitations.len(), 1);
        assert_eq!(detail.channel_invitations[0].channel.name, "plans");
    }

    #[test]
    fn channel_groups_list_uncategorized_first_then_each_category() {
        let detail: SpaceDetail = serde_json::from_str(
            r#"{"space":{"id":"s","name":"Studio","ownerId":"o"},"members":[],
            "categories":[{"id":"w","name":"Work","emoji":"💼"},{"id":"e","name":"Empty"}],
            "channels":[
              {"id":"a","spaceId":"s","name":"standup","private":false,"categoryId":"w"},
              {"id":"b","spaceId":"s","name":"general","private":false},
              {"id":"c","spaceId":"s","name":"gone","private":false,"categoryId":"deleted"},
              {"id":"d","spaceId":"s","name":"unjoined","private":false,"joined":false,"categoryId":"w"}]}"#,
        )
        .unwrap();
        let names = |include_empty| {
            detail
                .channel_groups(include_empty)
                .into_iter()
                .map(|(category, channels)| {
                    (
                        category.map(ChannelCategory::title),
                        channels.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
                    )
                })
                .collect::<Vec<_>>()
        };
        // A channel whose category is gone lists with the uncategorized ones.
        assert_eq!(
            names(false),
            vec![
                (None, vec!["general", "gone"]),
                (Some("💼 Work".into()), vec!["standup"]),
            ]
        );
        assert_eq!(names(true)[2], (Some("Empty".into()), vec![]));
    }

    #[test]
    fn reactor_list_projects_known_names_onto_displayed_ids() {
        let person = |id: &str, name: Option<&str>| Reactor {
            id: id.into(),
            username: None,
            display_name: name.map(Into::into),
            avatar_id: None,
            avatar_asset: None,
            avatar_url: None,
        };
        let groups = vec![
            ReactorGroup {
                emoji: "👍".into(),
                authors: vec![person("ana", Some("Ana")), person("gone", Some("Gone"))],
                custom: None,
            },
            ReactorGroup {
                emoji: "🎉".into(),
                authors: vec![person("bo", Some("Bo"))],
                custom: None,
            },
        ];
        let reaction = |ids: &[&str]| Reaction {
            emoji: "👍".into(),
            author_ids: ids.iter().map(|id| (*id).to_owned()).collect(),
            custom: None,
        };
        // Loaded order first; another emoji names Bo; you need no name.
        let list = reactor_list(&groups, &reaction(&["me", "bo", "ana"]), Some("me")).unwrap();
        assert_eq!(
            list.iter()
                .map(|author| author.id.as_str())
                .collect::<Vec<_>>(),
            ["ana", "me", "bo"]
        );
        assert_eq!(
            list.iter().map(reactor_name).collect::<Vec<_>>(),
            ["Ana", "Someone", "Bo"]
        );
        assert_eq!(
            reactor_list(&groups, &reaction(&["ana", "new"]), Some("me")),
            None,
            "an unloaded person keeps the list unknown"
        );
        assert_eq!(
            reactor_name(&Reactor {
                id: "x".into(),
                username: Some("x_user".into()),
                display_name: Some("  ".into()),
                avatar_id: None,
                avatar_asset: None,
                avatar_url: None,
            }),
            "x_user"
        );
    }

    #[test]
    fn reactor_fallback_counts_people_from_the_snapshot() {
        let ids = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            reactor_fallback(&ids(&["me"]), Some("me"), Some("thumbs-up"), "👍"),
            "You reacted with :thumbs-up:"
        );
        assert_eq!(
            reactor_fallback(&ids(&["bob"]), Some("me"), Some("thumbs-up"), "👍"),
            "1 person reacted with :thumbs-up:"
        );
        assert_eq!(
            reactor_fallback(&ids(&["me", "a", "b"]), Some("me"), None, "🫨"),
            "3 people reacted with 🫨"
        );
        assert_eq!(
            reactor_fallback(&ids(&["me"]), None, Some("thumbs-up"), "👍"),
            "1 person reacted with :thumbs-up:"
        );
    }

    #[test]
    fn reactor_list_contract_decodes_server_json() {
        let payload = r#"{
            "messageId": "abc123",
            "reactionSeq": "12",
            "reactions": [
                {"emoji": "👍", "authors": [
                    {"id": "bob", "username": "bob", "displayName": "Bob B", "avatarId": 101},
                    {"id": "alice", "username": null, "displayName": null, "avatarId": 100}
                ]},
                {"emoji": "🎉", "authors": [{"id": "alice"}]}
            ]
        }"#;
        let list: Reactors = serde_json::from_str(payload).unwrap();
        assert_eq!(list.message_id, "abc123");
        assert_eq!(sequence(&list.reaction_seq), Ok(12));
        assert_eq!(list.reactions[0].emoji, "👍");
        assert_eq!(
            list.reactions[0].authors[0],
            reactor("bob", Some("Bob B"), Some("bob")).with_avatar(101)
        );
        assert_eq!(
            list.reactions[0].authors[1],
            reactor("alice", None, None).with_avatar(100),
            "null names stay missing"
        );
        assert_eq!(list.reactions[1].authors, [reactor("alice", None, None)]);
        assert!(
            serde_json::from_str::<Reactors>(r#"{"messageId":"m","reactions":[]}"#).is_err(),
            "a list without its revision cannot be cached"
        );
    }

    impl Reactor {
        fn with_avatar(mut self, avatar_id: i32) -> Self {
            self.avatar_id = Some(avatar_id);
            self
        }
    }

    #[test]
    fn people_decode_with_optional_avatars() {
        let people: People = serde_json::from_value(serde_json::json!({"people": [
            {"id": "user00000001", "username": "alex", "displayName": "Alex", "avatarId": 16},
            {"id": "user00000002", "username": "maya", "displayName": "Maya", "avatarId": null},
            {"id": "user00000003", "username": "sam", "displayName": "Sam"}
        ]}))
        .unwrap();
        assert_eq!(
            people.people[0],
            Person {
                admin: false,
                id: "user00000001".into(),
                username: "alex".into(),
                display_name: "Alex".into(),
                avatar_id: Some(16),
                avatar_asset: None,
                avatar_url: None,
            }
        );
        assert_eq!(people.people[1].avatar_id, None);
        assert_eq!(people.people[2].avatar_id, None);
        assert!(
            !people.people[0].admin,
            "old servers default to regular accounts"
        );
        let admin: Person = serde_json::from_value(serde_json::json!({
            "id": "admin", "username": "staff", "displayName": "Staff", "admin": true
        }))
        .unwrap();
        assert!(admin.admin);
    }

    #[test]
    fn content_mentions_are_optional_and_tolerate_unknown_entries() {
        let legacy: Content =
            serde_json::from_str(r#"{"version":1,"type":"text","text":"hi"}"#).unwrap();
        assert!(legacy.mentions.is_empty());
        let null: Content =
            serde_json::from_str(r#"{"version":1,"type":"text","text":"hi","mentions":null}"#)
                .unwrap();
        assert!(null.mentions.is_empty());
        let content: Content = serde_json::from_value(serde_json::json!({
            "version": 1, "type": "text", "text": "hey @alice and @everyone",
            "mentions": [
                {"type": "user", "id": "user00000001", "username": "alice"},
                {"type": "everyone"},
                {"type": "role", "id": 7, "color": "red"},
                {"type": "channel", "id": "chan00000001"},
                "malformed"
            ]
        }))
        .unwrap();
        assert_eq!(
            content.mentions,
            [
                Mention {
                    kind: "user".into(),
                    id: Some("user00000001".into()),
                    username: Some("alice".into()),
                    color: None,
                },
                Mention {
                    kind: "everyone".into(),
                    id: None,
                    username: None,
                    color: None,
                },
                Mention {
                    kind: "channel".into(),
                    id: Some("chan00000001".into()),
                    username: None,
                    color: None,
                },
            ]
        );
        let message: Message = serde_json::from_value(serde_json::json!({
            "id": "m", "channelId": "c", "seq": "1", "createdAt": "2026-01-01T00:00:00Z",
            "clientMessageId": "client",
            "author": {"id": "a", "name": "A", "isGuest": false},
            "content": {"version": 1, "type": "text", "text": "@here", "mentions": {"type": "here"}}
        }))
        .unwrap();
        assert!(message.validate().is_ok());
        assert!(message.content.mentions.is_empty());
        assert_eq!(
            serde_json::to_value(&legacy).unwrap(),
            serde_json::json!({"version": 1, "type": "text", "text": "hi"})
        );
    }

    #[test]
    fn direct_conversation_contract_uses_string_sequences_and_camel_case_peer() {
        let payload = r#"{"conversations":[{"id":"dm0000000001","peer":{"id":"peer","username":"fixture_alex","displayName":"TEST FIXTURE Alex"},"lastSeq":"12","readSeq":"9"}]}"#;
        let parsed: DirectConversations = serde_json::from_str(payload).unwrap();
        let direct = &parsed.conversations[0];
        assert_eq!(direct.id, "dm0000000001");
        assert_eq!(
            direct.peer.as_ref().unwrap().display_name,
            "TEST FIXTURE Alex"
        );
        assert_eq!(sequence(&direct.last_seq), Ok(12));
        assert_eq!(sequence(&direct.read_seq), Ok(9));
        assert_eq!(direct.unread_count, None, "old servers omit the count");
        for count in [0, 7, 120] {
            let mut payload: serde_json::Value = serde_json::from_str(payload).unwrap();
            payload["conversations"][0]["unreadCount"] = count.into();
            let parsed: DirectConversations = serde_json::from_value(payload).unwrap();
            assert_eq!(parsed.conversations[0].clone().unread_count, Some(count));
        }
        assert_eq!(
            direct.status,
            DirectStatus::Accepted,
            "old servers omit status"
        );
        assert!(!direct.blocked, "old servers omit blocked");
        assert!(!direct.peer.as_ref().unwrap().team, "old servers omit team");
        assert!(
            !direct.peer.as_ref().unwrap().admin,
            "old servers omit admin"
        );
        let caper: DirectConversations = serde_json::from_value(serde_json::json!({
            "conversations": [{"id": "dm0000000009", "lastSeq": "0", "readSeq": "0",
                "status": "accepted",
                "peer": {"id": "team", "username": "caper", "displayName": "Caper", "team": true, "admin": true}}]
        }))
        .unwrap();
        assert!(caper.conversations[0].peer.as_ref().unwrap().team);
        assert!(caper.conversations[0].peer.as_ref().unwrap().admin);
        assert_eq!(direct.peer.as_ref().unwrap().avatar_id, None);
    }

    #[test]
    fn request_status_blocks_and_privacy_decode() {
        let parsed: DirectConversations = serde_json::from_value(serde_json::json!({
            "conversations": [
                {"id": "a", "peer": {"id": "p1", "username": "jordan", "displayName": "Jordan", "avatarId": 412},
                 "lastSeq": "1", "readSeq": "0", "status": "incoming", "blocked": false},
                {"id": "b", "peer": {"id": "p2", "username": "sam", "displayName": "Sam", "avatarId": null},
                 "lastSeq": "0", "readSeq": "0", "status": "outgoing", "blocked": true},
                {"id": "c", "peer": {"id": "p3", "username": "alex", "displayName": "Alex"},
                 "lastSeq": "0", "readSeq": "0", "status": null},
                {"id": "d", "peer": {"id": "p4", "username": "kim", "displayName": "Kim"},
                 "lastSeq": "0", "readSeq": "0", "status": "archived"}
            ]
        }))
        .unwrap();
        let statuses: Vec<_> = parsed
            .conversations
            .iter()
            .map(|direct| (direct.status, direct.blocked))
            .collect();
        assert_eq!(
            statuses,
            [
                (DirectStatus::Incoming, false),
                (DirectStatus::Outgoing, true),
                (DirectStatus::Accepted, false),
                (DirectStatus::Accepted, false),
            ]
        );
        assert_eq!(
            parsed.conversations[0].peer.as_ref().unwrap().avatar_id,
            Some(412)
        );
        let blocks: Blocks = serde_json::from_value(serde_json::json!({"blocks": [
            {"id": "member000001", "username": "maya", "displayName": "Maya", "avatarId": null}
        ]}))
        .unwrap();
        assert_eq!(blocks.blocks[0].username, "maya");
        let privacy: Privacy =
            serde_json::from_value(serde_json::json!({"directMessages": "spaces"})).unwrap();
        assert_eq!(privacy.direct_messages, "spaces");
        assert_eq!(
            serde_json::to_value(&privacy).unwrap(),
            serde_json::json!({"directMessages": "spaces"})
        );
    }

    fn file(id: &str, status: &str) -> serde_json::Value {
        serde_json::json!({"id": id, "kind": "image", "contentType": "image/avif", "name": "a.avif",
            "size": 5, "status": status})
    }

    fn attachment_update(message_id: &str, seq: u64, status: &str) -> AttachmentUpdate {
        serde_json::from_value(serde_json::json!({
            "type": "message.attachments", "schemaVersion": 1, "channelId": "channel",
            "seq": seq.to_string(), "messageId": message_id,
            "attachments": [file("img", status), {"bad": true}]
        }))
        .unwrap()
    }

    fn with_files(id: &str, seq: u64, status: &str, attachments_seq: Option<&str>) -> Message {
        let mut message = message(id, seq);
        message.content.attachments = vec![Attachment::parse(&file("img", status)).unwrap()];
        message.attachments_seq = attachments_seq.map(str::to_owned);
        message
    }

    fn status_of(timeline: &Timeline, id: &str) -> AttachmentStatus {
        timeline
            .messages()
            .find(|message| message.id == id)
            .unwrap()
            .content
            .attachments[0]
            .status
    }

    #[test]
    fn attachment_status_and_animation_parse_with_ready_default() {
        let parse = |value| Attachment::parse(&value).unwrap();
        assert_eq!(
            parse(file("a", "processing")).status,
            AttachmentStatus::Processing
        );
        assert_eq!(parse(file("a", "failed")).status, AttachmentStatus::Failed);
        assert_eq!(parse(file("a", "ready")).status, AttachmentStatus::Ready);
        assert_eq!(parse(file("a", "future")).status, AttachmentStatus::Ready);
        let mut legacy = file("a", "");
        legacy.as_object_mut().unwrap().remove("status");
        let legacy = parse(legacy);
        assert_eq!(legacy.status, AttachmentStatus::Ready);
        assert!(!legacy.animated);
        assert!(!legacy.spoiler);
        assert!(
            serde_json::to_value(&legacy)
                .unwrap()
                .get("spoiler")
                .is_none()
        );
        let mut spoiler = file("a", "ready");
        spoiler["spoiler"] = serde_json::json!(true);
        let spoiler = parse(spoiler);
        assert!(spoiler.spoiler);
        assert_eq!(serde_json::to_value(spoiler).unwrap()["spoiler"], true);
        let mut gif = file("a", "ready");
        gif["animated"] = serde_json::json!(true);
        assert!(parse(gif).animated);
        let encoded = serde_json::to_value(parse(file("a", "processing"))).unwrap();
        assert_eq!(encoded["status"], "processing");
        assert!(
            serde_json::to_value(&legacy)
                .unwrap()
                .get("status")
                .is_none()
        );
    }

    #[test]
    fn attachment_updates_are_sequenced_like_reactions() {
        let mut timeline = Timeline::default();
        timeline
            .reset(vec![with_files("one", 1, "processing", None)], "1")
            .unwrap();
        let update = attachment_update("one", 2, "ready");
        assert_eq!(update.attachments.len(), 1, "malformed entries are skipped");
        assert_eq!(timeline.apply_attachments(update), Ok(Apply::Applied));
        assert_eq!(timeline.cursor(), "2");
        assert_eq!(status_of(&timeline, "one"), AttachmentStatus::Ready);
        // A replayed older update is a duplicate and changes nothing.
        assert_eq!(
            timeline.apply_attachments(attachment_update("one", 2, "processing")),
            Ok(Apply::Duplicate)
        );
        assert_eq!(status_of(&timeline, "one"), AttachmentStatus::Ready);
        assert_eq!(
            timeline.apply_attachments(attachment_update("one", 9, "failed")),
            Ok(Apply::Resync)
        );
        let mut wrong = attachment_update("one", 3, "ready");
        wrong.kind = "message.reactions".into();
        assert!(timeline.apply_attachments(wrong).is_err());
    }

    fn call_record(id: &str, seq: u64, ended_at: Option<&str>, answered: bool) -> Message {
        let mut record = message(id, seq);
        record.reactions = vec![Reaction {
            emoji: "👍".into(),
            author_ids: vec!["author".into()],
            custom: None,
        }];
        record.reaction_seq = Some(seq.to_string());
        record.call = Some(CallRecord {
            ended_at: ended_at.map(Into::into),
            answered,
        });
        record
    }

    fn call_update(id: &str, seq: u64) -> CallUpdate {
        serde_json::from_value(serde_json::json!({
            "type":"message.call", "schemaVersion":1, "channelId":"channel",
            "seq":seq.to_string(), "messageId":id,
            "call":{"endedAt":"2026-01-01T00:20:00Z", "answered":true}
        }))
        .unwrap()
    }

    fn call_of(timeline: &Timeline, id: &str) -> Option<CallRecord> {
        timeline
            .messages()
            .find(|message| message.id == id)
            .unwrap()
            .call
            .clone()
    }

    #[test]
    fn call_records_parse_and_omit_call_on_other_messages() {
        let record: Message = serde_json::from_value(serde_json::json!({
            "id":"one", "channelId":"dm", "seq":"1", "createdAt":"2026-11-30T21:22:00+00:00",
            "clientMessageId":"c", "author":{"id":"a", "name":"A", "isGuest":false},
            "content":{"version":1,"type":"text","text":"started a call."},
            "call":{"endedAt":null, "answered":false}
        }))
        .unwrap();
        assert_eq!(
            record.call,
            Some(CallRecord {
                ended_at: None,
                answered: false
            })
        );
        let plain = message("two", 2);
        assert!(plain.call.is_none());
        assert!(serde_json::to_value(&plain).unwrap().get("call").is_none());
    }

    #[test]
    fn call_updates_replace_only_the_call_and_are_sequenced_like_reactions() {
        let mut timeline = Timeline::default();
        timeline
            .reset(vec![call_record("one", 1, None, false)], "1")
            .unwrap();
        assert_eq!(
            timeline.apply_call(call_update("one", 2)),
            Ok(Apply::Applied)
        );
        assert_eq!(timeline.cursor(), "2");
        let loaded = timeline.messages().next().unwrap();
        assert_eq!(
            loaded.call,
            Some(CallRecord {
                ended_at: Some("2026-01-01T00:20:00Z".into()),
                answered: true
            })
        );
        assert_eq!(loaded.reactions.len(), 1, "reactions stay");
        assert_eq!(loaded.content.text, "one");
        assert_eq!(
            timeline.apply_call(call_update("one", 2)),
            Ok(Apply::Duplicate)
        );
        // A record that is not loaded is ignored, but the cursor moves.
        assert_eq!(
            timeline.apply_call(call_update("unloaded", 3)),
            Ok(Apply::Applied)
        );
        assert_eq!(timeline.cursor(), "3");
        assert_eq!(
            timeline.apply_call(call_update("one", 9)),
            Ok(Apply::Resync)
        );
        let mut wrong = call_update("one", 4);
        wrong.kind = "message.reactions".into();
        assert!(timeline.apply_call(wrong).is_err());
        let mut elsewhere = call_update("one", 4);
        elsewhere.channel_id = "other".into();
        assert!(timeline.apply_call(elsewhere).is_err());
    }

    #[test]
    fn an_ended_call_wins_over_an_older_open_copy() {
        let ended = Some("2026-01-01T00:20:00Z");
        let mut timeline = Timeline::default();
        timeline
            .reset(vec![call_record("one", 1, ended, true)], "1")
            .unwrap();
        timeline
            .prepend(vec![call_record("one", 1, None, false)])
            .unwrap();
        assert_eq!(
            call_of(&timeline, "one").unwrap().ended_at.as_deref(),
            ended
        );
        // A refetched ended copy replaces an open one.
        let mut timeline = Timeline::default();
        timeline
            .reset(vec![call_record("one", 1, None, false)], "1")
            .unwrap();
        timeline
            .prepend(vec![call_record("one", 1, ended, false)])
            .unwrap();
        assert_eq!(
            call_of(&timeline, "one"),
            Some(CallRecord {
                ended_at: ended.map(Into::into),
                answered: false
            })
        );
    }

    #[test]
    fn stale_snapshots_and_replays_never_regress_ready_files() {
        let mut timeline = Timeline::default();
        timeline
            .reset(vec![with_files("one", 1, "ready", Some("7"))], "7")
            .unwrap();
        // An older history page or replayed message.created stays ready.
        timeline
            .prepend(vec![with_files("one", 1, "processing", None)])
            .unwrap();
        assert_eq!(status_of(&timeline, "one"), AttachmentStatus::Ready);
        timeline
            .prepend(vec![with_files("one", 1, "processing", Some("5"))])
            .unwrap();
        assert_eq!(status_of(&timeline, "one"), AttachmentStatus::Ready);
        // A newer snapshot wins.
        timeline
            .prepend(vec![with_files("one", 1, "failed", Some("8"))])
            .unwrap();
        assert_eq!(status_of(&timeline, "one"), AttachmentStatus::Failed);
    }

    #[test]
    fn attachment_update_before_its_message_is_overlaid() {
        let mut timeline = Timeline::default();
        timeline.reset(vec![message("newer", 10)], "10").unwrap();
        assert_eq!(
            timeline.apply_attachments(attachment_update("older", 11, "ready")),
            Ok(Apply::Applied)
        );
        timeline
            .prepend(vec![with_files("older", 1, "processing", None)])
            .unwrap();
        assert_eq!(status_of(&timeline, "older"), AttachmentStatus::Ready);
        let older = timeline
            .messages()
            .find(|message| message.id == "older")
            .unwrap();
        assert_eq!(older.attachments_seq.as_deref(), Some("11"));
    }

    #[test]
    fn edits_and_pins_keep_newer_files() {
        let mut timeline = Timeline::default();
        let processing = with_files("one", 1, "processing", None);
        timeline.reset(vec![processing.clone()], "1").unwrap();
        timeline.reset_pins(Vec::new()).unwrap();
        assert_eq!(
            timeline.apply_pin(pin_update(processing.clone(), 2, true)),
            Ok(Apply::Applied)
        );
        assert_eq!(
            timeline.apply_attachments(attachment_update("one", 3, "ready")),
            Ok(Apply::Applied)
        );
        let pinned_status = |timeline: &Timeline| {
            timeline
                .pinned_messages()
                .next()
                .unwrap()
                .content
                .attachments[0]
                .status
        };
        assert_eq!(pinned_status(&timeline), AttachmentStatus::Ready);
        // The edit snapshot was captured while the file was processing.
        assert_eq!(
            timeline.apply_edit(edit_update(processing, 4, 2)),
            Ok(Apply::Applied)
        );
        let edited = timeline.messages().next().unwrap();
        assert_eq!(edited.content.text, "corrected");
        assert_eq!(edited.attachments_seq.as_deref(), Some("3"));
        assert_eq!(status_of(&timeline, "one"), AttachmentStatus::Ready);
        assert_eq!(pinned_status(&timeline), AttachmentStatus::Ready);
    }

    /// The API's tombstone: empty text, no files, the bumped revision and the
    /// deletion's sequence as edit and attachments sequence.
    fn tombstone(mut message: Message, seq: u64, revision: u32) -> EditUpdate {
        message.content.text.clear();
        message.content.attachments.clear();
        message.content.mentions.clear();
        message.revision = revision;
        message.edited_at = Some("2026-10-18T00:00:00Z".into());
        message.edit_seq = Some(seq.to_string());
        message.attachments_seq = Some(seq.to_string());
        message.deleted_at = Some("2026-10-18T00:00:00Z".into());
        EditUpdate {
            kind: "message.edited".into(),
            schema_version: 1,
            channel_id: message.channel_id.clone(),
            seq: seq.to_string(),
            message,
        }
    }

    #[test]
    fn deletion_fields_parse_and_absent_means_not_deleted() {
        let value = serde_json::to_value(message("one", 3)).unwrap();
        assert!(value.get("deletedAt").is_none());
        let plain: Message = serde_json::from_value(value.clone()).unwrap();
        assert!(!plain.is_deleted());
        let mut deleted = value;
        deleted["revision"] = 2.into();
        deleted["editedAt"] = "2026-10-18T00:00:00Z".into();
        deleted["editSeq"] = "4".into();
        deleted["attachmentsSeq"] = "4".into();
        deleted["deletedAt"] = "2026-10-18T00:00:00Z".into();
        deleted["content"]["text"] = "".into();
        deleted["replyTo"] = serde_json::json!({
            "id":"quoted", "author":{"id":"author","name":"A","isGuest":false},
            "text":"", "hasAttachments":false, "deleted":true
        });
        let deleted: Message = serde_json::from_value(deleted).unwrap();
        assert!(deleted.is_deleted());
        assert!(deleted.reply_to.as_ref().unwrap().deleted);
        assert!(deleted.validate().is_ok());
        let mut invalid = deleted.clone();
        invalid.deleted_at = Some("yesterday".into());
        assert!(invalid.validate().is_err());
        let reply: MessageReply = serde_json::from_value(serde_json::json!({
            "id":"quoted", "author":{"id":"author","name":"A","isGuest":false},
            "text":"kept", "hasAttachments":false
        }))
        .unwrap();
        assert!(!reply.deleted, "replyTo.deleted defaults to false");
        assert!(reply.attachments.is_empty());
        assert!(reply.mentions.is_empty(), "replyTo.mentions is optional");
        let mentioning: MessageReply = serde_json::from_value(serde_json::json!({
            "id":"quoted", "author":{"id":"author","name":"A","isGuest":false},
            "text":"@alice and @nobody", "hasAttachments":false,
            "mentions":[{"type":"user","id":"u1","username":"alice"}]
        }))
        .unwrap();
        let pills: Vec<_> = crate::mentions::highlights(&mentioning.text, &mentioning.mentions)
            .into_iter()
            .map(|(range, _)| &mentioning.text[range])
            .collect();
        assert_eq!(pills, ["@alice"], "@nobody was not resolved");
        assert!(
            serde_json::to_value(&reply)
                .unwrap()
                .get("deleted")
                .is_none()
        );
        assert!(MessageReply::from_message(&deleted).deleted);
    }

    #[test]
    fn reply_previews_conceal_sensitive_media_and_never_load_video_originals() {
        let mut attachment = Attachment::parse(&serde_json::json!({
            "id":"file", "kind":"image", "contentType":"image/png",
            "name":"photo.png", "size":100, "url":"https://example.com/original",
            "previewUrl":"https://example.com/preview"
        }))
        .unwrap();
        assert_eq!(
            attachment.reply_preview_source(),
            attachment.preview_url.as_deref()
        );
        attachment.spoiler = true;
        assert_eq!(attachment.reply_preview_source(), None);
        attachment.spoiler = false;
        attachment.unavailable = true;
        assert_eq!(attachment.reply_preview_source(), None);
        attachment.unavailable = false;
        attachment.status = AttachmentStatus::Failed;
        assert_eq!(attachment.reply_preview_source(), None);
        attachment.status = AttachmentStatus::Processing;
        assert_eq!(attachment.reply_preview_source(), None);
        attachment.status = AttachmentStatus::Ready;
        attachment.preview_url = None;
        assert_eq!(attachment.reply_preview_source(), attachment.url.as_deref());
        attachment.kind = AttachmentKind::Video;
        assert_eq!(attachment.reply_preview_source(), None);
        attachment.kind = AttachmentKind::Image;
        attachment.animated = true;
        assert_eq!(attachment.reply_preview_source(), None);
    }

    #[test]
    fn deleting_replies_lowers_the_parents_summary_and_the_last_one_removes_it() {
        let summary = |count: u64, seq: u64| {
            Some(ThreadSummary {
                reply_count: count,
                participants: vec![message("root", 1).author],
                seq: seq.to_string(),
            })
        };
        let mut parent = message("root", 1);
        parent.thread = summary(2, 5);
        let mut reply = message("reply", 5);
        reply.thread_root_id = Some("root".into());
        reply.thread = summary(2, 5);
        let deleted = |seq: u64, thread: Option<ThreadSummary>| {
            let mut update = tombstone(reply.clone(), seq, 2);
            update.message.thread = thread;
            update
        };
        let count = |timeline: &Timeline| {
            let root = timeline.messages().find(|message| message.id == "root");
            root.and_then(|root| root.thread.as_ref().map(|thread| thread.reply_count))
        };
        let mut timeline = Timeline::default();
        timeline
            .reset(vec![parent.clone(), reply.clone()], "5")
            .unwrap();
        // Another reply remains: the tombstone carries the lowered summary to the parent.
        assert_eq!(
            timeline.apply_edit(deleted(6, summary(1, 6))),
            Ok(Apply::Applied)
        );
        assert_eq!(count(&timeline), Some(1));
        // The last reply's tombstone carries none, which clears the parent.
        assert_eq!(timeline.apply_edit(deleted(7, None)), Ok(Apply::Applied));
        assert_eq!(count(&timeline), None);
        // Older copies of the parent and the reply cannot bring it back.
        timeline
            .prepend(vec![parent.clone(), reply.clone()])
            .unwrap();
        assert_eq!(count(&timeline), None);
        assert!(timeline.messages().all(|message| message.thread.is_none()));
        // A later reply starts the count again.
        let mut next = message("next", 8);
        next.thread_root_id = Some("root".into());
        next.thread = summary(1, 8);
        assert_eq!(timeline.apply(next), Ok(Apply::Applied));
        assert_eq!(count(&timeline), Some(1));
        // A page read after the deletion clears it too, whatever order its rows come in.
        for rows in [
            vec![deleted(7, None).message, parent.clone()],
            vec![parent.clone(), deleted(7, None).message],
        ] {
            timeline.reset(rows, "7").unwrap();
            assert_eq!(count(&timeline), None);
        }
    }

    #[test]
    fn tombstone_edit_replaces_text_drops_files_and_reaches_pins() {
        let mut timeline = Timeline::default();
        let ready = with_files("one", 1, "ready", Some("2"));
        timeline.reset(vec![ready.clone()], "2").unwrap();
        timeline.reset_pins(Vec::new()).unwrap();
        assert_eq!(
            timeline.apply_pin(pin_update(ready.clone(), 3, true)),
            Ok(Apply::Applied)
        );
        assert_eq!(
            timeline.apply_edit(tombstone(ready.clone(), 4, 2)),
            Ok(Apply::Applied)
        );
        for message in [
            timeline.messages().next().unwrap(),
            timeline.pinned_messages().next().unwrap(),
        ] {
            assert!(message.is_deleted());
            assert!(message.content.text.is_empty());
            assert!(message.content.attachments.is_empty());
            assert_eq!(message.attachments_seq.as_deref(), Some("4"));
            assert_eq!(message.revision, 2);
        }
        assert_eq!(timeline.cursor(), "4");
        // A stale history page cannot bring the text back.
        timeline.prepend(vec![ready]).unwrap();
        assert!(timeline.messages().next().unwrap().is_deleted());
    }

    #[test]
    fn delete_acknowledgement_is_cursor_neutral_and_idempotent() {
        let original = message("one", 1);
        let mut timeline = Timeline::default();
        timeline.reset(vec![original.clone()], "1").unwrap();
        let deleted = tombstone(original, 2, 2).message;
        timeline.merge_edit_ack(deleted.clone()).unwrap();
        timeline.merge_edit_ack(deleted).unwrap();
        let loaded = timeline.messages().next().unwrap();
        assert!(loaded.is_deleted());
        assert_eq!(loaded.content.text, "");
        assert_eq!(timeline.cursor(), "1");
    }

    #[test]
    fn deleting_source_scrubs_loaded_reply_attachments() {
        let original = with_files("one", 1, "ready", Some("2"));
        let mut quoted = message("two", 3);
        quoted.reply_to = Some(MessageReply::from_message(&original));
        let reference = quoted.reply_to.as_ref().unwrap();
        assert_eq!(reference.attachments, original.content.attachments);
        let decoded: MessageReply =
            serde_json::from_value(serde_json::to_value(reference).unwrap()).unwrap();
        assert_eq!(decoded.attachments, reference.attachments);
        let mut timeline = Timeline::default();
        timeline.reset(vec![original.clone(), quoted], "3").unwrap();
        timeline.apply_edit(tombstone(original, 4, 2)).unwrap();
        let reply = timeline
            .messages()
            .find(|item| item.id == "two")
            .unwrap()
            .reply_to
            .as_ref()
            .unwrap();
        assert!(reply.deleted);
        assert!(reply.attachments.is_empty());
        assert!(!reply.has_attachments);
        assert!(reply.text.is_empty());
    }

    fn card(url: &str) -> Embed {
        Embed::parse(&serde_json::json!({"version":1,"url":url,
            "site":{"name":"X","domain":"x.com"},"blocks":[{"type":"text","text":"card"}]}))
        .unwrap()
    }

    fn embeds_update(id: &str, revision: u64, urls: &[&str]) -> EmbedsUpdate {
        EmbedsUpdate::parse(&serde_json::json!({
            "type":"message.embeds","schemaVersion":1,"channelId":"channel","messageId":id,
            "revision":revision,"embeds":urls.iter().map(|url| serde_json::to_value(card(url)).unwrap()).collect::<Vec<_>>()
        }))
        .unwrap()
    }

    #[test]
    fn embeds_events_parse_like_web_and_reject_bad_envelopes() {
        let update = embeds_update("one", 3, &["https://x.com/a"]);
        assert_eq!((update.revision, update.embeds.len()), (3, 1));
        let valid = serde_json::json!({"type":"message.embeds","schemaVersion":1,
            "channelId":"channel","messageId":"one","revision":1,"embeds":[]});
        assert!(EmbedsUpdate::parse(&valid).is_some());
        for (field, value) in [
            ("type", serde_json::json!("message.edited")),
            ("schemaVersion", serde_json::json!(2)),
            ("revision", serde_json::json!(0)),
            ("revision", serde_json::json!(1.5)),
            ("revision", serde_json::json!("1")),
            ("messageId", serde_json::json!(4)),
            ("embeds", serde_json::json!({})),
        ] {
            let mut event = valid.clone();
            event[field] = value;
            assert!(EmbedsUpdate::parse(&event).is_none(), "{field}");
        }
    }

    #[test]
    fn embeds_apply_only_to_their_revision_and_never_to_deleted_messages() {
        let mut timeline = Timeline::default();
        timeline.reset(vec![message("one", 1)], "1").unwrap();
        assert!(!timeline.apply_embeds(embeds_update("one", 2, &["https://x.com/a"])));
        assert!(
            timeline
                .messages()
                .next()
                .unwrap()
                .content
                .embeds
                .is_empty()
        );
        assert!(timeline.apply_embeds(embeds_update("one", 1, &["https://x.com/a"])));
        assert_eq!(
            timeline.messages().next().unwrap().content.embeds,
            [card("https://x.com/a")]
        );
        assert!(
            !timeline.apply_embeds(embeds_update("one", 1, &["https://x.com/a"])),
            "unchanged"
        );
        // An empty list for the same revision removes them.
        assert!(timeline.apply_embeds(embeds_update("one", 1, &[])));
        assert!(
            timeline
                .messages()
                .next()
                .unwrap()
                .content
                .embeds
                .is_empty()
        );
        // Another channel's event never touches the row.
        let mut foreign = embeds_update("one", 1, &["https://x.com/a"]);
        foreign.channel_id = "elsewhere".into();
        assert!(!timeline.apply_embeds(foreign));
        assert_eq!(
            timeline.apply_edit(tombstone(message("one", 1), 2, 2)),
            Ok(Apply::Applied)
        );
        assert!(!timeline.apply_embeds(embeds_update("one", 2, &["https://x.com/a"])));
        assert!(
            timeline
                .messages()
                .next()
                .unwrap()
                .content
                .embeds
                .is_empty()
        );
    }

    #[test]
    fn embeds_reach_edits_and_pinned_copies() {
        let mut timeline = Timeline::default();
        let original = message("one", 1);
        timeline.reset(vec![original.clone()], "1").unwrap();
        timeline.reset_pins(Vec::new()).unwrap();
        assert_eq!(
            timeline.apply_pin(pin_update(original.clone(), 2, true)),
            Ok(Apply::Applied)
        );
        assert_eq!(
            timeline.apply_edit(edit_update(original, 3, 2)),
            Ok(Apply::Applied)
        );
        assert!(timeline.apply_embeds(embeds_update("one", 2, &["https://x.com/b"])));
        for message in [
            timeline.messages().next().unwrap(),
            timeline.pinned_messages().next().unwrap(),
        ] {
            assert_eq!(message.revision, 2);
            assert_eq!(message.content.embeds, [card("https://x.com/b")]);
        }
    }

    #[test]
    fn embeds_for_unloaded_messages_wait_boundedly_and_refetches_fill_in_cards() {
        let mut timeline = Timeline::default();
        timeline.reset(vec![message("one", 1)], "1").unwrap();
        assert!(!timeline.apply_embeds(embeds_update("two", 1, &["https://x.com/two"])));
        assert_eq!(timeline.apply(message("two", 2)), Ok(Apply::Applied));
        let two = timeline.messages().last().unwrap();
        assert_eq!(
            two.content.embeds,
            [card("https://x.com/two")],
            "taken on arrival"
        );
        // A replay of the same revision read before the cards keeps them.
        assert_eq!(timeline.apply(message("two", 2)), Ok(Apply::Duplicate));
        assert_eq!(timeline.messages().last().unwrap().content.embeds.len(), 1);
        // A refetch that carries cards the row lacked fills them in.
        let mut stored = message("one", 1);
        stored.content.embeds = vec![card("https://x.com/one")];
        timeline.prepend(vec![stored]).unwrap();
        assert_eq!(timeline.messages().next().unwrap().content.embeds.len(), 1);
        // Waiting updates are bounded; the oldest give way.
        for index in 0..MAX_UNSEEN_EMBEDS + 1 {
            timeline.apply_embeds(embeds_update(
                &format!("later{index}"),
                1,
                &["https://x.com/l"],
            ));
        }
        assert_eq!(timeline.unseen_embeds.len(), MAX_UNSEEN_EMBEDS);
        assert_eq!(timeline.unseen_embeds[0].message_id, "later1");
        let mut late = message("later0", 3);
        late.seq = "3".into();
        timeline.prepend(vec![late]).unwrap();
        assert!(
            timeline
                .messages()
                .find(|message| message.id == "later0")
                .unwrap()
                .content
                .embeds
                .is_empty(),
            "the evicted update is gone"
        );
        timeline.reset(Vec::new(), "1").unwrap();
        assert!(timeline.unseen_embeds.is_empty());
    }

    #[test]
    fn space_permissions_roles_and_fallbacks() {
        use crate::permissions::{
            ALL, EVERYONE_DEFAULT, MANAGE_MESSAGES, MANAGE_ROLES, MANAGE_SPACE, SEND_MESSAGES,
        };
        let mut detail: SpaceDetail = serde_json::from_value(serde_json::json!({
            "space": {"id": "s", "name": "Studio", "ownerId": "owner",
                      "permissions": (MANAGE_ROLES | 1).to_string()},
            "channels": [
                {"id": "a", "spaceId": "s", "name": "news", "private": false,
                 "permissions": "1"},
                {"id": "b", "spaceId": "s", "name": "chat", "private": false}
            ],
            "members": [
                {"id": "me", "username": "me", "displayName": "Me", "owner": false,
                 "roleIds": ["mod"]},
                {"id": "kim", "username": "kim", "displayName": "Kim", "owner": false,
                 "roleIds": ["mod", "admin"]},
                {"id": "owner", "username": "o", "displayName": "O", "owner": true}
            ],
            "roles": [
                {"id": "admin", "name": "Admin", "color": null, "position": 2,
                 "permissions": "134087679", "everyone": false},
                {"id": "mod", "name": "Moderator", "color": 5_142_581, "position": 1,
                 "permissions": "23068768", "everyone": false},
                {"id": "all", "name": "@everyone", "color": null, "position": 0,
                 "permissions": EVERYONE_DEFAULT.to_string(), "everyone": true}
            ]
        }))
        .unwrap();
        let me = Some("me");
        assert!(detail.can(me, MANAGE_ROLES));
        assert!(!detail.can(me, MANAGE_SPACE));
        assert!(!detail.can_in("a", me, SEND_MESSAGES), "read-only channel");
        assert!(
            detail.can_in("b", me, SEND_MESSAGES),
            "no bits yet: the default"
        );
        assert!(!detail.can_in("b", me, MANAGE_MESSAGES));
        assert_eq!(detail.channel_bits("b", Some("owner")), ALL);
        // The highest colored role colors the name.
        let kim = detail.members[1].clone();
        assert_eq!(
            detail
                .member_roles(&kim)
                .iter()
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>(),
            ["admin", "mod"]
        );
        assert_eq!(detail.member_color(&kim), Some(5_142_581));
        assert_eq!(detail.member_color(&detail.members[2]), None);
        let role_colors = detail.role_colors();
        assert_eq!(role_colors.color(&kim), Some(5_142_581));
        assert_eq!(role_colors.color(&detail.members[2]), None);
        let member_colors = detail.member_colors();
        assert_eq!(member_colors.get(kim.id.as_str()), Some(&5_142_581));
        assert_eq!(member_colors.get(detail.members[2].id.as_str()), None);
        // Rank and what it can change.
        let rank = detail.rank(me, []);
        assert_eq!(rank, 1);
        assert_eq!(detail.rank(Some("owner"), []), i64::MAX);
        let editable: Vec<&str> = detail
            .roles
            .iter()
            .filter(|role| detail.can_edit_role(role, me, rank))
            .map(|role| role.id.as_str())
            .collect();
        assert_eq!(editable, ["all"], "only @everyone is below a moderator");
        assert!(detail.assignable_roles(me, rank).is_empty());
        assert_eq!(detail.assignable_roles(Some("owner"), i64::MAX).len(), 2);
        // A reload without bits keeps the ones held.
        let previous = detail.clone();
        detail.space.permissions = None;
        detail.channels[0].permissions = None;
        detail.keep_permissions(&previous);
        assert_eq!(detail, previous);
        // Without bits at all: owner holds everything, others the default.
        detail.space.permissions = None;
        assert_eq!(detail.space.bits(Some("owner")), ALL);
        assert_eq!(detail.space.bits(me), EVERYONE_DEFAULT);
        detail.space.demo = true;
        assert!(
            !detail.can(Some("owner"), MANAGE_SPACE),
            "demo grants nothing"
        );
        // Overwrites: @everyone first (made up when missing), roles by rank,
        // then members.
        let overwrites: Overwrites = serde_json::from_value(serde_json::json!({"overwrites": [
            {"type": "member", "id": "kim", "allow": "2", "deny": "0", "name": "Kim"},
            {"type": "role", "id": "mod", "allow": "2", "deny": "0", "name": "Moderator"},
            {"type": "role", "id": "admin", "allow": "32", "deny": "0", "name": "Admin"}
        ]}))
        .unwrap();
        let ordered = previous.ordered_overwrites(&overwrites.overwrites);
        assert_eq!(
            ordered
                .iter()
                .map(|o| (o.kind, o.id.as_str()))
                .collect::<Vec<_>>(),
            [
                (OverwriteKind::Role, "all"),
                (OverwriteKind::Role, "admin"),
                (OverwriteKind::Role, "mod"),
                (OverwriteKind::Member, "kim"),
            ]
        );
        assert!(ordered[0].is_empty());
        assert_eq!(ordered[0].name, "@everyone");
    }

    #[test]
    fn audit_pages_parse() {
        let page: AuditPage = serde_json::from_value(serde_json::json!({
            "entries": [{"id": "9", "action": "member.roles",
                "actor": {"id": "u", "username": "alice", "displayName": "Alice"},
                "targetId": "kim", "targetName": "Kim",
                "changes": [{"key": "roleIds", "old": [], "new": ["Moderator"]}],
                "createdAt": "2026-11-30T12:00:00Z"}],
            "next": "9"
        }))
        .unwrap();
        assert_eq!(page.next.as_deref(), Some("9"));
        assert_eq!(
            crate::permissions::audit_sentence(&page.entries[0]),
            "Alice changed roles for Kim"
        );
        assert_eq!(
            crate::permissions::change_line(&page.entries[0].changes[0]),
            "Roles: none → Moderator"
        );
    }
}
