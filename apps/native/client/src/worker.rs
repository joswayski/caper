use crate::Host;
use crate::api::Api;
use crate::gateway::{self, GatewayEvent};
use crate::invites::{InviteLink, InvitePreview, JoinedInvite};
use crate::model::{
    Account, BlockedAccount, Channel, ChatSession, DirectConversation, History, Member, Message,
    NotificationSettings, Person, Space, SpaceDetail, Spaces, TypingStatus,
};
use crate::notifications::{Change, Saved, Scope};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{
    Arc, Condvar, Mutex,
    mpsc::{self, Receiver, Sender},
};
use std::thread;
use std::time::{Duration, Instant};

pub enum Command {
    /// The quick switcher opened: other spaces' channels, as on web. One
    /// `SwitcherSpace` per space that loads; failures are skipped.
    LoadSwitcherSpaces {
        epoch: u64,
        token: String,
        spaces: Vec<String>,
    },
    LoadActivity {
        epoch: u64,
        request: u64,
        token: String,
        filter: crate::activity::Filter,
        unread: bool,
        cursor: Option<String>,
        through: Option<crate::activity::Item>,
        more: bool,
    },
    /// Marks a row's group read in one request.
    ReadActivity {
        epoch: u64,
        token: String,
        items: Vec<crate::activity::Item>,
    },
    /// The account's synced drafts (`GET /api/drafts`), after the profiles
    /// subscription is ready.
    LoadDrafts {
        epoch: u64,
        token: String,
    },
    /// One draft's save (`saved_drafts::SavedDrafts::due`).
    SaveDraft {
        epoch: u64,
        token: String,
        save: crate::saved_drafts::DraftSave,
    },
    /// `PUT /api/account/time-zone`: the device's IANA zone, at startup
    /// and when it changes.
    ReportTimeZone {
        epoch: u64,
        token: String,
        zone: String,
    },
    /// The account's scheduled messages (`GET /api/scheduled-messages`),
    /// after the profiles subscription is ready.
    LoadScheduled {
        epoch: u64,
        token: String,
    },
    /// Who a message in `channel` reaches, by time zone, for the schedule
    /// menu.
    LoadTimeZones {
        epoch: u64,
        token: String,
        channel: String,
    },
    /// Schedules the composer's message with the conversation's chat token.
    Schedule {
        epoch: u64,
        token: Option<String>,
        chat_token: String,
        channel: String,
        request: crate::scheduled::ScheduleRequest,
    },
    /// Send now, Reschedule, Delete or Edit on one scheduled message.
    ChangeScheduled {
        epoch: u64,
        token: String,
        id: String,
        change: crate::scheduled::Change,
    },
    /// A synced draft file's tile picture (`Upload::thumbnail_url`), which
    /// arrives as that tile's `UploadUpdate::Thumbnail`.
    DraftThumbnail {
        key: u64,
        token: String,
        url: String,
    },
    /// A synced draft file downloaded (signed URL, no credentials) into a
    /// private scratch file, so Edit can open it.
    DownloadDraftFile {
        epoch: u64,
        key: u64,
        url: String,
        name: String,
    },
    AvatarHistory {
        epoch: u64,
        request: Instant,
        token: String,
        cursor: Option<String>,
    },
    /// Upload (`path`) or remove (`None`) a profile picture or space icon.
    /// `animate` decodes an uploaded GIF's frames for immediate display.
    Picture {
        epoch: u64,
        token: String,
        target: crate::pictures::Target,
        path: Option<PathBuf>,
        animate: bool,
        edit: Option<crate::attachment_edit::Edit>,
        scratch: Option<Arc<crate::uploads::Scratch>>,
    },
    /// Custom emoji: the picker's catalog, a space's list, preparing,
    /// adding, renaming and removing one.
    Emoji {
        epoch: u64,
        token: String,
        operation: crate::custom_emoji::Operation,
    },
    SendProfile {
        epoch: u64,
        person: String,
        token: String,
        send: Box<crate::profile_dm::Send>,
    },
    SendActivity {
        epoch: u64,
        item: crate::activity::Item,
        token: String,
        send: Box<crate::profile_dm::Send>,
        gif: Option<crate::klipy::Gif>,
    },
    ReactActivity {
        epoch: u64,
        request: u64,
        item: crate::activity::Item,
        token: String,
        name: String,
        emoji: String,
    },
    WhatsNew,
    Forward {
        generation: u64,
        request: u64,
        operation: crate::forwarding::Operation,
    },
    LoadDirects {
        generation: u64,
        token: String,
    },
    OpenInvitation {
        epoch: u64,
        navigation: u64,
        token: String,
        space: String,
        channel: Option<String>,
    },
    /// Web's background membership reconcile: `GET /api/spaces`, then the
    /// open space's detail while it is still listed. `revision` and
    /// `navigation` come back unchanged so the app can discard a snapshot
    /// that a change made meanwhile has overtaken.
    RefreshMembership {
        epoch: u64,
        request: u64,
        revision: u64,
        navigation: u64,
        token: String,
        space: Option<String>,
    },
    /// `GET /api/feedback`: the Caper team's inbox (`before` pages older).
    LoadFeedback {
        epoch: u64,
        request: u64,
        token: String,
        before: Option<String>,
        /// The archived view instead of the inbox.
        archived: bool,
    },
    /// `PUT /api/feedback/archive` for one reported thread.
    ArchiveFeedback {
        epoch: u64,
        token: String,
        channel: String,
        thread_root: String,
        archived: bool,
    },
    /// `GET /api/people`, for `@` suggestions in DMs and the space invite and
    /// new DM username fields.
    LoadPeople {
        generation: u64,
        token: String,
    },
    LookupDirect {
        generation: u64,
        navigation: u64,
        request: u64,
        token: String,
        username: String,
    },
    /// Message requests, blocks, DM privacy and notification settings, fenced
    /// by the account epoch rather than the conversation generation.
    Account {
        epoch: u64,
        token: String,
        operation: AccountOperation,
    },
    CreateDirect {
        generation: u64,
        navigation: u64,
        token: String,
        username: String,
    },
    /// `POST /api/dms/groups`; answers with `DirectCreated` like a DM.
    /// `separate` starts another group even when one has exactly these people.
    CreateGroup {
        generation: u64,
        navigation: u64,
        token: String,
        usernames: Vec<String>,
        separate: bool,
    },
    ReadDirect {
        token: String,
        id: String,
        seq: String,
    },
    LoadUnread {
        epoch: u64,
        revision: u64,
        visit: Option<u64>,
        token: String,
    },
    LoadVoiceActivity {
        epoch: u64,
        token: String,
    },
    ThreadUnread {
        scope: (u64, u64, String),
        revision: u64,
        token: String,
        read: Option<(String, String)>,
    },
    ReadChannel {
        epoch: u64,
        token: String,
        space: String,
        channel: String,
        seq: String,
    },
    ReadSpace {
        epoch: u64,
        token: String,
        space: String,
    },
    LoadThreadSubscription {
        generation: u64,
        token: String,
        channel: String,
        root: String,
    },
    SetThreadSubscription {
        generation: u64,
        token: String,
        channel: String,
        root: String,
        state: String,
    },
    /// Mark unread: moves the read position back to `seq`.
    MarkUnread {
        epoch: u64,
        token: String,
        target: crate::api::UnreadTarget,
        seq: String,
    },
    /// Hybrid/multimodal search across a space, DMs, or all accessible spaces.
    Search {
        epoch: u64,
        request: u64,
        token: String,
        query: Box<crate::search::SearchQuery>,
        append: bool,
    },
    LoadSearchHistory {
        epoch: u64,
        token: String,
        scope: crate::search::SearchScope,
        space_id: Option<String>,
    },
    RecordSearchHistory {
        epoch: u64,
        token: String,
        scope: crate::search::SearchScope,
        space_id: Option<String>,
        query: String,
        filters: Box<crate::search::SearchFilters>,
        sort: crate::search::SearchSort,
    },
    DeleteSearchHistory {
        epoch: u64,
        token: String,
        id: String,
    },
    ClearSearchHistory {
        epoch: u64,
        token: String,
        space_id: Option<String>,
    },
    /// A message link: where its message is, if this account may see it.
    /// `open`: to go there; otherwise for its card (`link_cards`).
    ResolveMessageLink {
        epoch: u64,
        token: String,
        channel: String,
        message: String,
        open: bool,
    },
    Restore {
        generation: u64,
    },
    RequestCode {
        generation: u64,
        email: String,
    },
    VerifyCode {
        generation: u64,
        challenge: String,
        code: String,
    },
    Profile {
        generation: u64,
        token: String,
        username: String,
        display_name: String,
        avatar: Option<crate::profile_edit::AvatarSave>,
    },
    PrepareNavigation {
        generation: u64,
        navigation: u64,
        token: Option<String>,
        space: Option<String>,
        channel: Option<String>,
        name: String,
        cached: Option<History>,
        /// Open `channel` by id even when it is a space channel outside the
        /// lists: the Caper team visiting a feedback report.
        visit: bool,
        /// Without `channel`, open this one while it is still joined (the
        /// landing saved from the last launch), else the first joined channel.
        preferred: Option<String>,
    },
    PrefetchNavigation {
        generation: u64,
        request: u64,
        space: Option<String>,
        channel: Option<String>,
        token: Option<String>,
    },
    LoadChannel {
        generation: u64,
        token: Option<String>,
        channel: String,
        name: String,
        general: bool,
    },
    CreateSession {
        generation: u64,
        token: Option<String>,
        name: String,
    },
    LoadOlder {
        generation: u64,
        request: u64,
        token: Option<String>,
        channel: String,
        before: String,
    },
    LoadContext {
        generation: u64,
        request: u64,
        token: Option<String>,
        channel: String,
        root: Option<String>,
        anchor: String,
        newer: bool,
    },
    LoadThread {
        generation: u64,
        request: u64,
        token: Option<String>,
        channel: String,
        root: String,
        before: Option<String>,
    },
    MediaStatus {
        generation: u64,
        root: String,
        token: Option<String>,
        channel: Option<String>,
    },
    /// Web's `media.prepare`: best effort, no event.
    PrepareVoice {
        token: String,
        channel: String,
    },
    CheckVoice {
        request: u64,
        voice_generation: u64,
        token: String,
        space: String,
        channel: String,
    },
    Connect {
        generation: u64,
        token: Option<String>,
        channel: String,
        cursor: String,
        presence: Option<(String, Vec<String>)>,
        media: gateway::MediaWatch,
    },
    Send {
        generation: u64,
        token: Option<String>,
        chat_token: String,
        channel: String,
        client_id: String,
        text: String,
        thread_root_id: Option<String>,
        broadcast: bool,
        reply_to_id: Option<String>,
        /// Resent unchanged on retry: ids join the idempotency hash.
        attachment_ids: Vec<String>,
        spoiler_attachment_ids: Vec<String>,
        /// A KLIPY GIF sent on its own; resent unchanged on retry.
        gif: Option<crate::klipy::Gif>,
        /// The composer's link preview was removed.
        suppress_embeds: bool,
    },
    /// Whether uploads are configured, and the compression settings.
    AssetUsage {
        token: String,
    },
    /// `GET /api/klipy`: whether GIFs are on, with KLIPY's key.
    Klipy {
        token: String,
    },
    /// The words in a recording, for the draft: live dictation's, when it
    /// has them, otherwise `POST /api/dictation`'s.
    Dictate {
        token: String,
        key: u64,
        audio: std::sync::Arc<[u8]>,
        content_type: String,
        live: Option<crate::voice_note::LiveDictation>,
    },
    RefreshAttachmentUrls {
        token: String,
        ids: Vec<String>,
    },
    CancelAssets {
        token: String,
        ids: Vec<String>,
    },
    /// Prepare (compress) and upload one file off the UI thread, reporting
    /// progress.
    Upload {
        key: u64,
        token: String,
        channel: String,
        path: PathBuf,
        /// The original's name, which an edited upload keeps with the output's extension.
        name: String,
        /// Crop, turns and marks applied to the original before upload.
        edit: Option<crate::attachment_edit::Edit>,
        source_scratch: Option<Arc<crate::uploads::Scratch>>,
        prepared: Option<Arc<crate::uploads::Prepared>>,
        settings: crate::compress::Compression,
        cancel: Arc<AtomicBool>,
    },
    React {
        generation: u64,
        token: Option<String>,
        chat_token: String,
        channel: String,
        message: String,
        emoji: String,
        active: bool,
    },
    Pin {
        generation: u64,
        token: Option<String>,
        chat_token: String,
        channel: String,
        message: String,
        active: bool,
    },
    EditMessage {
        generation: u64,
        request: u64,
        token: Option<String>,
        chat_token: String,
        original: Box<Message>,
        text: String,
        attachments: Option<Vec<(String, bool)>>,
        gif: Option<Option<crate::klipy::Gif>>,
    },
    DeleteMessage {
        generation: u64,
        request: u64,
        token: Option<String>,
        chat_token: String,
        channel: String,
        message: String,
    },
    ReloadMessage {
        generation: u64,
        request: u64,
        token: Option<String>,
        channel: String,
        message: String,
    },
    MessageVersions {
        generation: u64,
        request: u64,
        token: Option<String>,
        channel: String,
        message: String,
        before: Option<u32>,
    },
    Typing {
        token: Option<String>,
        chat_token: String,
        channel: String,
        typing: bool,
    },
    /// Who reacted to one message, read like history. `revision` is the
    /// snapshot's `reactionSeq` the result is cached under.
    LoadReactors {
        generation: u64,
        token: Option<String>,
        channel: String,
        message: String,
        revision: String,
    },
    Admin {
        generation: u64,
        token: String,
        operation: AdminOperation,
    },
    /// Roles, member roles, channel overwrites and the audit log of
    /// `space`; `request` matches the answer to the screen that asked.
    Roles {
        epoch: u64,
        request: u64,
        token: String,
        space: String,
        operation: RolesOperation,
    },
    Logout {
        generation: u64,
        token: String,
    },
    PersistCredential {
        generation: u64,
        token: String,
    },
    ClearCredential {
        generation: u64,
    },
    Activity,
    StopGateway,
    /// Live status for members past `space`'s first page, by id
    /// (`member_pages::watched`), on the open conversation's gateway. Kept
    /// across its reconnects while the space stays; empty stops watching.
    WatchPresence {
        space: String,
        ids: Vec<String>,
    },
    StartNotifications {
        epoch: u64,
        token: String,
    },
    StopNotifications,
}

#[derive(Clone, Debug)]
pub enum AccountOperation {
    LoadBlocks,
    /// `PUT` or `DELETE /api/blocks/{id}`; `request` is a DM request to drop.
    SetBlock {
        account: BlockedAccount,
        blocked: bool,
        request: Option<String>,
    },
    InviteToSpace {
        space: Space,
        username: String,
        user: String,
        request: u64,
    },
    Accept(String),
    Decline(String),
    LoadPrivacy,
    SavePrivacy {
        value: String,
        previous: Option<String>,
    },
    /// `GET` and `PUT /api/account/typing-status` for Settings.
    LoadTypingStatus,
    SaveTypingStatus(TypingStatus),
    /// `revision` comes back so an answer older than a change is dropped.
    LoadNotifications {
        revision: u64,
    },
    SaveNotifications {
        scope: Scope,
        change: Change,
    },
    /// An owner's live invite links for one space.
    LoadInviteLinks {
        space: String,
        request: u64,
    },
    EnsureDefaultInviteLink {
        space: String,
        channel: Option<String>,
        request: u64,
    },
    RegenerateInviteLink {
        space: String,
        code: String,
        request: u64,
    },
    CreateInviteLink {
        space: String,
        request: u64,
        channel: Option<String>,
        max_age: Option<u32>,
        max_uses: Option<u32>,
    },
    RevokeInviteLink {
        space: String,
        request: u64,
        code: String,
    },
    /// An owner's vanity link: `change` `None` loads it, `Some(None)` turns it
    /// off, and `Some(Some(name))` claims `name`.
    VanityLink {
        space: String,
        request: u64,
        change: Option<Option<String>>,
    },
    /// An owner's choice of channel for "joined the space" messages; `None`
    /// turns them off.
    JoinChannel {
        space: String,
        channel: Option<String>,
    },
    /// `GET /api/official-space`, after the spaces list loads: whether to
    /// show the one-time offer to join the official Caper space.
    LoadOfficialSpace,
    /// The offer's Join space and Not now (each answers it on every device).
    JoinOfficialSpace,
    DismissOfficialSpace,
    /// A large space's next page of members after `after`, or the members
    /// matching `query` (`member_pages`).
    LoadMemberPage {
        space: String,
        after: Option<String>,
        query: Option<String>,
    },
    /// The "Join with invite link" preview and join; `request` drops answers
    /// for an input the person has since changed or a dialog they closed.
    PreviewInvite {
        request: u64,
        code: String,
    },
    JoinInvite {
        request: u64,
        code: String,
    },
    /// Renames a group, adds people or removes someone (yourself leaves).
    Group {
        id: String,
        change: GroupChange,
    },
}

/// A change to a group DM from Group settings or Leave group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupChange {
    /// `None` (or blank) shows the members' names again.
    Rename(Option<String>),
    Add(Vec<String>),
    /// An account ID: your own leaves the group.
    Remove(String),
}

#[derive(Debug)]
pub enum AccountResult {
    Blocks(Result<Vec<BlockedAccount>, String>),
    Block {
        account: BlockedAccount,
        blocked: bool,
        request: Option<String>,
        result: Result<(), String>,
    },
    Invitation {
        space: Space,
        user: String,
        request: u64,
        result: Result<Member, String>,
    },
    Accepted {
        id: String,
        result: Result<DirectConversation, String>,
    },
    Declined {
        id: String,
        result: Result<(), String>,
    },
    Privacy(Result<String, String>),
    PrivacySaved {
        previous: Option<String>,
        result: Result<String, String>,
    },
    TypingStatus(Result<TypingStatus, String>),
    TypingStatusSaved(Result<TypingStatus, String>),
    Notifications {
        revision: u64,
        result: Result<NotificationSettings, String>,
    },
    NotificationsSaved {
        scope: Scope,
        result: Result<Saved, String>,
    },
    InviteLinks {
        space: String,
        request: u64,
        result: Result<Vec<InviteLink>, String>,
    },
    InviteLinkCreated {
        space: String,
        request: u64,
        result: Result<InviteLink, String>,
    },
    DefaultInviteLink {
        space: String,
        request: u64,
        result: Result<InviteLink, String>,
    },
    InviteLinkRevoked {
        space: String,
        request: u64,
        code: String,
        result: Result<(), String>,
    },
    /// The vanity link name after a load or change; `None` without one.
    VanityLink {
        space: String,
        request: u64,
        result: Result<Option<String>, String>,
    },
    /// The channel join messages go to after a change; `None` when off.
    JoinChannel {
        space: String,
        result: Result<Option<String>, String>,
    },
    OfficialSpace(Result<crate::model::OfficialSpace, String>),
    /// The joined official space and the channel to open.
    OfficialSpaceJoined(Result<JoinedInvite, String>),
    OfficialSpaceDismissed(Result<(), String>),
    /// `LoadMemberPage`'s answer, with what it asked for.
    MemberPage {
        space: String,
        after: Option<String>,
        query: Option<String>,
        result: Result<crate::model::MemberPage, String>,
    },
    InvitePreview {
        request: u64,
        result: Result<InvitePreview, String>,
    },
    InviteJoined {
        request: u64,
        result: Result<JoinedInvite, String>,
    },
    /// The updated row after a rename or add; `None` after a removal,
    /// which answers without one.
    Group {
        id: String,
        change: GroupChange,
        result: Result<Option<DirectConversation>, String>,
    },
}

#[derive(Clone)]
pub enum AdminOperation {
    CreateSpace {
        name: String,
    },
    UpdateSpace {
        space: String,
        name: String,
    },
    DeleteSpace {
        space: String,
    },
    /// Saves the spaces rail order (every space ID, top to bottom).
    OrderSpaces {
        spaces: Vec<String>,
    },
    LeaveSpace {
        space: String,
        member: String,
    },
    CreateChannel {
        space: String,
        name: String,
        private: bool,
        category: Option<String>,
    },
    /// Creates a category (`category: None`) or edits one.
    SaveCategory {
        space: String,
        category: Option<String>,
        name: String,
        emoji: Option<String>,
    },
    DeleteCategory {
        space: String,
        category: String,
    },
    SetChannelCategory {
        space: String,
        channel: String,
        category: Option<String>,
    },
    UpdateChannel {
        space: String,
        channel: String,
        name: String,
        private: bool,
    },
    DeleteChannel {
        space: String,
        channel: String,
    },
    LoadMembers {
        space: String,
        channel: Option<String>,
    },
    LoadInvitations {
        space: String,
    },
    CancelInvitation {
        space: String,
        user: String,
    },
    AcceptInvitation {
        space: String,
    },
    DeclineInvitation {
        space: String,
    },
    AddMember {
        space: String,
        channel: Option<String>,
        username: String,
    },
    RemoveMember {
        space: String,
        channel: Option<String>,
        member: String,
    },
    JoinChannel {
        space: String,
        channel: String,
    },
    LeaveChannel {
        space: String,
        channel: String,
    },
    AcceptChannelInvitation {
        space: String,
        channel: String,
    },
    DeclineChannelInvitation {
        space: String,
        channel: String,
    },
}

/// Space roles and permissions (docs/media.md, "Roles API").
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RolesOperation {
    /// From a template key, or blank with `name`.
    CreateRole {
        name: String,
        color: Option<u32>,
        template: Option<String>,
    },
    /// `color: Some(None)` clears it.
    UpdateRole {
        role: String,
        name: Option<String>,
        color: Option<Option<u32>>,
        permissions: Option<u64>,
    },
    DeleteRole {
        role: String,
    },
    /// Every role but `@everyone`, highest first.
    OrderRoles {
        roles: Vec<String>,
    },
    SetMemberRoles {
        member: String,
        roles: Vec<String>,
    },
    LoadOverwrites {
        channel: String,
    },
    /// Both empty removes it.
    SetOverwrite {
        channel: String,
        kind: crate::model::OverwriteKind,
        id: String,
        allow: u64,
        deny: u64,
    },
    LoadAudit {
        before: Option<String>,
        action: Option<String>,
        channel_id: Option<String>,
    },
}

pub enum RolesResult {
    /// A role change saved; the space as it now reads, and the role
    /// created or changed.
    Saved {
        role: Option<String>,
        detail: Box<SpaceDetail>,
    },
    MemberRoles {
        member: String,
        role_ids: Vec<String>,
        detail: Box<SpaceDetail>,
    },
    Overwrites {
        channel: String,
        overwrites: Vec<crate::model::Overwrite>,
    },
    Audit {
        before: Option<String>,
        page: crate::model::AuditPage,
    },
}

pub enum AdminResult {
    SpaceCreated(Space),
    SpaceUpdated(Space),
    SpaceDeleted(String),
    SpacesOrdered,
    SpaceLeft(String),
    ChannelCreated(Channel),
    ChannelUpdated(Channel),
    ChannelDeleted(String),
    /// After a category change: the space as it now reads.
    Categories(Box<SpaceDetail>),
    Members {
        channel: Option<String>,
        members: Vec<Member>,
        invitations: Vec<Member>,
    },
    MemberAdded {
        channel: Option<String>,
        member: Member,
    },
    InvitationCreated(Member),
    MemberRemoved {
        channel: Option<String>,
        member: String,
    },
    Invitations(Vec<Member>),
    InvitationCancelled(String),
    InvitationAccepted(Space),
    InvitationDeclined(String),
    ChannelMembership {
        detail: Box<SpaceDetail>,
        channel: String,
        joined: bool,
    },
    ChannelLeft(String),
    ChannelInvitationDeclined(String),
}

pub enum Event {
    SwitcherSpace {
        epoch: u64,
        detail: Box<SpaceDetail>,
    },
    SearchCompleted {
        epoch: u64,
        request: u64,
        append: bool,
        result: Result<crate::search::SearchPage, String>,
    },
    SearchHistoryLoaded {
        epoch: u64,
        result: Result<crate::search::SearchHistoryPage, String>,
    },
    SearchHistoryRecorded {
        epoch: u64,
        result: Result<crate::search::SearchHistoryItem, String>,
    },
    ActivityLoaded {
        epoch: u64,
        request: u64,
        more: bool,
        result: Result<crate::activity::Page, String>,
    },
    ActivityRead {
        epoch: u64,
        items: Vec<crate::activity::Item>,
        result: Result<crate::activity::Read, String>,
    },
    AvatarHistory {
        epoch: u64,
        request: Instant,
        result: Result<crate::pictures::History, String>,
    },
    /// A live `profiles` change from the account feed.
    Profiles {
        epoch: u64,
        event: gateway::ProfileEvent,
    },
    DraftsLoaded {
        epoch: u64,
        result: Result<Vec<crate::saved_drafts::ServerDraft>, String>,
    },
    DraftSaved {
        epoch: u64,
        save: crate::saved_drafts::DraftSave,
        result: Result<crate::saved_drafts::ServerDraft, crate::saved_drafts::SaveFailure>,
    },
    /// `Command::ReportTimeZone` answered (`ok` false: report it again).
    TimeZoneReported {
        epoch: u64,
        zone: String,
        ok: bool,
    },
    ScheduledLoaded {
        epoch: u64,
        result: Result<Vec<crate::scheduled::ScheduledMessage>, String>,
    },
    TimeZonesLoaded {
        epoch: u64,
        channel: String,
        result: Result<crate::scheduled::ConversationZones, String>,
    },
    /// `Command::Schedule` answered: the scheduled message, or why not.
    Scheduled {
        epoch: u64,
        channel: String,
        request: crate::scheduled::ScheduleRequest,
        result: Result<crate::scheduled::ScheduledMessage, String>,
    },
    /// `Command::ChangeScheduled` answered.
    ScheduledChanged {
        epoch: u64,
        id: String,
        change: crate::scheduled::Change,
        result: Result<crate::scheduled::ScheduledMessage, String>,
    },
    /// `Command::DownloadDraftFile`'s copy, or that it failed.
    DraftFileDownloaded {
        epoch: u64,
        key: u64,
        result: Result<Arc<crate::uploads::Scratch>, ()>,
    },
    Picture {
        epoch: u64,
        target: crate::pictures::Target,
        result: Result<crate::pictures::Changed, crate::pictures::Failure>,
    },
    Emoji {
        epoch: u64,
        outcome: crate::custom_emoji::Outcome,
    },
    ProfileStatus {
        epoch: u64,
        person: String,
        status: String,
    },
    ProfileSent {
        epoch: u64,
        person: String,
        send: Box<crate::profile_dm::Send>,
        result: Result<DirectConversation, crate::profile_dm::Failure>,
    },
    ActivitySent {
        epoch: u64,
        send: Box<crate::profile_dm::Send>,
        result: Result<(), crate::profile_dm::Failure>,
    },
    ActivityReacted {
        epoch: u64,
        request: u64,
        result: Result<(), String>,
    },
    WhatsNew(Result<crate::whats_new::Snapshot, String>),
    OpenNotification {
        epoch: u64,
        alert: crate::os_notifications::Alert,
    },
    /// Someone started a call in one of your DMs
    /// (`os_notifications::Alert::direct_call`): ring, unless Do Not
    /// Disturb holds alerts back.
    IncomingCall {
        epoch: u64,
        alert: crate::os_notifications::Alert,
    },
    /// A live notification arrived, shown or not: unread state changed.
    NotificationActivity {
        epoch: u64,
    },
    NotificationError {
        epoch: u64,
        error: String,
    },
    InvitationLoaded {
        epoch: u64,
        navigation: u64,
        space: String,
        channel: Option<String>,
        result: Result<(Spaces, Option<SpaceDetail>), String>,
    },
    Forward {
        generation: u64,
        request: u64,
        result: Result<crate::forwarding::Response, SendFailure>,
    },
    DirectsLoaded {
        generation: u64,
        result: Result<Vec<DirectConversation>, String>,
    },
    UnreadLoaded {
        epoch: u64,
        revision: u64,
        visit: Option<u64>,
        result: Result<crate::model::UnreadSpaces, String>,
    },
    VoiceActivityLoaded {
        epoch: u64,
        result: Result<Vec<String>, String>,
    },
    ThreadUnread {
        scope: (u64, u64, String),
        revision: u64,
        read: Option<(String, String)>,
        result: Result<std::collections::BTreeMap<String, String>, String>,
    },
    ChannelRead {
        epoch: u64,
        space: String,
        channel: String,
        seq: String,
        result: Result<(), String>,
    },
    SpaceRead {
        epoch: u64,
        space: String,
        result: Result<Vec<(String, String)>, String>,
    },
    ThreadSubscription {
        generation: u64,
        channel: String,
        root: String,
        result: Result<(String, bool), String>,
    },
    MarkedUnread {
        epoch: u64,
        target: crate::api::UnreadTarget,
        result: Result<(), String>,
    },
    /// `Ok(None)`: this account can't see it (or it doesn't exist).
    MessageLinkResolved {
        epoch: u64,
        channel: String,
        message: String,
        open: bool,
        result: Result<Option<Box<crate::model::ForwardSource>>, String>,
    },
    MembershipRefreshed {
        epoch: u64,
        request: u64,
        revision: u64,
        navigation: u64,
        /// The open space's detail; `None` when not requested, no longer
        /// listed, or unreadable (the list still applies).
        result: Result<(Spaces, Option<SpaceDetail>), String>,
    },
    FeedbackLoaded {
        epoch: u64,
        request: u64,
        result: Result<crate::feedback::Page, String>,
    },
    FeedbackArchived {
        epoch: u64,
        result: Result<(), String>,
    },
    PeopleLoaded {
        generation: u64,
        result: Result<Vec<Person>, String>,
    },
    DirectLookedUp {
        generation: u64,
        navigation: u64,
        request: u64,
        username: String,
        result: Result<Person, String>,
    },
    Account {
        epoch: u64,
        result: AccountResult,
    },
    DirectCreated {
        generation: u64,
        navigation: u64,
        result: Result<DirectConversation, String>,
    },
    Restored {
        generation: u64,
        result: Result<Option<(String, Account, Spaces)>, String>,
    },
    CodeRequested {
        generation: u64,
        result: Result<crate::sign_in::CodeChallenge, String>,
    },
    Verified {
        generation: u64,
        result: Result<(String, Account, Spaces), String>,
        attempts_remaining: Option<u64>,
    },
    /// `GET /api/dms?groups=1`, fetched beside the account and spaces by Restore and
    /// VerifyCode and sent right after their `Restored` or `Verified`, so
    /// the list needs no `LoadDirects` at launch. Fenced by the session.
    SignedInDirects {
        token: String,
        result: Result<Vec<DirectConversation>, String>,
    },
    /// `GET /api/drafts`, fetched beside the account and spaces by Restore so
    /// synced drafts and staged files arrive before the loading screen clears.
    SignedInDrafts {
        token: String,
        result: Result<Vec<crate::saved_drafts::ServerDraft>, String>,
    },
    /// `GET /api/scheduled-messages`, fetched beside the account and spaces by
    /// Restore so the scheduled bar arrives before the loading screen clears.
    SignedInScheduled {
        token: String,
        result: Result<Vec<crate::scheduled::ScheduledMessage>, String>,
    },
    Profiled {
        generation: u64,
        result: Result<(Account, Spaces), String>,
    },
    NavigationPrepared {
        generation: u64,
        navigation: u64,
        result: Result<PreparedNavigation, LoadError>,
    },
    NavigationPrefetched {
        generation: u64,
        request: u64,
        space: Option<String>,
        channel: Option<String>,
        result: Result<crate::navigation::Read, LoadError>,
    },
    ChannelLoaded {
        generation: u64,
        channel: String,
        general: bool,
        result: Result<(History, SessionResult), LoadError>,
    },
    /// Web's Reconnect.
    SessionCreated {
        generation: u64,
        result: SessionResult,
    },
    OlderLoaded {
        generation: u64,
        request: u64,
        channel: String,
        result: Result<History, LoadError>,
    },
    ContextLoaded {
        generation: u64,
        request: u64,
        channel: String,
        root: Option<String>,
        anchor: String,
        newer: bool,
        result: Result<crate::model::MessageContext, LoadError>,
    },
    ThreadLoaded {
        generation: u64,
        request: u64,
        channel: String,
        root: String,
        result: Result<crate::model::ThreadHistory, LoadError>,
    },
    MediaStatus {
        generation: u64,
        root: String,
        enabled: bool,
    },
    VoiceChecked {
        request: u64,
        voice_generation: u64,
        space: String,
        channel: String,
        result: Result<(), LoadError>,
    },
    Sent {
        generation: u64,
        channel: String,
        client_id: String,
        result: Result<Message, SendFailure>,
    },
    Reacted {
        generation: u64,
        channel: String,
        message: String,
        emoji: String,
        active: bool,
        result: Result<crate::model::ReactionUpdate, SendFailure>,
    },
    /// Read after you add a reaction, which can change your most used:
    /// [`crate::model::Account::quick_reactions`] for the account `token`.
    QuickReactions {
        token: String,
        quick: Vec<String>,
    },
    /// Fenced by account token: channel loads advance the generation.
    AssetUsage {
        token: String,
        settings: Option<crate::compress::Compression>,
    },
    /// Any failure, like a 404 (off), hides the GIF button.
    Klipy {
        token: String,
        config: Option<crate::klipy::Config>,
    },
    /// The words, or the HTTP status of a failure (`None`: no answer).
    Dictated {
        key: u64,
        result: Result<String, Option<u16>>,
    },
    AttachmentUrls {
        token: String,
        ids: Vec<String>,
        result: Result<BTreeMap<String, crate::attachments::FreshUrl>, String>,
    },
    /// Keep the upload's account for cleanup even after sign-out/navigation.
    Upload {
        key: u64,
        token: String,
        update: UploadUpdate,
    },
    Reactors {
        generation: u64,
        channel: String,
        message: String,
        revision: String,
        result: Result<crate::model::Reactors, String>,
    },
    Pinned {
        generation: u64,
        channel: String,
        message: String,
        active: bool,
        result: Result<crate::model::PinUpdate, SendFailure>,
    },
    EditSnapshot {
        generation: u64,
        request: u64,
        channel: String,
        message: String,
        reloaded: bool,
        result: Result<Box<Message>, String>,
    },
    MessageVersions {
        generation: u64,
        request: u64,
        channel: String,
        message: String,
        result: Result<crate::model::MessageVersions, String>,
    },
    /// The tombstone from a successful delete, or why it failed.
    Deleted {
        generation: u64,
        request: u64,
        channel: String,
        message: String,
        result: Result<Box<Message>, String>,
    },
    Credential {
        generation: u64,
        result: Result<(), String>,
    },
    LoggedOut {
        generation: u64,
        result: Result<(), String>,
    },
    Admin {
        generation: u64,
        result: Result<AdminResult, String>,
    },
    Roles {
        epoch: u64,
        request: u64,
        space: String,
        result: Result<RolesResult, String>,
    },
    Gateway(GatewayEvent),
}

pub enum UploadUpdate {
    Retained(Arc<crate::uploads::Prepared>),
    Prepared {
        name: String,
        kind: crate::model::AttachmentKind,
        source_size: u64,
        stored_size: u64,
    },
    /// The sender's own decoded copy, when the format decodes here.
    Thumbnail(crate::Rgba),
    /// Video compression before upload, 0–1.
    Compressing(f32),
    Progress(f32),
    Finished(Result<crate::model::Attachment, crate::uploads::UploadError>),
}

pub struct SendFailure {
    pub status: Option<u16>,
    pub message: String,
    /// The server's `code`, such as `dm_blocked`.
    pub code: Option<String>,
}

impl SendFailure {
    /// The server refused the send. Anything else (a network drop, a
    /// timeout, a 5xx) has an unknown outcome: the message may be stored,
    /// so it goes again only as the same `Outgoing`.
    pub fn rejected(&self) -> bool {
        matches!(self.status, Some(400 | 401 | 403 | 404 | 409 | 422))
    }
}

/// A message send as it went out, kept until confirmed so that a send with
/// an unknown outcome can go again unchanged: the same client message ID and
/// content, which the server keeps at most one copy of.
#[derive(Clone, Debug, PartialEq)]
pub struct Outgoing {
    pub channel: String,
    pub client_id: String,
    pub text: String,
    pub thread_root_id: Option<String>,
    pub broadcast: bool,
    pub reply_to_id: Option<String>,
    pub attachment_ids: Vec<String>,
    pub spoiler_attachment_ids: Vec<String>,
    pub gif: Option<crate::klipy::Gif>,
    pub suppress_embeds: bool,
}

impl Outgoing {
    /// A new message with a fresh client message ID.
    pub fn new(channel: String, text: String) -> Self {
        Self {
            channel,
            client_id: uuid::Uuid::new_v4().to_string(),
            text,
            thread_root_id: None,
            broadcast: false,
            reply_to_id: None,
            attachment_ids: Vec::new(),
            spoiler_attachment_ids: Vec::new(),
            gif: None,
            suppress_embeds: false,
        }
    }

    /// The worker's command for this send (first or again).
    pub fn command(&self, generation: u64, token: Option<String>, chat_token: String) -> Command {
        Command::Send {
            generation,
            token,
            chat_token,
            channel: self.channel.clone(),
            client_id: self.client_id.clone(),
            text: self.text.clone(),
            thread_root_id: self.thread_root_id.clone(),
            broadcast: self.broadcast,
            reply_to_id: self.reply_to_id.clone(),
            attachment_ids: self.attachment_ids.clone(),
            spoiler_attachment_ids: self.spoiler_attachment_ids.clone(),
            gif: self.gif.clone(),
            suppress_embeds: self.suppress_embeds,
        }
    }
}

/// A DM refusal (blocked, or a request not yet accepted) is an ordinary
/// failure, not lost access to the conversation.
pub fn dm_refusal(code: Option<&str>) -> bool {
    matches!(
        code,
        Some("dm_blocked" | "dm_not_accepted" | "dm_review_account")
    )
}

#[derive(Debug)]
pub struct LoadError {
    pub message: String,
    pub access_denied: bool,
    pub space_access_denied: bool,
}

impl From<crate::api::ApiError> for LoadError {
    fn from(error: crate::api::ApiError) -> Self {
        // A jump to a message or thread that is not in this conversation
        // (`around`/thread anchors) is a 404 too, but the conversation itself
        // is still readable: show the error rather than closing it.
        let missing_message = error.status.is_some_and(|status| status.as_u16() == 404)
            && matches!(
                error.message.as_str(),
                "Message not found." | "Thread not found."
            );
        Self {
            access_denied: !missing_message
                && error
                    .status
                    .is_some_and(|status| matches!(status.as_u16(), 401 | 403 | 404)),
            space_access_denied: false,
            message: error.to_string(),
        }
    }
}

pub struct PreparedNavigation {
    pub detail: Option<SpaceDetail>,
    pub conversation: Option<(History, SessionResult)>,
}

/// Web keeps a loaded conversation when only its chat session fails, with Reconnect.
pub type SessionResult = Result<ChatSession, String>;

fn session_result(
    result: Result<ChatSession, crate::api::ApiError>,
) -> Result<SessionResult, crate::api::ApiError> {
    match result {
        Ok(session) => Ok(Ok(session)),
        Err(error)
            if error
                .status
                .is_some_and(|status| matches!(status.as_u16(), 401 | 403 | 404)) =>
        {
            Err(error)
        }
        Err(error) => Ok(Err(error.to_string())),
    }
}

#[allow(clippy::too_many_arguments)]
fn prepare_navigation(
    api: &Api,
    token: Option<&str>,
    space: Option<&str>,
    channel: Option<&str>,
    name: &str,
    cached: Option<History>,
    visit: bool,
    preferred: Option<&str>,
) -> Result<PreparedNavigation, LoadError> {
    // As web, the landing channel (the one asked for, else the saved
    // landing) is usually known before the space detail returns, so its
    // first page is asked for beside the detail; it is used only when the
    // detail confirms that channel.
    let guess = space.and(channel.or(preferred)).filter(|id| {
        cached
            .as_ref()
            .is_none_or(|history| history.channel.id != *id)
    });
    let prefetch_session = (space.is_some() || channel.is_some())
        && token.is_some()
        && !api.has_cached_chat_session(token);
    let (detail, mut early, early_session) = thread::scope(|scope| {
        let early = guess.map(|id| (id, scope.spawn(move || api.history(token, id, None))));
        let session = prefetch_session.then(|| scope.spawn(move || api.chat_session(token, name)));
        let detail = space.map(|space| api.space(token.unwrap_or_default(), space));
        let early = early.and_then(|(id, page)| Some((id, page.join().ok()?)));
        let session = session.and_then(|handle| handle.join().ok());
        (detail, early, session)
    });
    let detail = detail.transpose().map_err(|error| {
        let missing = error.status == Some(reqwest::StatusCode::NOT_FOUND);
        let mut error = LoadError::from(error);
        error.space_access_denied = error.access_denied;
        if missing {
            error.message = "This space is no longer available.".into();
        }
        error
    })?;
    if let Some(detail) = &detail
        && Some(detail.space.id.as_str()) != space
    {
        return Err(crate::api::ApiError {
            status: None,
            message: "Couldn\u{2019}t open this space.".into(),
            attempts_remaining: None,
            retry_after_seconds: None,
            code: None,
        }
        .into());
    }
    let selected = if let Some(detail) = &detail {
        if let Some(id) = channel {
            Some(
                detail
                    .channels
                    .iter()
                    .find(|entry| entry.id == id)
                    .ok_or_else(|| crate::api::ApiError {
                        status: Some(reqwest::StatusCode::NOT_FOUND),
                        message: "This channel is no longer accessible.".into(),
                        attempts_remaining: None,
                        retry_after_seconds: None,
                        code: None,
                    })?,
            )
        } else {
            preferred
                .and_then(|id| {
                    detail
                        .channels
                        .iter()
                        .find(|entry| entry.id == id && entry.joined)
                })
                .or_else(|| detail.channels.iter().find(|entry| entry.joined))
        }
    } else {
        None
    };
    let history = if let Some(selected) = selected {
        match cached.filter(|history| {
            history.space.id == detail.as_ref().unwrap().space.id
                && history.channel.id == selected.id
        }) {
            Some(history) => Some(history),
            None => match early.take().filter(|(id, _)| *id == selected.id) {
                Some((_, page)) => Some(page?),
                None => Some(api.history(token, &selected.id, None)?),
            },
        }
    } else if let Some(id) = channel.filter(|_| space.is_none()) {
        let history = match cached
            .filter(|history| !visit && history.space.id.is_empty() && history.channel.id == id)
        {
            Some(history) => history,
            None => api.history(token, id, None)?,
        };
        // A visit may land in a space channel; the app decides how to show it.
        if (!visit && !history.space.id.is_empty()) || history.channel.id != id {
            return Err(LoadError {
                message: "Couldn\u{2019}t open this conversation.".into(),
                access_denied: false,
                space_access_denied: false,
            });
        }
        Some(history)
    } else {
        None
    };
    if let (Some(detail), Some(history)) = (&detail, &history)
        && (detail.space.id != history.space.id
            || selected.is_none_or(|entry| entry.id != history.channel.id))
    {
        return Err(crate::api::ApiError {
            status: None,
            message: "Couldn\u{2019}t open this conversation.".into(),
            attempts_remaining: None,
            retry_after_seconds: None,
            code: None,
        }
        .into());
    }
    if let Some(history) = &history {
        if history
            .messages
            .iter()
            .any(|message| message.channel_id != history.channel.id)
        {
            return Err(crate::api::ApiError {
                status: None,
                message: "Couldn\u{2019}t load messages. Try again.".into(),
                attempts_remaining: None,
                retry_after_seconds: None,
                code: None,
            }
            .into());
        }
        // Why the page didn't fit together is for developers.
        crate::model::Timeline::validate_page(&history.messages, &history.cursor).map_err(
            |_| crate::api::ApiError {
                status: None,
                message: "Couldn\u{2019}t load messages. Try again.".into(),
                attempts_remaining: None,
                retry_after_seconds: None,
                code: None,
            },
        )?;
    }
    let joined =
        selected.is_some_and(|channel| channel.joined) || space.is_none() && channel.is_some();
    let conversation = history
        .map(|history| {
            if joined {
                let session = early_session.unwrap_or_else(|| api.chat_session(token, name));
                session_result(session).map(|session| (history, session))
            } else {
                Ok((history, Err("Join this channel to chat.".into())))
            }
        })
        .transpose()?;
    Ok(PreparedNavigation {
        detail,
        conversation,
    })
}

fn prefetch_navigation(
    api: &Api,
    token: Option<&str>,
    space: Option<&str>,
    channel: Option<&str>,
) -> Result<crate::navigation::Read, LoadError> {
    let prepared = prepare_navigation_read(api, token, space, channel)?;
    Ok(crate::navigation::Read {
        detail: prepared.0,
        history: prepared.1,
    })
}

fn prepare_navigation_read(
    api: &Api,
    token: Option<&str>,
    space: Option<&str>,
    channel: Option<&str>,
) -> Result<(Option<SpaceDetail>, Option<History>), LoadError> {
    let map_space_error = |error: crate::api::ApiError| {
        let missing = error.status == Some(reqwest::StatusCode::NOT_FOUND);
        let mut error = LoadError::from(error);
        error.space_access_denied = error.access_denied;
        if missing {
            error.message = "This space is no longer available.".into();
        }
        error
    };
    let (detail, prefetched_history) = match (space, channel) {
        (Some(space), Some(channel_id)) => {
            let (space_res, hist_res) = std::thread::scope(|scope| {
                let hist = scope.spawn(|| api.history(token, channel_id, None));
                let detail = api.space(token.unwrap_or_default(), space);
                (detail, hist.join().expect("navigation history request"))
            });
            (Some(space_res.map_err(map_space_error)?), Some(hist_res))
        }
        (Some(space), None) => (
            Some(
                api.space(token.unwrap_or_default(), space)
                    .map_err(map_space_error)?,
            ),
            None,
        ),
        (None, _) => (None, None),
    };
    let selected = detail.as_ref().and_then(|detail| match channel {
        Some(id) => detail.channels.iter().find(|entry| entry.id == id),
        None => detail.channels.iter().find(|entry| entry.joined),
    });
    if channel.is_some() && detail.is_some() && selected.is_none() {
        return Err(LoadError {
            message: "This channel is no longer accessible.".into(),
            access_denied: true,
            space_access_denied: false,
        });
    }
    let history = if let Some(selected) = selected {
        match prefetched_history {
            Some(result) => Some(result?),
            None => Some(api.history(token, &selected.id, None)?),
        }
    } else if let Some(id) = channel.filter(|_| space.is_none()) {
        let history = api.history(token, id, None)?;
        if !history.space.id.is_empty() || history.channel.id != id {
            return Err(LoadError {
                message: "Couldn\u{2019}t open this conversation.".into(),
                access_denied: false,
                space_access_denied: false,
            });
        }
        Some(history)
    } else {
        None
    };
    Ok((detail, history))
}

type VisibleLease = (Mutex<Option<(String, Instant)>>, Condvar);

pub struct Worker<H: Host> {
    commands: Sender<Command>,
    pub events: Receiver<Event>,
    host: H,
    visible_conversation: Arc<VisibleLease>,
}

impl<H: Host> Worker<H> {
    pub fn new(api: Api, host: H) -> Self {
        let (commands, incoming) = mpsc::channel();
        let (events, outgoing) = mpsc::channel();
        let repaint = host.clone();
        let visible_conversation = Arc::new((Mutex::new(None), Condvar::new()));
        let visible = visible_conversation.clone();
        thread::spawn(move || manage(api, repaint, incoming, events, visible));
        Self {
            commands,
            events: outgoing,
            host,
            visible_conversation,
        }
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    pub fn focus(&self) {
        self.host.bring_to_front();
    }

    pub fn showing(&self, conversation: Option<&str>) {
        let (lock, cvar) = &*self.visible_conversation;
        *lock.lock().unwrap() = conversation.map(|id| (id.to_owned(), Instant::now()));
        cvar.notify_all();
    }
}

/// Whether the focused UI is showing `conversation`. Every UI pass renews the
/// lease, so an idle window needn't repaint on a timer: a stale lease asks for
/// one pass and waits for it. An unfocused or minimized window doesn't renew,
/// so stale focus can't suppress alerts.
fn reading(visible: &VisibleLease, host: &impl Host, conversation: Option<&str>) -> bool {
    let (lock, cvar) = visible;
    let asked = Instant::now();
    let recent = asked.checked_sub(Duration::from_secs(2)).unwrap_or(asked);
    {
        let guard = lock.lock().unwrap();
        let Some((id, at)) = guard.as_ref() else {
            return false;
        };
        if Some(id.as_str()) != conversation {
            return false;
        }
        if *at >= recent {
            return true;
        }
    }
    host.wake();
    let deadline = asked + Duration::from_millis(500);
    let mut guard = lock.lock().unwrap();
    loop {
        if guard
            .as_ref()
            .is_some_and(|(id, at)| Some(id.as_str()) == conversation && *at >= asked)
        {
            return true;
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return false;
        };
        let (next, timed_out) = cvar.wait_timeout(guard, remaining).unwrap();
        guard = next;
        if timed_out.timed_out() {
            return guard
                .as_ref()
                .is_some_and(|(id, at)| Some(id.as_str()) == conversation && *at >= asked);
        }
    }
}

/// How often the worker looks for input in other apps (`system_idle`).
const SYSTEM_INPUT_EVERY: Duration = Duration::from_secs(10);
/// The least time between two read acknowledgements for one channel.
const CHANNEL_READ_SPACING: Duration = Duration::from_secs(1);

/// What an open gateway connection was started with (token, watched
/// presence, media watch): a channel switch with the same key reuses it.
type GatewayKey = (
    Option<String>,
    Option<(String, Vec<String>)>,
    gateway::MediaWatch,
);

fn manage<H: Host>(
    api: Api,
    host: H,
    incoming: Receiver<Command>,
    events: Sender<Event>,
    visible: Arc<VisibleLease>,
) {
    let mut gateway: Option<gateway::GatewayControl> = None;
    let mut gateway_key: Option<GatewayKey> = None;
    // `WatchPresence`'s members, and the space the open gateway watches.
    let mut extra_presence: Option<(String, Vec<String>)> = None;
    let mut presence_space: Option<String> = None;
    let mut notifications: Option<(u64, crate::os_notifications::Control)> = None;
    let badge = Arc::new(crate::app_badge::Badge::new(api.clone(), host.clone()));
    let mut credential_generation = 0;
    // Input anywhere on the computer counts as using Caper here, as in
    // Discord's desktop app: every 10 s, input since the last look is activity.
    let mut looked = Instant::now();
    // Each channel's last read acknowledgement, and a newer one held until
    // `CHANNEL_READ_SPACING` has passed, as web, Android and Apple do.
    let mut channel_reads: BTreeMap<String, (Instant, Option<Command>)> = BTreeMap::new();
    loop {
        let now = Instant::now();
        let mut due = None;
        channel_reads.retain(|_, (sent, held)| {
            if now < *sent + CHANNEL_READ_SPACING {
                return true;
            }
            if due.is_none() {
                due = held.take();
            }
            held.is_some()
        });
        let next_read = channel_reads
            .values()
            .filter(|(_, held)| held.is_some())
            .map(|(sent, _)| *sent + CHANNEL_READ_SPACING)
            .min();
        let poll_idle =
            (gateway.is_some() || notifications.is_some()) && crate::system_idle::active();
        let wake = match (poll_idle, next_read) {
            (true, Some(read_at)) => Some(read_at.min(looked + SYSTEM_INPUT_EVERY)),
            (true, None) => Some(looked + SYSTEM_INPUT_EVERY),
            (false, Some(read_at)) => Some(read_at),
            (false, None) => None,
        };
        // A held read whose spacing has passed goes out like a new one.
        let received = match (due, wake) {
            (Some(read), _) => Ok(read),
            (None, Some(wake)) => incoming.recv_timeout(wake.saturating_duration_since(now)),
            (None, None) => incoming
                .recv()
                .map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        let command = match received {
            Ok(Command::ReadChannel {
                epoch,
                token,
                space,
                channel,
                seq,
            }) => {
                let read = Command::ReadChannel {
                    epoch,
                    token,
                    space,
                    channel: channel.clone(),
                    seq,
                };
                match channel_reads.get_mut(&channel) {
                    Some((sent, held)) if sent.elapsed() < CHANNEL_READ_SPACING => {
                        *held = Some(read);
                        continue;
                    }
                    _ => {
                        channel_reads.insert(channel, (Instant::now(), None));
                        read
                    }
                }
            }
            Ok(Command::ReadDirect { token, id, seq }) => {
                let key = format!("dm:{id}");
                let read = Command::ReadDirect { token, id, seq };
                match channel_reads.get_mut(&key) {
                    Some((sent, held)) if sent.elapsed() < CHANNEL_READ_SPACING => {
                        *held = Some(read);
                        continue;
                    }
                    _ => {
                        channel_reads.insert(key, (Instant::now(), None));
                        read
                    }
                }
            }
            Ok(command) => {
                // Mark unread moves the position back; a held read must not
                // move it forward again.
                if let Command::MarkUnread { target, .. } = &command {
                    let key = match target {
                        crate::api::UnreadTarget::Channel { channel, .. } => Some(channel.clone()),
                        crate::api::UnreadTarget::Direct { conversation } => {
                            Some(format!("dm:{conversation}"))
                        }
                        crate::api::UnreadTarget::Thread { .. } => None,
                    };
                    if let Some(key) = key
                        && let Some((_, held)) = channel_reads.get_mut(&key)
                    {
                        *held = None;
                    }
                }
                command
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if !poll_idle || looked.elapsed() < SYSTEM_INPUT_EVERY {
                    continue;
                }
                let since = std::mem::replace(&mut looked, Instant::now()).elapsed();
                if crate::system_idle::idle().is_some_and(|idle| idle < since) {
                    Command::Activity
                } else {
                    continue;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        match command {
            Command::StartNotifications { epoch, token } => {
                badge.account(Some(token.clone()));
                notifications.take();
                // Know about Do Not Disturb before the first alert, whether
                // or not the UI has loaded notification settings yet.
                crate::os_notifications::set_paused_until(None);
                {
                    let api = api.clone();
                    let token = token.clone();
                    command_pool(false).submit(Box::new(move || {
                        if let Ok(settings) = api.notification_settings(&token) {
                            crate::os_notifications::follow_pause(&settings);
                        }
                    }));
                }
                let events = events.clone();
                let host = host.clone();
                let visible = visible.clone();
                let actions = (api.clone(), token.clone());
                notifications = Some((
                    epoch,
                    crate::os_notifications::watch(
                        api.base(),
                        token,
                        {
                            let events = events.clone();
                            let host = host.clone();
                            let badge = badge.clone();
                            move |alert, lifetime| {
                                send(&events, &host, Event::NotificationActivity { epoch });
                                badge.refresh();
                                // A call rings in the app on every device,
                                // but never during Do Not Disturb.
                                if alert.direct_call().is_some()
                                    && alert.fresh()
                                    && !crate::os_notifications::paused(chrono::Utc::now())
                                {
                                    send(
                                        &events,
                                        &host,
                                        Event::IncomingCall {
                                            epoch,
                                            alert: alert.clone(),
                                        },
                                    );
                                }
                                // Do Not Disturb: unread state still updates.
                                if !alert.fresh()
                                    || crate::os_notifications::paused(chrono::Utc::now())
                                {
                                    return;
                                }
                                let events = events.clone();
                                let host = host.clone();
                                let visible = visible.clone();
                                let (api, token) = actions.clone();
                                thread::spawn(move || {
                                    let message = alert.message_id.clone().unwrap_or_default();
                                    let acted = events.clone();
                                    let refresh = host.clone();
                                    let target = alert.clone();
                                    let conversation = alert.conversation().map(str::to_owned);
                                    let clicks = events.clone();
                                    let repaint = host.clone();
                                    if let Err(error) = crate::os_notifications::show(
                                        alert,
                                        lifetime,
                                        || reading(&visible, &host, conversation.as_deref()),
                                        move || {
                                            repaint.bring_to_front();
                                            send(
                                                &clicks,
                                                &repaint,
                                                Event::OpenNotification {
                                                    epoch,
                                                    alert: target.clone(),
                                                },
                                            );
                                        },
                                        // Reply and Mark as read with the saved
                                        // session; unread state refreshes after.
                                        move |action| {
                                            let result = match action {
                                                crate::os_notifications::Action::MarkRead => {
                                                    api.read_from_notification(&token, &message)
                                                }
                                                crate::os_notifications::Action::Reply(text) => {
                                                    // One ID for both attempts: a retry after
                                                    // a lost response never sends twice.
                                                    let id = uuid::Uuid::new_v4();
                                                    api.reply_from_notification(
                                                        &token, &message, id, &text,
                                                    )
                                                    .or_else(|error| match error.status {
                                                        None => api.reply_from_notification(
                                                            &token, &message, id, &text,
                                                        ),
                                                        Some(_) => Err(error),
                                                    })
                                                    .map_err(|error| crate::api::ApiError {
                                                        message: format!(
                                                            "Couldn’t send “{text}”. {}",
                                                            error.message
                                                        ),
                                                        ..error
                                                    })
                                                }
                                            };
                                            send(
                                                &acted,
                                                &refresh,
                                                Event::NotificationActivity { epoch },
                                            );
                                            result.map(|_| ()).map_err(|error| error.message)
                                        },
                                    ) {
                                        send(
                                            &events,
                                            &host,
                                            Event::NotificationError { epoch, error },
                                        );
                                    }
                                });
                            }
                        },
                        // A reaction, a held-back message or a read elsewhere:
                        // counts change with no alert, focused or not.
                        {
                            let events = events.clone();
                            let host = host.clone();
                            let badge = badge.clone();
                            move || {
                                send(&events, &host, Event::NotificationActivity { epoch });
                                badge.refresh();
                            }
                        },
                        {
                            let events = events.clone();
                            let host = host.clone();
                            move |event| send(&events, &host, Event::Profiles { epoch, event })
                        },
                    ),
                ));
            }
            Command::StopNotifications => {
                badge.account(None);
                notifications.take();
                crate::os_notifications::set_paused_until(None);
            }
            Command::Connect {
                generation,
                token,
                channel,
                cursor,
                presence,
                media,
            } => {
                // Another space's members aren't watched; the same space's
                // stay watched through the new connection.
                presence_space = presence.as_ref().map(|(space, _)| space.clone());
                if extra_presence
                    .as_ref()
                    .is_some_and(|(space, _)| Some(space) != presence_space.as_ref())
                {
                    extra_presence = None;
                }
                let next_key = (token.clone(), presence.clone(), media.clone());
                if gateway_key.as_ref() == Some(&next_key)
                    && let Some(control) = &gateway
                {
                    control.switch_channel(generation, channel, cursor);
                    continue;
                }
                if let Some(control) = gateway.take() {
                    control.stop();
                }
                let gateway_events = events.clone();
                let gateway_host = host.clone();
                let control = gateway::spawn_with(
                    api.base(),
                    token,
                    generation,
                    channel,
                    cursor,
                    presence,
                    media,
                    move |event| send(&gateway_events, &gateway_host, Event::Gateway(event)),
                );
                if let Some((_, ids)) = &extra_presence {
                    control.watch_extra(ids.clone());
                }
                gateway = Some(control);
                gateway_key = Some(next_key);
            }
            Command::StopGateway => {
                if let Some(control) = gateway.take() {
                    control.stop();
                }
                gateway_key = None;
            }
            Command::WatchPresence { space, ids } => {
                if presence_space.as_ref() == Some(&space)
                    && let Some(control) = &gateway
                {
                    control.watch_extra(ids.clone());
                }
                extra_presence = (!ids.is_empty()).then_some((space, ids));
            }
            Command::Activity => {
                if let Some(control) = &gateway {
                    control.activity();
                }
                if let Some((_, control)) = &notifications {
                    control.activity();
                }
            }
            Command::PersistCredential { generation, token } => {
                if advance_generation(&mut credential_generation, generation) {
                    let result = crate::credentials::save(api.base(), &token);
                    send(&events, &host, Event::Credential { generation, result });
                }
            }
            Command::ClearCredential { generation } => {
                if advance_generation(&mut credential_generation, generation) {
                    let result = crate::credentials::delete(api.base());
                    send(&events, &host, Event::Credential { generation, result });
                }
            }
            command => {
                let api = api.clone();
                let events = events.clone();
                let host = host.clone();
                let badge = badge.clone();
                let refresh_badge = matches!(
                    command,
                    Command::ReadDirect { .. }
                        | Command::ReadActivity { .. }
                        | Command::ReadChannel { .. }
                        | Command::ReadSpace { .. }
                        | Command::MarkUnread { .. }
                        | Command::ThreadUnread { read: Some(_), .. }
                        | Command::Account { .. }
                        | Command::Admin { .. }
                );
                let heavy = matches!(
                    command,
                    Command::Upload { .. }
                        | Command::DownloadDraftFile { .. }
                        | Command::DraftThumbnail { .. }
                        | Command::Picture { .. }
                );
                command_pool(heavy).submit(Box::new(move || {
                    // The window's own unread read updates the badge, which
                    // then skips its next poll of the same endpoint.
                    if let Command::LoadUnread {
                        epoch,
                        revision,
                        visit,
                        token,
                    } = command
                    {
                        let result = api.unread_spaces(&token);
                        if let Some(count) = result.as_ref().ok().and_then(|u| u.badge_count) {
                            badge.observed(&token, count);
                        }
                        let result = result.map_err(|error| error.to_string());
                        send(
                            &events,
                            &host,
                            Event::UnreadLoaded {
                                epoch,
                                revision,
                                visit,
                                result,
                            },
                        );
                    } else {
                        execute(&api, command, &events, &host);
                    }
                    if refresh_badge {
                        badge.refresh();
                    }
                }));
            }
        }
    }
    badge.account(None);
    if let Some(control) = gateway {
        control.stop();
    }
}

struct CommandPool {
    name: &'static str,
    max_workers: usize,
    shared: Arc<(Mutex<PoolState>, std::sync::Condvar)>,
}

struct PoolState {
    queue: std::collections::VecDeque<Box<dyn FnOnce() + Send>>,
    workers: usize,
    idle: usize,
    next_id: usize,
}

impl CommandPool {
    fn new(name: &'static str, max_workers: usize) -> Self {
        Self {
            name,
            max_workers: max_workers.max(1),
            shared: Arc::new((
                Mutex::new(PoolState {
                    queue: std::collections::VecDeque::new(),
                    workers: 0,
                    idle: 0,
                    next_id: 0,
                }),
                std::sync::Condvar::new(),
            )),
        }
    }

    fn submit(&self, job: Box<dyn FnOnce() + Send>) {
        const IDLE_EXIT: Duration = Duration::from_secs(30);
        let (lock, condvar) = &*self.shared;
        let spawn_index = {
            let mut state = lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.queue.push_back(job);
            if state.idle > 0 {
                condvar.notify_one();
                None
            } else if state.workers < self.max_workers {
                state.workers += 1;
                let id = state.next_id;
                state.next_id = state.next_id.wrapping_add(1);
                Some(id)
            } else {
                None
            }
        };
        if let Some(index) = spawn_index {
            let shared = self.shared.clone();
            let name = self.name;
            let spawned = thread::Builder::new()
                .name(format!("{name}-{index}"))
                .spawn(move || {
                    let (lock, condvar) = &*shared;
                    loop {
                        let job = {
                            let mut state = lock
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            loop {
                                if let Some(job) = state.queue.pop_front() {
                                    break Some(job);
                                }
                                state.idle += 1;
                                let (guard, result) = condvar
                                    .wait_timeout(state, IDLE_EXIT)
                                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                                state = guard;
                                state.idle -= 1;
                                if let Some(job) = state.queue.pop_front() {
                                    break Some(job);
                                }
                                if result.timed_out() {
                                    state.workers -= 1;
                                    break None;
                                }
                            }
                        };
                        match job {
                            Some(job) => job(),
                            None => break,
                        }
                    }
                });
            if spawned.is_err() {
                let mut state = lock
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state.workers = state.workers.saturating_sub(1);
            }
        }
    }
}

fn command_pool(heavy: bool) -> &'static CommandPool {
    static INTERACTIVE: std::sync::OnceLock<CommandPool> = std::sync::OnceLock::new();
    static HEAVY: std::sync::OnceLock<CommandPool> = std::sync::OnceLock::new();
    if heavy {
        HEAVY.get_or_init(|| CommandPool::new("caper-transfer", 4))
    } else {
        INTERACTIVE.get_or_init(|| CommandPool::new("caper-worker", 8))
    }
}

fn advance_generation(current: &mut u64, candidate: u64) -> bool {
    if candidate < *current {
        return false;
    }
    *current = candidate;
    true
}

/// One upload's original: its path, name and any edit to apply first.
struct Source<'a> {
    path: &'a std::path::Path,
    name: &'a str,
    edit: Option<&'a crate::attachment_edit::Edit>,
    /// A pasted picture in a scratch file: it keeps `name`, not the
    /// scratch file's.
    pasted: bool,
}

#[allow(clippy::too_many_arguments)]
fn upload_file<H: Host>(
    api: &Api,
    key: u64,
    token: &str,
    channel: &str,
    source: Source,
    retained: Option<Arc<crate::uploads::Prepared>>,
    settings: &crate::compress::Compression,
    cancel: Arc<AtomicBool>,
    events: &Sender<Event>,
    host: &H,
) {
    let update = |update| {
        send(
            events,
            host,
            Event::Upload {
                key,
                token: token.to_owned(),
                update,
            },
        )
    };
    // Whole-percent steps, like upload progress below.
    let compressed = std::sync::Mutex::new(-1_i32);
    let compressing = |fraction: f32| {
        let percent = (fraction.clamp(0.0, 1.0) * 100.0) as i32;
        let mut last = compressed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if percent > *last {
            *last = percent;
            update(UploadUpdate::Compressing(fraction));
        }
    };
    let prepared = if let Some(prepared) = retained {
        prepared
    } else {
        let prepared = match source.edit {
            Some(edit) => crate::uploads::prepare_edited_path(
                source.path,
                source.name,
                edit,
                settings,
                &compressing,
                &cancel,
            ),
            None => crate::uploads::prepare_path_with(source.path, settings, &compressing, &cancel)
                .map(|mut prepared| {
                    if source.pasted {
                        prepared.name =
                            crate::compress::renamed(source.name, &prepared.content_type);
                    }
                    prepared
                }),
        };
        let mut prepared = match prepared.and_then(|mut prepared| {
            prepared.retain_file()?;
            Ok(prepared)
        }) {
            Ok(prepared) => prepared,
            Err(message) => {
                update(UploadUpdate::Finished(Err(
                    crate::uploads::UploadError::new(message),
                )));
                return;
            }
        };
        if let Some(image) = prepared.thumbnail.take() {
            update(UploadUpdate::Thumbnail(crate::Rgba::from_image(image)));
        }
        let prepared = Arc::new(prepared);
        update(UploadUpdate::Retained(prepared.clone()));
        prepared
    };
    update(UploadUpdate::Prepared {
        name: prepared.name.clone(),
        kind: prepared.kind,
        source_size: prepared.source_size,
        stored_size: prepared.size,
    });
    // Whole-percent steps keep the event queue small for large files.
    let progress: Arc<dyn Fn(f32) + Send + Sync> = {
        let events = events.clone();
        let host = host.clone();
        let token = token.to_owned();
        let last = std::sync::Mutex::new(-1_i32);
        Arc::new(move |fraction: f32| {
            let percent = (fraction.clamp(0.0, 1.0) * 100.0) as i32;
            let mut last = last
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if percent > *last {
                *last = percent;
                send(
                    &events,
                    &host,
                    Event::Upload {
                        key,
                        token: token.clone(),
                        update: UploadUpdate::Progress(fraction),
                    },
                );
            }
        })
    };
    let result = crate::uploads::upload(
        api,
        token,
        channel,
        prepared.as_ref().clone(),
        progress,
        cancel,
    );
    update(UploadUpdate::Finished(result));
}

fn execute(api: &Api, command: Command, events: &Sender<Event>, host: &impl Host) {
    let event = match command {
        Command::CancelAssets { token, ids } => {
            for id in ids {
                api.cancel_asset(&token, &id);
            }
            return;
        }
        Command::SendActivity {
            epoch,
            item,
            token,
            send: mut operation,
            gif,
        } => {
            let person = operation.person.clone();
            let result = operation.run_activity(
                api,
                &token,
                &|status| {
                    send(
                        events,
                        host,
                        Event::ProfileStatus {
                            epoch,
                            person: person.clone(),
                            status,
                        },
                    );
                },
                &item,
                gif.as_ref(),
                false,
            );
            Event::ActivitySent {
                epoch,
                send: operation,
                result,
            }
        }
        Command::ReactActivity {
            epoch,
            request,
            item,
            token,
            name,
            emoji,
        } => {
            let result = (|| {
                let channel = item.destination(api, &token)?;
                let session = api
                    .chat_session(Some(&token), &name)
                    .map_err(|error| error.to_string())?;
                api.react(
                    Some(&token),
                    &session.token,
                    &channel,
                    item.message_id.as_deref().unwrap(),
                    &emoji,
                    true,
                )
                .map(|_| ())
                .map_err(|error| error.to_string())
            })();
            Event::ActivityReacted {
                epoch,
                request,
                result,
            }
        }
        Command::SendProfile {
            epoch,
            person,
            token,
            send: mut operation,
        } => {
            let result = operation.run(api, &token, &|status| {
                send(
                    events,
                    host,
                    Event::ProfileStatus {
                        epoch,
                        person: person.clone(),
                        status,
                    },
                )
            });
            Event::ProfileSent {
                epoch,
                person,
                send: operation,
                result,
            }
        }
        Command::LoadSwitcherSpaces {
            epoch,
            token,
            spaces,
        } => {
            if spaces.len() <= 1 {
                for detail in spaces
                    .iter()
                    .filter_map(|space| api.space(&token, space).ok())
                {
                    send(
                        events,
                        host,
                        Event::SwitcherSpace {
                            epoch,
                            detail: Box::new(detail),
                        },
                    );
                }
            } else {
                let next = std::sync::atomic::AtomicUsize::new(0);
                let workers = spaces.len().min(4);
                std::thread::scope(|scope| {
                    for _ in 0..workers {
                        scope.spawn(|| {
                            loop {
                                let idx = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                let Some(space) = spaces.get(idx) else {
                                    break;
                                };
                                if let Ok(detail) = api.space(&token, space) {
                                    send(
                                        events,
                                        host,
                                        Event::SwitcherSpace {
                                            epoch,
                                            detail: Box::new(detail),
                                        },
                                    );
                                }
                            }
                        });
                    }
                });
            }
            return;
        }
        Command::AvatarHistory {
            epoch,
            request,
            token,
            cursor,
        } => Event::AvatarHistory {
            epoch,
            request,
            result: api
                .avatar_history(&token, cursor.as_deref())
                .map_err(|error| error.message),
        },
        Command::Picture {
            epoch,
            token,
            target,
            path,
            animate,
            edit,
            scratch,
        } => Event::Picture {
            result: match path {
                Some(path) => {
                    let _keep = scratch;
                    crate::pictures::upload(api, &token, &target, &path, animate, edit.as_ref())
                }
                None => crate::pictures::remove(api, &token, &target),
            },
            epoch,
            target,
        },
        Command::Emoji {
            epoch,
            token,
            operation,
        } => Event::Emoji {
            epoch,
            outcome: crate::custom_emoji::run(api, &token, operation),
        },
        Command::WhatsNew => Event::WhatsNew(api.whats_new()),
        Command::Upload {
            key,
            token,
            channel,
            path,
            name,
            edit,
            source_scratch,
            prepared,
            settings,
            cancel,
        } => {
            let source = Source {
                path: &path,
                name: &name,
                edit: edit.as_ref(),
                pasted: source_scratch.is_some(),
            };
            upload_file(
                api, key, &token, &channel, source, prepared, &settings, cancel, events, host,
            );
            // Removal can drop the draft while this worker is still reading its source.
            drop(source_scratch);
            return;
        }
        Command::AssetUsage { token } => Event::AssetUsage {
            settings: api.asset_usage(&token).ok(),
            token,
        },
        Command::Dictate {
            token,
            key,
            audio,
            content_type,
            live,
        } => Event::Dictated {
            key,
            result: match live.and_then(crate::voice_note::LiveDictation::wait) {
                Some(words) => Ok(words),
                None => api
                    .dictate(&token, audio.to_vec(), &content_type)
                    .map_err(|error| error.status.map(|status| status.as_u16())),
            },
        },
        Command::Klipy { token } => Event::Klipy {
            config: api
                .klipy(&token)
                .ok()
                .flatten()
                .filter(crate::klipy::Config::valid),
            token,
        },
        Command::RefreshAttachmentUrls { token, ids } => Event::AttachmentUrls {
            result: api
                .attachment_urls(&token, &ids)
                .map_err(|error| error.to_string()),
            token,
            ids,
        },
        Command::OpenInvitation {
            epoch,
            navigation,
            token,
            space,
            channel,
        } => {
            let result = if channel.is_some() {
                let (spaces_res, detail_res) = std::thread::scope(|scope| {
                    let detail = scope.spawn(|| api.space(&token, &space));
                    (
                        api.spaces(&token),
                        detail.join().expect("invitation space detail"),
                    )
                });
                spaces_res
                    .and_then(|spaces| {
                        let detail = if spaces.spaces.iter().any(|item| item.id == space) {
                            Some(detail_res?)
                        } else {
                            None
                        };
                        Ok((spaces, detail))
                    })
                    .map_err(|error| error.to_string())
            } else {
                api.spaces(&token)
                    .map(|spaces| (spaces, None))
                    .map_err(|error| error.to_string())
            };
            Event::InvitationLoaded {
                epoch,
                navigation,
                space,
                channel,
                result,
            }
        }
        Command::RefreshMembership {
            epoch,
            request,
            revision,
            navigation,
            token,
            space,
        } => Event::MembershipRefreshed {
            epoch,
            request,
            revision,
            navigation,
            result: match space.as_deref() {
                Some(space_id) => {
                    let (spaces_res, detail_res) = std::thread::scope(|scope| {
                        let detail = scope.spawn(|| api.space(&token, space_id).ok());
                        (
                            api.spaces(&token),
                            detail.join().expect("membership space detail"),
                        )
                    });
                    spaces_res
                        .map(|spaces| {
                            let detail = if spaces.spaces.iter().any(|item| item.id == space_id) {
                                detail_res
                            } else {
                                None
                            };
                            (spaces, detail)
                        })
                        .map_err(|error| error.to_string())
                }
                None => api
                    .spaces(&token)
                    .map(|spaces| (spaces, None))
                    .map_err(|error| error.to_string()),
            },
        },
        Command::LoadDirects { generation, token } => Event::DirectsLoaded {
            generation,
            result: api
                .direct_conversations(&token)
                .map(|value| value.conversations)
                .map_err(|error| error.to_string()),
        },
        Command::LoadActivity {
            epoch,
            request,
            token,
            filter,
            unread,
            cursor,
            through,
            more,
        } => Event::ActivityLoaded {
            epoch,
            request,
            more,
            result: api
                .activity(&token, filter, unread, cursor.as_deref(), through.as_ref())
                .map_err(|error| error.to_string()),
        },
        Command::ReadActivity {
            epoch,
            token,
            items,
        } => {
            let ids = items
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>();
            let result = api
                .read_activity(&token, &ids)
                .map_err(|error| error.to_string());
            Event::ActivityRead {
                epoch,
                items,
                result,
            }
        }
        Command::LoadDrafts { epoch, token } => Event::DraftsLoaded {
            epoch,
            result: api.drafts(&token).map_err(|error| error.to_string()),
        },
        Command::SaveDraft { epoch, token, save } => Event::DraftSaved {
            epoch,
            result: api.save_draft(&token, &save).map_err(|error| {
                crate::saved_drafts::SaveFailure::from_status(
                    error.status.map(|status| status.as_u16()),
                )
            }),
            save,
        },
        Command::ReportTimeZone { epoch, token, zone } => Event::TimeZoneReported {
            epoch,
            ok: api.report_time_zone(&token, &zone).is_ok(),
            zone,
        },
        Command::LoadScheduled { epoch, token } => Event::ScheduledLoaded {
            epoch,
            result: api
                .scheduled_messages(&token)
                .map_err(|error| error.to_string()),
        },
        Command::LoadTimeZones {
            epoch,
            token,
            channel,
        } => Event::TimeZonesLoaded {
            epoch,
            result: api
                .conversation_time_zones(&token, &channel)
                .map_err(|error| error.to_string()),
            channel,
        },
        Command::Schedule {
            epoch,
            token,
            chat_token,
            channel,
            request,
        } => Event::Scheduled {
            epoch,
            result: api
                .schedule(token.as_deref(), &chat_token, &channel, &request)
                .map_err(|error| error.to_string()),
            channel,
            request,
        },
        Command::ChangeScheduled {
            epoch,
            token,
            id,
            change,
        } => Event::ScheduledChanged {
            epoch,
            result: api
                .change_scheduled(&token, &id, &change)
                .map_err(|error| error.to_string()),
            id,
            change,
        },
        Command::DraftThumbnail { key, token, url } => {
            let Some(image) = api
                .fetch_media(&url)
                .ok()
                .and_then(|bytes| crate::attachments::decode_thumbnail(&bytes))
            else {
                return;
            };
            Event::Upload {
                key,
                token,
                update: UploadUpdate::Thumbnail(image),
            }
        }
        Command::DownloadDraftFile {
            epoch,
            key,
            url,
            name,
        } => {
            let extension = std::path::Path::new(&name)
                .extension()
                .and_then(|extension| extension.to_str())
                .filter(|extension| extension.bytes().all(|b| b.is_ascii_alphanumeric()))
                .unwrap_or("bin")
                .to_owned();
            let scratch = crate::uploads::Scratch::new(&extension);
            Event::DraftFileDownloaded {
                epoch,
                key,
                result: api
                    .download_media(&url, scratch.path())
                    .map(|()| Arc::new(scratch))
                    .map_err(|_| ()),
            }
        }
        Command::LoadFeedback {
            epoch,
            request,
            token,
            before,
            archived,
        } => Event::FeedbackLoaded {
            epoch,
            request,
            result: api
                .feedback(&token, before.as_deref(), archived)
                .map_err(|error| error.to_string()),
        },
        Command::ArchiveFeedback {
            epoch,
            token,
            channel,
            thread_root,
            archived,
        } => Event::FeedbackArchived {
            epoch,
            result: api
                .archive_feedback(&token, &channel, &thread_root, archived)
                .map_err(|error| error.to_string()),
        },
        Command::LoadPeople { generation, token } => Event::PeopleLoaded {
            generation,
            result: api
                .people(&token)
                .map(|value| value.people)
                .map_err(|error| error.to_string()),
        },
        Command::LookupDirect {
            generation,
            navigation,
            request,
            token,
            username,
        } => Event::DirectLookedUp {
            generation,
            navigation,
            request,
            result: api
                .lookup_direct(&token, &username)
                .map_err(|error| error.to_string()),
            username,
        },
        Command::Account {
            epoch,
            token,
            operation,
        } => Event::Account {
            epoch,
            result: execute_account(api, &token, operation),
        },
        Command::CreateDirect {
            generation,
            navigation,
            token,
            username,
        } => Event::DirectCreated {
            generation,
            navigation,
            result: api
                .create_direct(&token, &username)
                .map_err(|error| error.to_string()),
        },
        Command::CreateGroup {
            generation,
            navigation,
            token,
            usernames,
            separate,
        } => Event::DirectCreated {
            generation,
            navigation,
            result: api
                .create_group(&token, &usernames, separate)
                .map_err(|error| error.to_string()),
        },
        Command::ReadDirect { token, id, seq } => {
            let _ = api.read_direct(&token, &id, &seq);
            return;
        }
        Command::LoadUnread {
            epoch,
            revision,
            visit,
            token,
        } => Event::UnreadLoaded {
            epoch,
            revision,
            visit,
            result: api.unread_spaces(&token).map_err(|error| error.to_string()),
        },
        Command::LoadVoiceActivity { epoch, token } => Event::VoiceActivityLoaded {
            epoch,
            result: api
                .voice_activity(&token)
                .map_err(|error| error.to_string()),
        },
        Command::ThreadUnread {
            scope,
            revision,
            token,
            read,
        } => {
            let result = if let Some((root, seq)) = &read {
                api.read_thread(&token, &scope.2, root, seq)
                    .map(|()| std::collections::BTreeMap::new())
            } else {
                api.unread_threads(&token, &scope.2)
            };
            Event::ThreadUnread {
                scope,
                revision,
                read,
                result: result.map_err(|error| error.to_string()),
            }
        }
        Command::ReadChannel {
            epoch,
            token,
            space,
            channel,
            seq,
        } => Event::ChannelRead {
            epoch,
            result: api
                .read_channel(&token, &space, &channel, &seq)
                .map_err(|error| error.to_string()),
            space,
            channel,
            seq,
        },
        Command::ReadSpace {
            epoch,
            token,
            space,
        } => Event::SpaceRead {
            epoch,
            result: api
                .read_space(&token, &space)
                .map_err(|error| error.to_string()),
            space,
        },
        Command::LoadThreadSubscription {
            generation,
            token,
            channel,
            root,
        } => Event::ThreadSubscription {
            generation,
            result: api
                .thread_subscription(&token, &channel, &root)
                .map_err(|error| error.to_string()),
            channel,
            root,
        },
        Command::SetThreadSubscription {
            generation,
            token,
            channel,
            root,
            state,
        } => Event::ThreadSubscription {
            generation,
            result: api
                .set_thread_subscription(&token, &channel, &root, &state)
                .map_err(|error| error.to_string()),
            channel,
            root,
        },
        Command::MarkUnread {
            epoch,
            token,
            target,
            seq,
        } => Event::MarkedUnread {
            epoch,
            result: api
                .mark_unread(&token, &target, &seq)
                .map_err(|error| error.to_string()),
            target,
        },
        Command::Search {
            epoch,
            request,
            token,
            query,
            append,
        } => Event::SearchCompleted {
            epoch,
            request,
            append,
            result: api
                .search(&token, &query)
                .map_err(|error| error.to_string()),
        },
        Command::LoadSearchHistory {
            epoch,
            token,
            scope,
            space_id,
        } => Event::SearchHistoryLoaded {
            epoch,
            result: api
                .search_history(&token, scope, space_id.as_deref())
                .map_err(|error| error.to_string()),
        },
        Command::RecordSearchHistory {
            epoch,
            token,
            scope,
            space_id,
            query,
            filters,
            sort,
        } => Event::SearchHistoryRecorded {
            epoch,
            result: api
                .record_search_history(&token, scope, space_id.as_deref(), &query, &filters, sort)
                .map_err(|error| error.to_string()),
        },
        Command::DeleteSearchHistory { epoch, token, id } => {
            let _ = api.delete_search_history_item(&token, &id);
            Event::SearchHistoryLoaded {
                epoch,
                result: Err(String::new()),
            }
        }
        Command::ClearSearchHistory {
            epoch,
            token,
            space_id,
        } => {
            let _ = api.clear_search_history(&token, space_id.as_deref());
            Event::SearchHistoryLoaded {
                epoch,
                result: Err(String::new()),
            }
        }
        Command::ResolveMessageLink {
            epoch,
            token,
            channel,
            message,
            open,
        } => Event::MessageLinkResolved {
            epoch,
            open,
            result: api
                .resolve_message_link(&token, &channel, &message)
                .map(|source| source.map(Box::new))
                .map_err(|error| error.to_string()),
            channel,
            message,
        },
        Command::PrepareVoice { token, channel } => {
            api.prepare_voice(&token, &channel);
            return;
        }
        Command::MediaStatus {
            generation,
            root,
            token,
            channel,
        } => Event::MediaStatus {
            generation,
            root,
            enabled: api.media_status(token.as_deref(), channel.as_deref()),
        },
        Command::CheckVoice {
            request,
            voice_generation,
            token,
            space,
            channel,
        } => {
            let result = prepare_navigation_read(api, Some(&token), Some(&space), Some(&channel))
                .and_then(|(detail, history)| {
                    if detail.as_ref().is_some_and(|detail| {
                        detail.space.id == space
                            && detail
                                .channels
                                .iter()
                                .any(|item| item.id == channel && item.joined)
                    }) && history.as_ref().is_some_and(|history| {
                        history.space.id == space && history.channel.id == channel
                    }) {
                        Ok(())
                    } else {
                        Err(LoadError {
                            message: "This channel is no longer accessible.".into(),
                            access_denied: true,
                            space_access_denied: false,
                        })
                    }
                });
            Event::VoiceChecked {
                request,
                voice_generation,
                space,
                channel,
                result,
            }
        }
        Command::Restore { generation } => {
            let token = match crate::credentials::load(api.base()) {
                Ok(Some(token)) => token,
                result => {
                    let result = result.map(|_| None);
                    send(events, host, Event::Restored { generation, result });
                    return;
                }
            };
            // Launch every startup request in parallel, but emit `Event::Restored`
            // as soon as `me` and `spaces` finish so the UI opens the landing
            // conversation without blocking on secondary endpoints.
            let token_ref = token.as_str();
            std::thread::scope(|scope| {
                let spaces =
                    scope.spawn(|| api.spaces(token_ref).map_err(|error| error.to_string()));
                let directs = scope.spawn(|| {
                    api.direct_conversations(token_ref)
                        .map(|value| value.conversations)
                        .map_err(|error| error.to_string())
                });
                let usage = scope.spawn(|| api.asset_usage(token_ref).ok());
                let klipy = scope.spawn(|| {
                    api.klipy(token_ref)
                        .ok()
                        .flatten()
                        .filter(crate::klipy::Config::valid)
                });
                let drafts =
                    scope.spawn(|| api.drafts(token_ref).map_err(|error| error.to_string()));
                let scheduled = scope.spawn(|| {
                    api.scheduled_messages(token_ref)
                        .map_err(|error| error.to_string())
                });
                let account = api.me(token_ref);
                let spaces = spaces.join().expect("spaces request");
                let result = account
                    .map_err(|error| error.to_string())
                    .and_then(|account| Ok(Some((token.clone(), account, spaces?))));
                let signed_in = result.is_ok();
                send(events, host, Event::Restored { generation, result });
                if !signed_in {
                    return;
                }
                send(
                    events,
                    host,
                    Event::SignedInDirects {
                        token: token.clone(),
                        result: directs.join().expect("directs request"),
                    },
                );
                send(
                    events,
                    host,
                    Event::AssetUsage {
                        settings: usage.join().expect("asset usage request"),
                        token: token.clone(),
                    },
                );
                send(
                    events,
                    host,
                    Event::Klipy {
                        config: klipy.join().expect("klipy request"),
                        token: token.clone(),
                    },
                );
                send(
                    events,
                    host,
                    Event::SignedInDrafts {
                        token: token.clone(),
                        result: drafts.join().expect("drafts request"),
                    },
                );
                send(
                    events,
                    host,
                    Event::SignedInScheduled {
                        token: token.clone(),
                        result: scheduled.join().expect("scheduled request"),
                    },
                );
            });
            return;
        }
        Command::RequestCode { generation, email } => Event::CodeRequested {
            generation,
            result: api
                .request_code(&email)
                .map_err(|error| code_request_error(&error)),
        },
        Command::VerifyCode {
            generation,
            challenge,
            code,
        } => {
            let mut attempts_remaining = None;
            let mut directs = None;
            let result = match api.verify_code(&challenge, &code) {
                Ok((account, token)) => {
                    let (spaces, dms) = launch_lists(api, &token);
                    directs = Some((token.clone(), dms));
                    spaces.map(|spaces| (token, account, spaces))
                }
                Err(error) => {
                    if error.status == Some(reqwest::StatusCode::UNAUTHORIZED) {
                        attempts_remaining = error.attempts_remaining;
                    }
                    Err(login_error(&error))
                }
            };
            let signed_in = result.is_ok();
            send(
                events,
                host,
                Event::Verified {
                    generation,
                    result,
                    attempts_remaining,
                },
            );
            match directs {
                Some((token, result)) if signed_in => Event::SignedInDirects { token, result },
                _ => return,
            }
        }
        Command::Profile {
            generation,
            token,
            username,
            display_name,
            avatar,
        } => Event::Profiled {
            generation,
            result: (|| {
                // No fallible follow-up may turn a committed profile into a
                // reported failure. Fetch the navigation snapshot first.
                let spaces = api.spaces(&token).map_err(|error| error.to_string())?;
                let avatar = avatar
                    .as_ref()
                    .map(|avatar| avatar.payload(api, &token))
                    .transpose()?;
                let account = api
                    .update_profile(&token, &username, &display_name, avatar)
                    .map_err(|error| profile_error(&error))?;
                Ok((account, spaces))
            })(),
        },
        Command::PrepareNavigation {
            generation,
            navigation,
            token,
            space,
            channel,
            name,
            cached,
            visit,
            preferred,
        } => Event::NavigationPrepared {
            generation,
            navigation,
            result: prepare_navigation(
                api,
                token.as_deref(),
                space.as_deref(),
                channel.as_deref(),
                &name,
                cached,
                visit,
                preferred.as_deref(),
            ),
        },
        Command::PrefetchNavigation {
            generation,
            request,
            token,
            space,
            channel,
        } => Event::NavigationPrefetched {
            generation,
            request,
            result: prefetch_navigation(
                api,
                token.as_deref(),
                space.as_deref(),
                channel.as_deref(),
            ),
            space,
            channel,
        },
        Command::CreateSession {
            generation,
            token,
            name,
        } => Event::SessionCreated {
            generation,
            result: api
                .chat_session(token.as_deref(), &name)
                .map_err(|error| error.to_string()),
        },
        Command::LoadChannel {
            generation,
            token,
            channel,
            name,
            general,
        } => {
            let token_ref = token.as_deref();
            let channel_ref = channel.as_str();
            let name_ref = name.as_str();
            let result = if !api.has_cached_chat_session(token_ref) {
                let (history, session) = thread::scope(|scope| {
                    let session = scope.spawn(move || api.chat_session(token_ref, name_ref));
                    let history = if general {
                        api.general_history(token_ref)
                    } else {
                        api.history(token_ref, channel_ref, None)
                    };
                    (history, session.join().ok())
                });
                history
                    .and_then(|history| {
                        let session = match session {
                            Some(res) => res,
                            None => api.chat_session(token_ref, name_ref),
                        };
                        session_result(session).map(|session| (history, session))
                    })
                    .map_err(LoadError::from)
            } else {
                (if general {
                    api.general_history(token_ref)
                } else {
                    api.history(token_ref, channel_ref, None)
                })
                .and_then(|history| {
                    session_result(api.chat_session(token_ref, name_ref))
                        .map(|session| (history, session))
                })
                .map_err(LoadError::from)
            };
            Event::ChannelLoaded {
                generation,
                channel,
                general,
                result,
            }
        }
        Command::LoadOlder {
            generation,
            request,
            token,
            channel,
            before,
        } => Event::OlderLoaded {
            generation,
            request,
            channel: channel.clone(),
            result: api
                .history(token.as_deref(), &channel, Some(&before))
                .map_err(LoadError::from),
        },
        Command::LoadContext {
            generation,
            request,
            token,
            channel,
            root,
            anchor,
            newer,
        } => Event::ContextLoaded {
            generation,
            request,
            channel: channel.clone(),
            root: root.clone(),
            anchor: anchor.clone(),
            newer,
            result: api
                .message_context(token.as_deref(), &channel, root.as_deref(), &anchor, newer)
                .map_err(LoadError::from),
        },
        Command::LoadThread {
            generation,
            request,
            token,
            channel,
            root,
            before,
        } => Event::ThreadLoaded {
            generation,
            request,
            channel: channel.clone(),
            root: root.clone(),
            result: api
                .thread(token.as_deref(), &channel, &root, before.as_deref())
                .map_err(LoadError::from),
        },
        Command::Forward {
            generation,
            request,
            operation,
        } => Event::Forward {
            generation,
            request,
            result: operation.run(api),
        },
        Command::Send {
            generation,
            token,
            chat_token,
            channel,
            client_id,
            text,
            attachment_ids,
            spoiler_attachment_ids,
            thread_root_id,
            broadcast,
            reply_to_id,
            gif,
            suppress_embeds,
        } => Event::Sent {
            generation,
            channel: channel.clone(),
            client_id: client_id.clone(),
            result: api
                .send(
                    token.as_deref(),
                    &chat_token,
                    &channel,
                    &client_id,
                    &text,
                    &attachment_ids,
                    &spoiler_attachment_ids,
                    (thread_root_id.as_deref(), broadcast),
                    reply_to_id.as_deref(),
                    gif.as_ref(),
                    suppress_embeds,
                )
                .map_err(|error| SendFailure {
                    status: error.status.map(|status| status.as_u16()),
                    message: error.to_string(),
                    code: error.code,
                }),
        },
        Command::Typing {
            token,
            chat_token,
            channel,
            typing,
        } => {
            let _ = api.typing(token.as_deref(), &chat_token, &channel, typing);
            return;
        }
        Command::React {
            generation,
            token,
            chat_token,
            channel,
            message,
            emoji,
            active,
        } => {
            let result = api
                .react(
                    token.as_deref(),
                    &chat_token,
                    &channel,
                    &message,
                    &emoji,
                    active,
                )
                .map_err(|error| SendFailure {
                    status: error.status.map(|status| status.as_u16()),
                    message: error.to_string(),
                    code: error.code,
                });
            let added = active && result.is_ok();
            send(
                events,
                host,
                Event::Reacted {
                    generation,
                    channel,
                    message,
                    emoji,
                    active,
                    result,
                },
            );
            let Some(token) = token.filter(|_| added) else {
                return;
            };
            let Ok(account) = api.me(&token) else {
                return;
            };
            Event::QuickReactions {
                quick: account.quick_reactions(),
                token,
            }
        }
        Command::LoadReactors {
            generation,
            token,
            channel,
            message,
            revision,
        } => Event::Reactors {
            generation,
            result: api
                .reactors(token.as_deref(), &channel, &message)
                .map_err(|error| error.to_string()),
            channel,
            message,
            revision,
        },
        Command::Pin {
            generation,
            token,
            chat_token,
            channel,
            message,
            active,
        } => Event::Pinned {
            generation,
            channel: channel.clone(),
            message: message.clone(),
            active,
            result: api
                .pin(token.as_deref(), &chat_token, &channel, &message, active)
                .map_err(|error| SendFailure {
                    status: error.status.map(|status| status.as_u16()),
                    message: error.to_string(),
                    code: error.code,
                }),
        },
        Command::EditMessage {
            generation,
            request,
            token,
            chat_token,
            original,
            text,
            attachments,
            gif,
        } => Event::EditSnapshot {
            generation,
            request,
            channel: original.channel_id.clone(),
            message: original.id.clone(),
            reloaded: false,
            result: api
                .edit_message(
                    token.as_deref(),
                    &chat_token,
                    &original,
                    &text,
                    attachments.as_deref(),
                    gif.as_ref().map(|next| next.as_ref()),
                )
                .map(Box::new)
                .map_err(|error| error.to_string()),
        },
        Command::DeleteMessage {
            generation,
            request,
            token,
            chat_token,
            channel,
            message,
        } => Event::Deleted {
            generation,
            request,
            channel: channel.clone(),
            message: message.clone(),
            result: api
                .delete_message(token.as_deref(), &chat_token, &channel, &message)
                .map(Box::new)
                .map_err(|error| error.to_string()),
        },
        Command::ReloadMessage {
            generation,
            request,
            token,
            channel,
            message,
        } => Event::EditSnapshot {
            generation,
            request,
            channel: channel.clone(),
            message: message.clone(),
            reloaded: true,
            result: api
                .load_message(token.as_deref(), &channel, &message)
                .map(Box::new)
                .map_err(|error| error.to_string()),
        },
        Command::MessageVersions {
            generation,
            request,
            token,
            channel,
            message,
            before,
        } => Event::MessageVersions {
            generation,
            request,
            channel: channel.clone(),
            message: message.clone(),
            result: api
                .message_versions(token.as_deref(), &channel, &message, before)
                .map_err(|error| error.to_string()),
        },
        Command::Admin {
            generation,
            token,
            operation,
        } => Event::Admin {
            generation,
            result: execute_admin(api, &token, operation).map_err(|error| error.to_string()),
        },
        Command::Roles {
            epoch,
            request,
            token,
            space,
            operation,
        } => Event::Roles {
            epoch,
            request,
            result: execute_roles(api, &token, &space, operation)
                .map_err(|error| error.to_string()),
            space,
        },
        Command::Logout { generation, token } => Event::LoggedOut {
            generation,
            result: api.logout(&token).map_err(|error| error.to_string()),
        },
        Command::Connect { .. }
        | Command::StopGateway
        | Command::WatchPresence { .. }
        | Command::StartNotifications { .. }
        | Command::StopNotifications
        | Command::Activity
        | Command::PersistCredential { .. }
        | Command::ClearCredential { .. } => return,
    };
    send(events, host, event);
}

fn execute_account(api: &Api, token: &str, operation: AccountOperation) -> AccountResult {
    let text = |error: crate::api::ApiError| error.to_string();
    match operation {
        AccountOperation::LoadBlocks => {
            AccountResult::Blocks(api.blocks(token).map(|value| value.blocks).map_err(text))
        }
        AccountOperation::SetBlock {
            account,
            blocked,
            request,
        } => AccountResult::Block {
            result: api.set_block(token, &account.id, blocked).map_err(text),
            account,
            blocked,
            request,
        },
        AccountOperation::InviteToSpace {
            space,
            username,
            user,
            request,
        } => AccountResult::Invitation {
            result: api
                .add_member(token, &space.id, None, &username)
                .map_err(text),
            space,
            user,
            request,
        },
        AccountOperation::Accept(id) => AccountResult::Accepted {
            result: api.accept_direct(token, &id).map_err(text),
            id,
        },
        AccountOperation::Decline(id) => AccountResult::Declined {
            result: api.decline_direct(token, &id).map_err(text),
            id,
        },
        AccountOperation::LoadPrivacy => AccountResult::Privacy(
            api.privacy(token)
                .map(|value| value.direct_messages)
                .map_err(text),
        ),
        AccountOperation::SavePrivacy { value, previous } => AccountResult::PrivacySaved {
            previous,
            result: api
                .save_privacy(token, &value)
                .map(|value| value.direct_messages)
                .map_err(text),
        },
        AccountOperation::LoadTypingStatus => {
            AccountResult::TypingStatus(api.typing_status(token).map_err(text))
        }
        AccountOperation::SaveTypingStatus(status) => {
            AccountResult::TypingStatusSaved(api.save_typing_status(token, &status).map_err(text))
        }
        AccountOperation::LoadNotifications { revision } => AccountResult::Notifications {
            revision,
            result: api
                .notification_settings(token)
                .inspect(crate::os_notifications::follow_pause)
                .map_err(text),
        },
        AccountOperation::SaveNotifications { scope, change } => {
            let result = match (&scope, &change) {
                (Scope::Account, Change::Pause(until)) => api
                    .save_paused_until(token, until.as_deref())
                    .inspect(crate::os_notifications::follow_pause)
                    .map(Saved::Settings),
                (
                    Scope::Account,
                    Change::Status {
                        presence,
                        paused_until,
                    },
                ) => api
                    .save_status(token, *presence, paused_until.as_deref())
                    .inspect(crate::os_notifications::follow_pause)
                    .map(Saved::Settings),
                (Scope::Account, Change::VoiceStarted(Some(enabled))) => api
                    .save_voice_started(token, *enabled)
                    .inspect(crate::os_notifications::follow_pause)
                    .map(Saved::Settings),
                (Scope::Account, Change::Level(Some(level))) => api
                    .save_notification_level(token, *level)
                    .inspect(crate::os_notifications::follow_pause)
                    .map(Saved::Settings),
                _ => api
                    .save_notification_override(token, &scope, &change)
                    .map(Saved::Override),
            };
            AccountResult::NotificationsSaved {
                scope,
                result: result.map_err(text),
            }
        }
        AccountOperation::LoadInviteLinks { space, request } => AccountResult::InviteLinks {
            result: api.invite_links(token, &space).map_err(text),
            space,
            request,
        },
        AccountOperation::EnsureDefaultInviteLink {
            space,
            channel,
            request,
        } => AccountResult::DefaultInviteLink {
            result: api
                .default_invite_link(token, &space, channel.as_deref())
                .map_err(text),
            space,
            request,
        },
        AccountOperation::RegenerateInviteLink {
            space,
            code,
            request,
        } => AccountResult::DefaultInviteLink {
            result: api
                .regenerate_invite_link(token, &space, &code)
                .map_err(text),
            space,
            request,
        },
        AccountOperation::CreateInviteLink {
            space,
            request,
            channel,
            max_age,
            max_uses,
        } => AccountResult::InviteLinkCreated {
            result: api
                .create_invite_link(token, &space, channel.as_deref(), max_age, max_uses)
                .map_err(text),
            space,
            request,
        },
        AccountOperation::RevokeInviteLink {
            space,
            code,
            request,
        } => AccountResult::InviteLinkRevoked {
            result: api.revoke_invite_link(token, &space, &code).map_err(text),
            space,
            code,
            request,
        },
        AccountOperation::VanityLink {
            space,
            request,
            change,
        } => AccountResult::VanityLink {
            result: match change {
                None => api.vanity_link(token, &space),
                Some(None) => api.remove_vanity_link(token, &space).map(|()| None),
                Some(Some(code)) => api.set_vanity_link(token, &space, &code).map(Some),
            }
            .map_err(text),
            space,
            request,
        },
        AccountOperation::JoinChannel { space, channel } => AccountResult::JoinChannel {
            result: api
                .set_join_channel(token, &space, channel.as_deref())
                .map_err(text),
            space,
        },
        AccountOperation::LoadOfficialSpace => {
            AccountResult::OfficialSpace(api.official_space(token).map_err(text))
        }
        AccountOperation::JoinOfficialSpace => {
            AccountResult::OfficialSpaceJoined(api.join_official_space(token).map_err(text))
        }
        AccountOperation::DismissOfficialSpace => {
            AccountResult::OfficialSpaceDismissed(api.dismiss_official_space(token).map_err(text))
        }
        AccountOperation::LoadMemberPage {
            space,
            after,
            query,
        } => AccountResult::MemberPage {
            result: api
                .member_page(token, &space, after.as_deref(), query.as_deref())
                .map_err(text),
            space,
            after,
            query,
        },
        AccountOperation::PreviewInvite { request, code } => AccountResult::InvitePreview {
            request,
            result: api.invite_preview(Some(token), &code).map_err(text),
        },
        AccountOperation::JoinInvite { request, code } => AccountResult::InviteJoined {
            request,
            result: api.join_invite(token, &code).map_err(text),
        },
        AccountOperation::Group { id, change } => AccountResult::Group {
            result: match &change {
                GroupChange::Rename(name) => {
                    api.rename_group(token, &id, name.as_deref()).map(Some)
                }
                GroupChange::Add(usernames) => {
                    api.add_group_members(token, &id, usernames).map(Some)
                }
                GroupChange::Remove(account) => {
                    api.remove_group_member(token, &id, account).map(|()| None)
                }
            }
            .map_err(text),
            id,
            change,
        },
    }
}

fn execute_roles(
    api: &Api,
    token: &str,
    space: &str,
    operation: RolesOperation,
) -> Result<RolesResult, crate::api::ApiError> {
    let saved = |role: Option<String>| -> Result<RolesResult, crate::api::ApiError> {
        Ok(RolesResult::Saved {
            role,
            detail: Box::new(api.space(token, space)?),
        })
    };
    match operation {
        RolesOperation::CreateRole {
            name,
            color,
            template,
        } => {
            let role = api.create_role(token, space, &name, color, None, template.as_deref())?;
            saved(Some(role.id))
        }
        RolesOperation::UpdateRole {
            role,
            name,
            color,
            permissions,
        } => {
            api.update_role(token, space, &role, name.as_deref(), color, permissions)?;
            saved(Some(role))
        }
        RolesOperation::DeleteRole { role } => {
            api.delete_role(token, space, &role)?;
            saved(None)
        }
        RolesOperation::OrderRoles { roles } => {
            api.order_roles(token, space, &roles)?;
            saved(None)
        }
        RolesOperation::SetMemberRoles { member, roles } => {
            let role_ids = api.set_member_roles(token, space, &member, &roles)?;
            Ok(RolesResult::MemberRoles {
                member,
                role_ids,
                detail: Box::new(api.space(token, space)?),
            })
        }
        RolesOperation::LoadOverwrites { channel } => Ok(RolesResult::Overwrites {
            overwrites: api.overwrites(token, space, &channel)?,
            channel,
        }),
        RolesOperation::SetOverwrite {
            channel,
            kind,
            id,
            allow,
            deny,
        } => {
            if allow == 0 && deny == 0 {
                api.delete_overwrite(token, space, &channel, kind, &id)?;
            } else {
                api.set_overwrite(token, space, &channel, kind, &id, allow, deny)?;
            }
            Ok(RolesResult::Overwrites {
                overwrites: api.overwrites(token, space, &channel)?,
                channel,
            })
        }
        RolesOperation::LoadAudit {
            before,
            action,
            channel_id,
        } => Ok(RolesResult::Audit {
            page: api.audit_log(
                token,
                space,
                before.as_deref(),
                action.as_deref(),
                channel_id.as_deref(),
            )?,
            before,
        }),
    }
}

fn execute_admin(
    api: &Api,
    token: &str,
    operation: AdminOperation,
) -> Result<AdminResult, crate::api::ApiError> {
    Ok(match operation {
        AdminOperation::CreateSpace { name } => {
            AdminResult::SpaceCreated(api.create_space(token, &name)?)
        }
        AdminOperation::UpdateSpace { space, name } => {
            AdminResult::SpaceUpdated(api.update_space(token, &space, &name)?)
        }
        AdminOperation::DeleteSpace { space } => {
            api.delete_space(token, &space)?;
            AdminResult::SpaceDeleted(space)
        }
        AdminOperation::OrderSpaces { spaces } => {
            api.order_spaces(token, &spaces)?;
            AdminResult::SpacesOrdered
        }
        AdminOperation::LeaveSpace { space, member } => {
            api.remove_member(token, &space, None, &member)?;
            AdminResult::SpaceLeft(space)
        }
        AdminOperation::CreateChannel {
            space,
            name,
            private,
            category,
        } => AdminResult::ChannelCreated(api.create_channel(
            token,
            &space,
            &name,
            private,
            category.as_deref(),
        )?),
        AdminOperation::SaveCategory {
            space,
            category,
            name,
            emoji,
        } => {
            api.save_category(token, &space, category.as_deref(), &name, emoji.as_deref())?;
            AdminResult::Categories(Box::new(api.space(token, &space)?))
        }
        AdminOperation::DeleteCategory { space, category } => {
            api.delete_category(token, &space, &category)?;
            AdminResult::Categories(Box::new(api.space(token, &space)?))
        }
        AdminOperation::SetChannelCategory {
            space,
            channel,
            category,
        } => {
            api.set_channel_category(token, &space, &channel, category.as_deref())?;
            AdminResult::Categories(Box::new(api.space(token, &space)?))
        }
        AdminOperation::UpdateChannel {
            space,
            channel,
            name,
            private,
        } => AdminResult::ChannelUpdated(
            api.update_channel(token, &space, &channel, &name, private)?,
        ),
        AdminOperation::DeleteChannel { space, channel } => {
            api.delete_channel(token, &space, &channel)?;
            AdminResult::ChannelDeleted(channel)
        }
        AdminOperation::LoadMembers { space, channel } => {
            let response = api.members(token, &space, channel.as_deref())?;
            AdminResult::Members {
                channel,
                members: response.members,
                invitations: response.invitations,
            }
        }
        AdminOperation::LoadInvitations { space } => {
            AdminResult::Invitations(api.invitations(token, &space)?.members)
        }
        AdminOperation::CancelInvitation { space, user } => {
            api.cancel_invitation(token, &space, &user)?;
            AdminResult::InvitationCancelled(user)
        }
        AdminOperation::AcceptInvitation { space } => {
            AdminResult::InvitationAccepted(api.accept_invitation(token, &space)?)
        }
        AdminOperation::DeclineInvitation { space } => {
            api.decline_invitation(token, &space)?;
            AdminResult::InvitationDeclined(space)
        }
        AdminOperation::AddMember {
            space,
            channel,
            username,
        } => {
            let member = api.add_member(token, &space, channel.as_deref(), &username)?;
            match channel {
                Some(channel) => AdminResult::MemberAdded {
                    channel: Some(channel),
                    member,
                },
                None => AdminResult::InvitationCreated(member),
            }
        }
        AdminOperation::RemoveMember {
            space,
            channel,
            member,
        } => {
            api.remove_member(token, &space, channel.as_deref(), &member)?;
            AdminResult::MemberRemoved { channel, member }
        }
        AdminOperation::JoinChannel { space, channel } => AdminResult::ChannelMembership {
            detail: {
                api.join_channel(token, &space, &channel)?;
                Box::new(api.space(token, &space)?)
            },
            channel,
            joined: true,
        },
        AdminOperation::LeaveChannel { space, channel } => {
            api.leave_channel(token, &space, &channel)?;
            AdminResult::ChannelLeft(channel)
        }
        AdminOperation::AcceptChannelInvitation { space, channel } => {
            AdminResult::ChannelMembership {
                detail: {
                    api.accept_channel_invitation(token, &space, &channel)?;
                    Box::new(api.space(token, &space)?)
                },
                channel,
                joined: true,
            }
        }
        AdminOperation::DeclineChannelInvitation { space, channel } => {
            api.decline_channel_invitation(token, &space, &channel)?;
            AdminResult::ChannelInvitationDeclined(channel)
        }
    })
}

/// A new session's spaces and DMs, requested together.
fn launch_lists(
    api: &Api,
    token: &str,
) -> (
    Result<Spaces, String>,
    Result<Vec<DirectConversation>, String>,
) {
    std::thread::scope(|scope| {
        let directs = scope.spawn(|| {
            api.direct_conversations(token)
                .map(|value| value.conversations)
                .map_err(|error| error.to_string())
        });
        let spaces = api.spaces(token).map_err(|error| error.to_string());
        (spaces, directs.join().expect("DM request"))
    })
}

fn send(events: &Sender<Event>, host: &impl Host, event: Event) {
    let _ = events.send(event);
    host.wake();
}

pub fn current(
    generation: u64,
    expected: u64,
    event_channel: Option<&str>,
    selected: Option<&str>,
) -> bool {
    generation == expected && event_channel.is_none_or(|channel| Some(channel) == selected)
}

#[cfg(test)]
mod tests {
    use super::{advance_generation, current};

    #[test]
    fn people_load_with_the_account_bearer() {
        use std::io::{BufRead, BufReader, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api =
            crate::api::Api::new(&format!("http://{}", server.local_addr().unwrap())).unwrap();
        let worker = std::thread::spawn(move || {
            let (stream, _) = server.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(2)))
                .unwrap();
            let mut reader = BufReader::new(stream);
            let mut request = String::new();
            reader.read_line(&mut request).unwrap();
            assert_eq!(request, "GET /api/people HTTP/1.1\r\n");
            let mut authorized = false;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                authorized |= line.eq_ignore_ascii_case("authorization: Bearer account\r\n");
                if line == "\r\n" {
                    break;
                }
            }
            assert!(authorized);
            let body = r#"{"people":[{"id":"user00000001","username":"alex","displayName":"Alex","avatarId":null}]}"#;
            write!(reader.get_mut(), "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        });
        let (events, receiver) = std::sync::mpsc::channel();
        super::execute(
            &api,
            super::Command::LoadPeople {
                generation: 7,
                token: "account".into(),
            },
            &events,
            &crate::host::Quiet,
        );
        let super::Event::PeopleLoaded { generation, result } = receiver.recv().unwrap() else {
            panic!("expected people");
        };
        assert_eq!(generation, 7);
        assert_eq!(result.unwrap()[0].username, "alex");
        worker.join().unwrap();
    }

    #[test]
    fn navigation_rechecks_access_and_prepares_requested_channel_not_first() {
        use std::io::{BufRead, BufReader, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api =
            crate::api::Api::new(&format!("http://{}", server.local_addr().unwrap())).unwrap();
        let worker = std::thread::spawn(move || {
            let detail = r#"{"space":{"id":"s","name":"Space","ownerId":"owner"},"channels":[{"id":"first","spaceId":"s","name":"first","private":false},{"id":"second","spaceId":"s","name":"second","private":true}],"members":[]}"#;
            // The requested channel's history is fetched beside the space
            // detail, so requests are matched by path, not arrival order.
            let mut expected = vec![
                ("GET /api/spaces/s", detail),
                (
                    "GET /api/chat/channels/second/messages",
                    r#"{"space":{"id":"s","name":"Space"},"channel":{"id":"second","name":"second"},"messages":[],"cursor":"0","hasMore":false}"#,
                ),
                (
                    "POST /api/chat/session",
                    r#"{"token":"chat","author":{"id":"u","name":"User","isGuest":false}}"#,
                ),
                ("GET /api/spaces/s", detail),
                ("GET /api/spaces/s", detail),
                (
                    "GET /api/chat/channels/revoked/messages",
                    r#"{"space":{"id":"s","name":"Space"},"channel":{"id":"revoked","name":"revoked"},"messages":[],"cursor":"0","hasMore":false}"#,
                ),
            ];
            while !expected.is_empty() {
                let (stream, _) = server.accept().unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(2)))
                    .unwrap();
                let mut reader = BufReader::new(stream);
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                let index = expected
                    .iter()
                    .position(|(path, _)| request == format!("{path} HTTP/1.1\r\n"))
                    .unwrap_or_else(|| panic!("unexpected request {request:?}"));
                let (_, body) = expected.remove(index);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                }
                write!(reader.get_mut(), "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        let prepared = super::prepare_navigation(
            &api,
            Some("account"),
            Some("s"),
            Some("second"),
            "User",
            None,
            false,
            None,
        )
        .unwrap();
        assert_eq!(prepared.detail.unwrap().space.id, "s");
        let mut warm = prepared.conversation.unwrap().0;
        assert_eq!(warm.channel.id, "second");
        warm.channel.id = "revoked".into();
        let failure = super::prepare_navigation(
            &api,
            Some("account"),
            Some("s"),
            Some("revoked"),
            "User",
            Some(warm),
            false,
            None,
        )
        .err()
        .unwrap();
        assert!(failure.access_denied);
        assert!(!failure.space_access_denied);
        let speculative =
            super::prefetch_navigation(&api, Some("account"), Some("s"), Some("revoked"));
        assert!(
            speculative.err().unwrap().access_denied,
            "an explicit revoked target must not fall back to the first channel"
        );
        worker.join().unwrap();
    }

    #[test]
    fn the_landing_channel_history_is_asked_for_beside_the_space_detail() {
        use std::io::{BufRead, BufReader, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api =
            crate::api::Api::new(&format!("http://{}", server.local_addr().unwrap())).unwrap();
        let worker = std::thread::spawn(move || {
            let detail = r#"{"space":{"id":"s","name":"Space","ownerId":"owner"},"channels":[{"id":"first","spaceId":"s","name":"first","private":false,"joined":true},{"id":"saved","spaceId":"s","name":"saved","private":false,"joined":true}],"members":[]}"#;
            let history = r#"{"space":{"id":"s","name":"Space"},"channel":{"id":"saved","name":"saved"},"messages":[],"cursor":"0","hasMore":false}"#;
            let session = r#"{"token":"chat","author":{"id":"u","name":"User","isGuest":false}}"#;
            // All three requests must arrive before any is answered: a client
            // that waited for the detail first would time out here.
            server.set_nonblocking(true).unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            let mut open = Vec::new();
            while open.len() < 3 {
                match server.accept() {
                    Ok((stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        let mut reader = BufReader::new(stream);
                        let mut line = String::new();
                        reader.read_line(&mut line).unwrap();
                        loop {
                            let mut header = String::new();
                            reader.read_line(&mut header).unwrap();
                            if header == "\r\n" {
                                break;
                            }
                        }
                        open.push((line, reader));
                    }
                    Err(_) if std::time::Instant::now() < deadline => {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(error) => panic!("only {} request(s) in parallel: {error}", open.len()),
                }
            }
            let mut lines = Vec::new();
            for (line, mut reader) in open {
                let body = if line.starts_with("GET /api/spaces/s ") {
                    detail
                } else if line.starts_with("POST /api/chat/session ") {
                    session
                } else {
                    history
                };
                write!(reader.get_mut(), "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                lines.push(line);
            }
            lines.sort();
            lines
        });
        let prepared = super::prepare_navigation(
            &api,
            Some("account"),
            Some("s"),
            None,
            "User",
            None,
            false,
            Some("saved"),
        )
        .unwrap();
        let (history, session) = prepared.conversation.unwrap();
        assert_eq!(history.channel.id, "saved");
        assert_eq!(session.unwrap().token, "chat");
        assert_eq!(
            worker.join().unwrap(),
            [
                "GET /api/chat/channels/saved/messages HTTP/1.1\r\n",
                "GET /api/spaces/s HTTP/1.1\r\n",
                "POST /api/chat/session HTTP/1.1\r\n",
            ]
        );
    }

    /// A tiny HTTP server answering each expected request line in order.
    type Bodies = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

    /// Also collects request bodies.
    fn serve(
        exchanges: Vec<(&'static str, &'static str, &'static str)>,
    ) -> (crate::api::Api, std::thread::JoinHandle<()>, Bodies) {
        let bodies = Bodies::default();
        let received = bodies.clone();
        use std::io::{BufRead, BufReader, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api =
            crate::api::Api::new(&format!("http://{}", server.local_addr().unwrap())).unwrap();
        let worker = std::thread::spawn(move || {
            for (path, status, body) in exchanges {
                let (stream, _) = server.accept().unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(2)))
                    .unwrap();
                let mut reader = BufReader::new(stream);
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                assert_eq!(request, format!("{path} HTTP/1.1\r\n"));
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                    if line == "\r\n" {
                        break;
                    }
                }
                let mut sent = vec![0; length];
                std::io::Read::read_exact(&mut reader, &mut sent).unwrap();
                if !sent.is_empty() {
                    received
                        .lock()
                        .unwrap()
                        .push(String::from_utf8(sent).unwrap());
                }
                write!(reader.get_mut(), "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        (api, worker, bodies)
    }

    #[test]
    fn visits_open_a_space_channel_by_id_and_other_navigation_still_refuses_it() {
        let channel = r#"{"space":{"id":"space0000001","name":"Studio"},"channel":{"id":"chan00000001","name":"plans"},"messages":[],"pinnedMessages":[],"cursor":"4","hasMore":false,"visitor":true}"#;
        let session =
            r#"{"token":"chat","author":{"id":"u","name":"Jose","isGuest":false,"admin":true}}"#;
        let (api, worker, _bodies) = serve(vec![
            (
                "GET /api/chat/channels/chan00000001/messages",
                "200 OK",
                channel,
            ),
            ("POST /api/chat/session", "200 OK", session),
            (
                "GET /api/chat/channels/chan00000001/messages",
                "200 OK",
                channel,
            ),
        ]);
        let prepared = super::prepare_navigation(
            &api,
            Some("account"),
            None,
            Some("chan00000001"),
            "Jose",
            None,
            true,
            None,
        )
        .unwrap();
        assert!(prepared.detail.is_none());
        let (history, session) = prepared.conversation.unwrap();
        assert!(history.visitor);
        assert_eq!(history.space.name, "Studio");
        assert!(
            session.unwrap().author.admin,
            "visitors still get a chat session"
        );
        let refused = super::prepare_navigation(
            &api,
            Some("account"),
            None,
            Some("chan00000001"),
            "Jose",
            None,
            false,
            None,
        );
        assert_eq!(
            refused.err().unwrap().message,
            "Couldn\u{2019}t open this conversation."
        );
        worker.join().unwrap();
    }

    #[test]
    fn channel_reads_go_out_once_a_second_with_the_newest_held() {
        let (api, server, bodies) = serve(vec![
            ("POST /api/spaces/s/channels/c/read", "200 OK", "{}"),
            ("POST /api/spaces/s/channels/c/read", "200 OK", "{}"),
        ]);
        let worker = super::Worker::new(api, crate::host::Quiet);
        let started = std::time::Instant::now();
        for seq in ["1", "2", "3"] {
            worker.send(super::Command::ReadChannel {
                epoch: 0,
                token: "account".into(),
                space: "s".into(),
                channel: "c".into(),
                seq: seq.into(),
            });
        }
        let mut read = Vec::new();
        while let Ok(event) = worker
            .events
            .recv_timeout(std::time::Duration::from_millis(2500))
        {
            if let super::Event::ChannelRead { seq, result, .. } = event {
                result.unwrap();
                read.push((seq, started.elapsed()));
            }
        }
        assert_eq!(read.len(), 2, "{read:?}");
        assert_eq!(read[0].0, "1");
        assert_eq!(read[1].0, "3", "the held read is the newest");
        assert!(read[1].1 >= std::time::Duration::from_secs(1));
        server.join().unwrap();
        assert_eq!(
            *bodies.lock().unwrap(),
            [r#"{"seq":"1"}"#, r#"{"seq":"3"}"#]
        );
    }

    #[test]
    fn feedback_waiting_count_survives_unread_poll_and_defaults_on_older_servers() {
        let (api, worker, _) = serve(vec![
            (
                "GET /api/spaces/unread",
                "200 OK",
                r#"{"spaces":[],"feedbackWaiting":12}"#,
            ),
            ("GET /api/spaces/unread", "200 OK", r#"{"spaces":[]}"#),
        ]);
        let (sender, receiver) = std::sync::mpsc::channel();
        for expected in [12, 0] {
            super::execute(
                &api,
                super::Command::LoadUnread {
                    epoch: 7,
                    revision: 3,
                    visit: None,
                    token: "account".into(),
                },
                &sender,
                &crate::host::Quiet,
            );
            match receiver.recv().unwrap() {
                super::Event::UnreadLoaded {
                    epoch: 7,
                    revision: 3,
                    visit: None,
                    result: Ok(unread),
                } => {
                    assert_eq!(unread.feedback_waiting, expected);
                    assert!(unread.spaces.is_empty());
                }
                _ => panic!("expected unread result"),
            }
        }
        worker.join().unwrap();
    }

    #[test]
    fn activity_inbox_loads_and_acknowledges_opaque_ids_without_accepting_invitations() {
        let (api, worker, bodies) = serve(vec![
            (
                "GET /api/notifications/inbox?filter=invitations&unread=true&cursor=a%2B%2F%3D%26%3F",
                "200 OK",
                r#"{"items":[],"nextCursor":"opaque","unreadCount":7}"#,
            ),
            (
                "POST /api/notifications/inbox/read",
                "200 OK",
                r#"{"unreadCount":6}"#,
            ),
        ]);
        let (sender, receiver) = std::sync::mpsc::channel();
        super::execute(
            &api,
            super::Command::LoadActivity {
                epoch: 4,
                request: 8,
                token: "account".into(),
                filter: crate::activity::Filter::Invitations,
                unread: true,
                cursor: Some("a+/=&?".into()),
                through: None,
                more: true,
            },
            &sender,
            &crate::host::Quiet,
        );
        assert!(
            matches!(receiver.recv().unwrap(), super::Event::ActivityLoaded { epoch: 4, request: 8, more: true, result: Ok(page) } if page.unread_count == 7)
        );
        let item: crate::activity::Item = serde_json::from_value(serde_json::json!({
            "id": "opaque:/item+1", "kind": "space.invitation", "actorName": "Test",
            "body": "Invitation", "createdAt": "now", "unread": true, "spaceId": "space0000001"
        }))
        .unwrap();
        // A grouped row's IDs all go in the one request.
        let mut second = item.clone();
        second.id = "opaque:/item+2".into();
        super::execute(
            &api,
            super::Command::ReadActivity {
                epoch: 4,
                token: "account".into(),
                items: vec![item, second],
            },
            &sender,
            &crate::host::Quiet,
        );
        assert!(
            matches!(receiver.recv().unwrap(), super::Event::ActivityRead { epoch: 4, result: Ok(read), .. } if read.unread_count == 6)
        );
        worker.join().unwrap();
        assert_eq!(
            bodies.lock().unwrap().as_slice(),
            [r#"{"ids":["opaque:/item+1","opaque:/item+2"]}"#]
        );
    }

    #[test]
    fn notification_refresh_crosses_displaced_pages_and_a_removed_oldest_row() {
        let (api, worker, _) = serve(vec![
            (
                "GET /api/notifications/inbox?filter=all&unread=true",
                "200 OK",
                r#"{"items":[{"id":"new","kind":"message","actorName":"Person","body":"New","createdAt":"2026-11-04T12:00:00Z","unread":true}],"nextCursor":"page2","unreadCount":3}"#,
            ),
            (
                "GET /api/notifications/inbox?filter=all&unread=true&cursor=page2",
                "200 OK",
                r#"{"items":[{"id":"displaced","kind":"message","actorName":"Person","body":"Displaced","createdAt":"2026-11-04T12:00:00Z","unread":true}],"nextCursor":"page3","unreadCount":3}"#,
            ),
            (
                "GET /api/notifications/inbox?filter=all&unread=true&cursor=page3",
                "200 OK",
                r#"{"items":[{"id":"past","kind":"message","actorName":"Person","body":"Past","createdAt":"2026-11-04T11:59:59Z","unread":true}],"nextCursor":"page4","unreadCount":3}"#,
            ),
        ]);
        let oldest = serde_json::from_value(serde_json::json!({
            "id":"removed", "kind":"message", "actorName":"Person", "body":"Removed",
            "createdAt":"2026-11-04T12:00:00Z", "unread":true
        }))
        .unwrap();
        let page = api
            .activity(
                "account",
                crate::activity::Filter::All,
                true,
                None,
                Some(&oldest),
            )
            .unwrap();
        assert_eq!(
            page.items
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            ["new", "displaced", "past"]
        );
        assert_eq!(page.next_cursor.as_deref(), Some("page4"));
        assert_eq!(page.unread_count, 3);
        worker.join().unwrap();
    }

    #[test]
    fn voice_activity_uses_the_member_endpoint_and_preserves_account_epoch() {
        let (api, worker, _) = serve(vec![(
            "GET /api/spaces/voice-activity",
            "200 OK",
            r#"{"spaceIds":["space-one","space-two"]}"#,
        )]);
        let (sender, receiver) = std::sync::mpsc::channel();
        super::execute(
            &api,
            super::Command::LoadVoiceActivity {
                epoch: 7,
                token: "account".into(),
            },
            &sender,
            &crate::host::Quiet,
        );
        match receiver.recv().unwrap() {
            super::Event::VoiceActivityLoaded {
                epoch: 7,
                result: Ok(ids),
            } => {
                assert_eq!(ids, ["space-one", "space-two"]);
            }
            _ => panic!("expected voice activity result"),
        }
        worker.join().unwrap();
    }

    #[test]
    fn feedback_pages_load_with_the_account_bearer_and_their_cursor() {
        let page = r#"{"reports":[{"id":"m2","messageId":"m2","threadRootId":"m1","createdAt":"2026-10-11T19:00:00Z","text":"@feedback hi","attachments":0,"reporter":{"id":"u1","username":"alice","displayName":"Alice","avatarId":3},"channel":{"id":"c1","name":"general","direct":false},"space":{"id":"s1","name":"Studio"},"replyCount":1,"answered":false}],"cursor":"41"}"#;
        let (api, worker, bodies) = serve(vec![
            ("GET /api/feedback", "200 OK", page),
            (
                "GET /api/feedback?before=41",
                "200 OK",
                r#"{"reports":[],"cursor":null}"#,
            ),
            (
                "GET /api/feedback",
                "404 Not Found",
                r#"{"error":"not found"}"#,
            ),
            (
                "GET /api/feedback?archived=true&before=7",
                "200 OK",
                r#"{"reports":[],"cursor":null}"#,
            ),
        ]);
        let (events, receiver) = std::sync::mpsc::channel();
        for (before, archived) in [
            (None, false),
            (Some("41".to_owned()), false),
            (None, false),
            (Some("7".to_owned()), true),
        ] {
            super::execute(
                &api,
                super::Command::LoadFeedback {
                    epoch: 2,
                    request: 5,
                    token: "account".into(),
                    before,
                    archived,
                },
                &events,
                &crate::host::Quiet,
            );
        }
        let mut results = receiver.try_iter().map(|event| match event {
            super::Event::FeedbackLoaded {
                epoch: 2,
                request: 5,
                result,
            } => result,
            _ => panic!("expected feedback"),
        });
        let first = results.next().unwrap().unwrap();
        assert_eq!(first.reports[0].place(), "#general · Studio");
        assert_eq!(first.cursor.as_deref(), Some("41"));
        let last = results.next().unwrap().unwrap();
        assert!(last.reports.is_empty() && last.cursor.is_none());
        assert!(results.next().unwrap().is_err(), "not on the team");
        assert!(results.next().unwrap().unwrap().reports.is_empty());
        worker.join().unwrap();
        assert!(bodies.lock().unwrap().is_empty());
    }

    #[test]
    fn archiving_puts_the_thread_and_reports_failures() {
        let (api, worker, bodies) = serve(vec![
            ("PUT /api/feedback/archive", "204 No Content", ""),
            (
                "PUT /api/feedback/archive",
                "404 Not Found",
                r#"{"error":"not found"}"#,
            ),
        ]);
        let (events, receiver) = std::sync::mpsc::channel();
        for archived in [true, false] {
            super::execute(
                &api,
                super::Command::ArchiveFeedback {
                    epoch: 3,
                    token: "account".into(),
                    channel: "chan00000001".into(),
                    thread_root: "msg000000001".into(),
                    archived,
                },
                &events,
                &crate::host::Quiet,
            );
        }
        let results: Vec<_> = receiver
            .try_iter()
            .map(|event| match event {
                super::Event::FeedbackArchived { epoch: 3, result } => result.is_ok(),
                _ => panic!("expected an archive result"),
            })
            .collect();
        assert_eq!(results, [true, false]);
        worker.join().unwrap();
        let bodies: Vec<serde_json::Value> = bodies
            .lock()
            .unwrap()
            .iter()
            .map(|body| serde_json::from_str(body).unwrap())
            .collect();
        assert_eq!(
            bodies,
            [
                serde_json::json!({"channelId": "chan00000001", "threadRootId": "msg000000001", "archived": true}),
                serde_json::json!({"channelId": "chan00000001", "threadRootId": "msg000000001", "archived": false}),
            ]
        );
    }

    #[test]
    fn speculative_navigation_only_performs_reads_and_creates_no_session() {
        use std::io::{BufRead, BufReader, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api =
            crate::api::Api::new(&format!("http://{}", server.local_addr().unwrap())).unwrap();
        let worker = std::thread::spawn(move || {
            let mut expected = vec![
                (
                    "GET /api/spaces/s",
                    r#"{"space":{"id":"s","name":"Space","ownerId":"owner"},"channels":[{"id":"c","spaceId":"s","name":"channel","private":true}],"members":[]}"#,
                ),
                (
                    "GET /api/chat/channels/c/messages",
                    r#"{"space":{"id":"s","name":"Space"},"channel":{"id":"c","name":"channel"},"messages":[],"cursor":"7","hasMore":false}"#,
                ),
            ];
            while !expected.is_empty() {
                let (stream, _) = server.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                let index = expected
                    .iter()
                    .position(|(path, _)| request == format!("{path} HTTP/1.1\r\n"))
                    .unwrap_or_else(|| panic!("unexpected request {request:?}"));
                let (_, body) = expected.remove(index);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                }
                write!(reader.get_mut(), "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        let read = super::prefetch_navigation(&api, Some("account"), Some("s"), Some("c")).unwrap();
        assert_eq!(read.history.unwrap().cursor, "7");
        worker.join().unwrap();
    }

    #[test]
    fn direct_prefetch_is_read_only_and_cached_navigation_does_not_read_history_again() {
        use std::io::{BufRead, BufReader, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api =
            crate::api::Api::new(&format!("http://{}", server.local_addr().unwrap())).unwrap();
        let worker = std::thread::spawn(move || {
            for (path, body) in [
                (
                    "GET /api/chat/channels/dm0000000001/messages",
                    r#"{"space":{"id":"","name":"Direct messages"},"channel":{"id":"dm0000000001","name":"Alpha","direct":true},"messages":[],"cursor":"9007199254740993","hasMore":true}"#,
                ),
                (
                    "POST /api/chat/session",
                    r#"{"token":"chat","author":{"id":"u","name":"User","isGuest":false}}"#,
                ),
            ] {
                let (stream, _) = server.accept().unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(2)))
                    .unwrap();
                let mut reader = BufReader::new(stream);
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                assert_eq!(request, format!("{path} HTTP/1.1\r\n"));
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                }
                write!(reader.get_mut(), "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        let read =
            super::prefetch_navigation(&api, Some("account"), None, Some("dm0000000001")).unwrap();
        assert!(read.detail.is_none());
        let first = super::prepare_navigation(
            &api,
            Some("account"),
            None,
            Some("dm0000000001"),
            "User",
            read.history,
            false,
            None,
        )
        .unwrap();
        let mut retained = first.conversation.unwrap().0;
        retained.cursor = "9007199254740994".into();
        let revisited = super::prepare_navigation(
            &api,
            Some("account"),
            None,
            Some("dm0000000001"),
            "User",
            Some(retained),
            false,
            None,
        )
        .unwrap();
        assert!(revisited.detail.is_none());
        let history = revisited.conversation.unwrap().0;
        assert_eq!(history.channel.id, "dm0000000001");
        assert_eq!(history.cursor, "9007199254740994");
        assert!(history.has_more);
        worker.join().unwrap();
    }

    #[test]
    fn voice_permission_checks_exact_history_target_before_replacement() {
        use std::io::{BufRead, BufReader, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api =
            crate::api::Api::new(&format!("http://{}", server.local_addr().unwrap())).unwrap();
        let worker = std::thread::spawn(move || {
            for (joined, status, history) in [
                (
                    true,
                    200,
                    r#"{"space":{"id":"s","name":"Space"},"channel":{"id":"c","name":"channel"},"messages":[],"cursor":"7","hasMore":false}"#,
                ),
                (
                    true,
                    200,
                    r#"{"space":{"id":"s","name":"Space"},"channel":{"id":"other","name":"channel"},"messages":[],"cursor":"7","hasMore":false}"#,
                ),
                (true, 403, r#"{"error":"Grant revoked"}"#),
                (
                    false,
                    200,
                    r#"{"space":{"id":"s","name":"Space"},"channel":{"id":"c","name":"channel"},"messages":[],"cursor":"7","hasMore":false}"#,
                ),
            ] {
                let detail = format!(
                    r#"{{"space":{{"id":"s","name":"Space","ownerId":"owner"}},"channels":[{{"id":"c","spaceId":"s","name":"channel","private":false,"joined":{joined}}}],"members":[]}}"#
                );
                let mut expected = vec![
                    ("/api/spaces/s", 200, detail.as_str()),
                    ("/api/chat/channels/c/messages", status, history),
                ];
                while !expected.is_empty() {
                    let (stream, _) = server.accept().unwrap();
                    let mut reader = BufReader::new(stream);
                    let mut request = String::new();
                    reader.read_line(&mut request).unwrap();
                    let index = expected
                        .iter()
                        .position(|(path, _, _)| request == format!("GET {path} HTTP/1.1\r\n"))
                        .unwrap_or_else(|| panic!("unexpected request {request:?}"));
                    let (_, status, body) = expected.remove(index);
                    let mut headers = String::new();
                    loop {
                        let mut line = String::new();
                        reader.read_line(&mut line).unwrap();
                        if line == "\r\n" {
                            break;
                        }
                        headers.push_str(&line);
                    }
                    assert!(
                        headers
                            .to_lowercase()
                            .contains("authorization: bearer permission-only\r\n")
                    );
                    write!(reader.get_mut(), "HTTP/1.1 {status} Response\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                }
            }
        });
        let (sender, receiver) = std::sync::mpsc::channel();
        for allowed in [true, false, false, false] {
            super::execute(
                &api,
                super::Command::CheckVoice {
                    request: 13,
                    voice_generation: 27,
                    token: "permission-only".into(),
                    space: "s".into(),
                    channel: "c".into(),
                },
                &sender,
                &crate::host::Quiet,
            );
            let super::Event::VoiceChecked {
                request,
                voice_generation,
                space,
                channel,
                result,
            } = receiver.recv().unwrap()
            else {
                panic!("missing permission result")
            };
            assert_eq!(
                (request, voice_generation, space.as_str(), channel.as_str()),
                (13, 27, "s", "c")
            );
            assert_eq!(result.is_ok(), allowed);
            if !allowed {
                assert!(result.unwrap_err().access_denied);
            }
        }
        worker.join().unwrap();
    }

    #[test]
    fn leave_space_removes_only_self_membership_and_propagates_denial() {
        use std::io::{BufRead, BufReader, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api =
            crate::api::Api::new(&format!("http://{}/", server.local_addr().unwrap())).unwrap();
        let worker = std::thread::spawn(move || {
            for denied in [false, true] {
                let (stream, _) = server.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                assert_eq!(
                    request,
                    "DELETE /api/spaces/space-a/members/self-b HTTP/1.1\r\n"
                );
                let mut headers = String::new();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    headers.push_str(&line);
                }
                assert!(
                    headers
                        .to_ascii_lowercase()
                        .contains("authorization: bearer fixture-token\r\n")
                );
                let response = if denied {
                    "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                } else {
                    "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n"
                };
                reader.get_mut().write_all(response.as_bytes()).unwrap();
            }
        });
        let leave = || {
            super::execute_admin(
                &api,
                "fixture-token",
                super::AdminOperation::LeaveSpace {
                    space: "space-a".into(),
                    member: "self-b".into(),
                },
            )
        };
        assert!(matches!(leave(), Ok(super::AdminResult::SpaceLeft(id)) if id == "space-a"));
        assert!(leave().is_err());
        worker.join().unwrap();
    }

    #[test]
    fn channel_join_routes_to_membership_then_refreshes_detail() {
        use std::io::{BufRead, BufReader, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api =
            crate::api::Api::new(&format!("http://{}", server.local_addr().unwrap())).unwrap();
        let worker = std::thread::spawn(move || {
            for (request_line, status, body) in [
                (
                    "POST /api/spaces/s/channels/c/membership",
                    200,
                    r#"{"id":"c","spaceId":"s","name":"lobby","private":false,"joined":true}"#,
                ),
                (
                    "GET /api/spaces/s",
                    200,
                    r#"{"space":{"id":"s","name":"Studio","ownerId":"owner"},"channels":[{"id":"c","spaceId":"s","name":"lobby","private":false,"joined":true}],"members":[],"channelInvitations":[]}"#,
                ),
                ("DELETE /api/spaces/s/channels/c/membership", 204, ""),
            ] {
                let (stream, _) = server.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert_eq!(line, format!("{request_line} HTTP/1.1\r\n"));
                loop {
                    line.clear();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                }
                write!(reader.get_mut(), "HTTP/1.1 {status} Response\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        let result = super::execute_admin(
            &api,
            "token",
            super::AdminOperation::JoinChannel {
                space: "s".into(),
                channel: "c".into(),
            },
        )
        .unwrap();
        assert!(
            matches!(result, super::AdminResult::ChannelMembership { detail, channel, joined: true } if channel == "c" && detail.channels[0].joined)
        );
        let result = super::execute_admin(
            &api,
            "token",
            super::AdminOperation::LeaveChannel {
                space: "s".into(),
                channel: "c".into(),
            },
        )
        .unwrap();
        assert!(
            matches!(result, super::AdminResult::ChannelLeft(channel) if channel == "c"),
            "Acknowledged leave must not depend on a second HTTP request"
        );
        worker.join().unwrap();
    }

    #[test]
    fn logout_and_channel_switch_isolate_late_results() {
        assert!(
            !current(4, 5, Some("old"), Some("old")),
            "pre-logout event must be discarded"
        );
        assert!(
            !current(5, 5, Some("old"), Some("new")),
            "old-channel event must be discarded"
        );
        assert!(current(5, 5, Some("new"), Some("new")));
    }

    #[test]
    fn stale_auth_cannot_overwrite_or_delete_newer_vault_generation() {
        let mut generation = 8;
        assert!(!advance_generation(&mut generation, 7));
        assert_eq!(generation, 8);
        assert!(advance_generation(&mut generation, 9));
        assert_eq!(generation, 9);
        assert!(!advance_generation(&mut generation, 8));
    }
}

/// Web's sign-in copy (`routes/login.tsx`); raw server messages are not shown.
pub fn login_error(error: &crate::api::ApiError) -> String {
    use reqwest::StatusCode;
    match error.status {
        Some(StatusCode::UNAUTHORIZED) if error.attempts_remaining == Some(0) => {
            "That code can no longer be used. Request a new one."
        }
        Some(StatusCode::UNAUTHORIZED) => {
            "That code is incorrect or expired. Request a new one if needed."
        }
        Some(StatusCode::BAD_REQUEST) => "Enter a valid email address.",
        Some(StatusCode::SERVICE_UNAVAILABLE) => {
            "Sign-in is temporarily unavailable. Please try again later."
        }
        _ => "Something went wrong. Please try again.",
    }
    .into()
}

/// `POST /api/auth/email/request`'s refusals: a limited requester (429) gets
/// no code and hears how long to wait.
pub fn code_request_error(error: &crate::api::ApiError) -> String {
    if error.status == Some(reqwest::StatusCode::TOO_MANY_REQUESTS) {
        crate::sign_in::too_many_codes(error.retry_after_seconds.map(Duration::from_secs))
    } else {
        login_error(error)
    }
}

/// Web's profile save copy (`account/ProfileForm.tsx`).
pub fn profile_error(error: &crate::api::ApiError) -> String {
    use reqwest::StatusCode;
    match error.status {
        Some(StatusCode::CONFLICT) if error.code.as_deref() == Some("profile_changed") => {
            "Your profile changed elsewhere. Your changes have not been saved."
        }
        Some(StatusCode::CONFLICT) => "That username is already taken.",
        Some(StatusCode::BAD_REQUEST) => "Check the username and display name requirements.",
        _ => "Your profile could not be saved. Please try again.",
    }
    .into()
}

#[cfg(test)]
mod login_copy_tests {
    use super::{code_request_error, login_error, profile_error};
    use crate::api::ApiError;
    use reqwest::StatusCode;

    fn error(status: StatusCode, attempts_remaining: Option<u64>) -> ApiError {
        ApiError {
            status: Some(status),
            message: "raw server text".into(),
            attempts_remaining,
            retry_after_seconds: None,
            code: None,
        }
    }

    #[test]
    fn sign_in_and_profile_errors_use_web_copy() {
        assert_eq!(
            login_error(&error(StatusCode::UNAUTHORIZED, Some(2))),
            "That code is incorrect or expired. Request a new one if needed."
        );
        assert_eq!(
            login_error(&error(StatusCode::UNAUTHORIZED, Some(0))),
            "That code can no longer be used. Request a new one."
        );
        assert_eq!(
            login_error(&error(StatusCode::SERVICE_UNAVAILABLE, None)),
            "Sign-in is temporarily unavailable. Please try again later."
        );
        assert_eq!(
            code_request_error(&ApiError {
                retry_after_seconds: Some(4 * 3600 + 12 * 60),
                ..error(StatusCode::TOO_MANY_REQUESTS, None)
            }),
            "Too many codes requested. Try again in 4h 12m."
        );
        assert_eq!(
            code_request_error(&error(StatusCode::SERVICE_UNAVAILABLE, None)),
            "Sign-in is temporarily unavailable. Please try again later."
        );
        assert_eq!(
            profile_error(&error(StatusCode::CONFLICT, None)),
            "That username is already taken."
        );
        assert_eq!(
            profile_error(&error(StatusCode::INTERNAL_SERVER_ERROR, None)),
            "Your profile could not be saved. Please try again."
        );
    }

    #[test]
    fn a_missing_jump_target_is_an_error_not_lost_access() {
        let not_found = |message: &str| {
            super::LoadError::from(ApiError {
                message: message.into(),
                ..error(StatusCode::NOT_FOUND, None)
            })
        };
        for missing in ["Message not found.", "Thread not found."] {
            let error = not_found(missing);
            assert!(!error.access_denied, "{missing}");
            assert_eq!(error.message, missing);
        }
        assert!(not_found("This channel is no longer available.").access_denied);
        assert!(super::LoadError::from(error(StatusCode::FORBIDDEN, None)).access_denied);
    }
}

#[cfg(test)]
mod outgoing_tests {
    use super::*;

    #[test]
    fn a_retry_repeats_the_send_and_only_refusals_are_final() {
        let outgoing = Outgoing {
            reply_to_id: Some("m1".into()),
            ..Outgoing::new("c1".into(), "hi".into())
        };
        let ids = |command: Command| match command {
            Command::Send {
                client_id,
                reply_to_id,
                ..
            } => (client_id, reply_to_id),
            _ => unreachable!(),
        };
        let first = ids(outgoing.command(1, None, "chat".into()));
        let again = ids(outgoing.command(2, None, "chat".into()));
        assert_eq!(first, again);
        assert_eq!(first.0, outgoing.client_id);
        assert_ne!(
            Outgoing::new("c1".into(), "hi".into()).client_id,
            outgoing.client_id
        );
        let failure = |status| SendFailure {
            status,
            message: String::new(),
            code: None,
        };
        assert!(failure(Some(403)).rejected());
        assert!(failure(Some(422)).rejected());
        assert!(
            !failure(None).rejected(),
            "a network drop has an unknown outcome"
        );
        assert!(!failure(Some(503)).rejected());
        assert!(!failure(Some(429)).rejected());
    }
}
