//! Real conversations through the shared client core's background worker
//! (`caper_client::worker`): restores the stored session, opens the
//! account's first space and its first joined channel, follows it live
//! through the gateway, and sends messages. Signs in by email code when
//! no session is stored. The server is `endpoint()`: production in release
//! builds, as in the egui client.
use crate::avatars::Face;
use crate::model::{self, Conversation, Person, Reaction, Span};
use caper_client::dates::{self, DateOrder};
use caper_client::notifications::{Change, STATUS_ERROR, Scope, Status};
use caper_client::reactions::{
    REACTOR_CACHE_LIMIT, Reacted, Reactions, ReactorCache, ReactorState,
};
use caper_client::state::{CallContext, Phase};
use caper_client::voice::{Voice, VoiceOperation};
use caper_client::worker as core_worker;
use caper_client::worker::{
    AccountOperation, AccountResult, AdminOperation, AdminResult, Command, Event, Worker,
};
use caper_client::{Host, api::Api, gateway, grouping, mentions, model as core, permissions};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Posted to the window when the worker has news; drained on the UI thread.
pub const WM_LIVE: u32 = WM_APP + 1;

/// A Do Not Disturb change that did not save, as every client words it.
pub const PAUSE_FAILED: &str = "That change wasn\u{2019}t saved. Try again.";

/// What a failed save of `change` says where Do Not Disturb's errors show.
fn pause_failure(change: &Change) -> Option<&'static str> {
    match change {
        Change::Pause(_) => Some(PAUSE_FAILED),
        Change::Status { .. } => Some(STATUS_ERROR),
        _ => None,
    }
}

/// What the worker asked of the window, applied on the UI thread (timers
/// and titles belong to the window's own thread).
#[derive(Default)]
pub struct Requests {
    pub wake_after: Option<Duration>,
    pub front: bool,
    pub title: Option<String>,
    /// A delayed wake requested while draining is consumed by that same
    /// drain, not another immediate WM_LIVE (Voice requests its release
    /// deadline every time it is read).
    draining: bool,
    /// Coalesces bursts of `PostMessageW(..., WM_LIVE)` into a single queued
    /// message until `drain_live` starts draining (mirroring Linux `Wakes`).
    posted: bool,
}

impl Requests {
    /// Takes pending UI requests while preserving `posted` / `draining` flags.
    pub fn take_actions(&mut self) -> Self {
        Self {
            wake_after: self.wake_after.take(),
            front: std::mem::take(&mut self.front),
            title: self.title.take(),
            draining: false,
            posted: false,
        }
    }
}

/// The window as the worker's host: coalesced wakes post `WM_LIVE`.
#[derive(Clone)]
pub struct WinHost {
    hwnd: isize,
    pub requests: Arc<Mutex<Requests>>,
}

impl WinHost {
    /// Clears the coalescing flag before draining so any wake arriving while
    /// draining posts another `WM_LIVE`.
    pub fn clear_pending(&self) {
        if let Ok(mut r) = self.requests.lock() {
            r.posted = false;
        }
    }

    fn post_raw(&self) {
        unsafe {
            let _ = PostMessageW(Some(HWND(self.hwnd as _)), WM_LIVE, WPARAM(0), LPARAM(0));
        }
    }

    fn post(&self) {
        let send = self
            .requests
            .lock()
            .map(|mut r| !std::mem::replace(&mut r.posted, true))
            .unwrap_or(true);
        if send {
            self.post_raw();
        }
    }

    fn request(&self, f: impl FnOnce(&mut Requests)) {
        let send = self
            .requests
            .lock()
            .map(|mut r| {
                f(&mut r);
                !std::mem::replace(&mut r.posted, true)
            })
            .unwrap_or(true);
        if send {
            self.post_raw();
        }
    }
}

impl Host for WinHost {
    fn wake(&self) {
        self.post();
    }

    fn wake_after(&self, delay: Duration) {
        let post = self
            .requests
            .lock()
            .map(|mut r| {
                r.wake_after = Some(r.wake_after.map_or(delay, |d| d.min(delay)));
                !r.draining
            })
            .unwrap_or(false);
        if post {
            self.post();
        }
    }

    fn bring_to_front(&self) {
        self.request(|r| r.front = true);
    }

    fn set_title(&self, title: String) {
        self.request(|r| r.title = Some(title));
    }
}

/// Ends the header's error for a send waiting to go again.
pub const RESEND_NOTE: &str = "Your message will be sent again when the connection returns.";

struct OutgoingSend {
    outgoing: core_worker::Outgoing,
    unconfirmed: bool,
    retry_attempts: usize,
    retry_at: Option<Instant>,
}

pub enum Update {
    /// Scheduled messages changed (`Live::scheduled`): the list, a
    /// conversation's time zones or the bar.
    Scheduled,
    /// A custom emoji request answered (`caper_client::custom_emoji`).
    Emoji(caper_client::custom_emoji::Outcome),
    /// A schedule was accepted: the composer clears if it still holds its
    /// text (and its reply, if it was one), and the scheduled list opens.
    ScheduledDone {
        channel: String,
        text: String,
        reply: Option<String>,
    },
    /// A change to one scheduled message was answered (`saved`: an
    /// edit's new text was accepted), so its row's buttons are back.
    ScheduledSettled {
        id: String,
        saved: bool,
    },
    /// Scheduling or changing a scheduled message failed, with why.
    ScheduleFailed(String),
    /// Draft sync (`caper_client::saved_drafts`, kept by the window): the
    /// profiles subscription is ready (startup and every reconnect), so
    /// failed saves go again and the server's drafts reload.
    DraftsReady,
    /// Another device's (or this one's echoed) draft, from `draft.updated`.
    Draft(caper_client::saved_drafts::ServerDraft),
    /// `GET /api/drafts`.
    ServerDrafts(Vec<caper_client::saved_drafts::ServerDraft>),
    /// Edit's download of a synced draft file (this key) finished: the
    /// editor opens on it.
    SyncedFileReady(u64),
    /// A draft save answered.
    DraftSaved(
        caper_client::saved_drafts::DraftSave,
        Result<caper_client::saved_drafts::ServerDraft, caper_client::saved_drafts::SaveFailure>,
    ),
    /// No stored session (or restoring it failed, with the reason): sign in.
    SignedOut(Option<String>),
    /// A sign-in code was emailed (the challenge), or why not.
    CodeRequested(Result<caper_client::sign_in::CodeChallenge, String>),
    /// The code was wrong, expired or used up, with attempts left.
    VerifyFailed(String, Option<u64>),
    /// Signed in: the account's spaces are loading.
    SignedIn,
    /// The spaces rail changed (joined or removed on another device, renamed,
    /// or reordered) without switching the open conversation.
    Spaces(Box<(Vec<model::Space>, Vec<String>)>),
    Loaded(Box<(Conversation, Ids)>),
    /// An older page arrived: the whole history again, the new messages
    /// first and the shown ones after them, unchanged.
    Older(Box<(Conversation, Ids)>),
    /// Loading older messages started, finished or failed.
    OlderState,
    /// The history around a message (View original): shown afresh with
    /// that message centred and highlighted.
    Context(Box<(Conversation, Ids)>, String),
    /// Newer messages after the shown window: the same history with them
    /// after the shown rows.
    Newer(Box<(Conversation, Ids)>),
    /// The server refused a send shown as a pending row: the history
    /// again without it.
    Unsent(Box<(Conversation, Ids)>),
    /// The server refused a send: restore its text to the channel or thread
    /// composer if still empty.
    RestoreDraft {
        text: String,
        thread: Option<String>,
    },
    /// A message already shown: scroll to it and highlight it.
    Focus(String),
    /// The read state arrived: the "New messages" divider goes above this
    /// shown message.
    Unread(String),
    /// Who reacted to a message loaded (for a chip's card).
    Reactors,
    /// Who is typing in the open conversation changed.
    Typing,
    /// The account's unread state changed: the rail's dots and mention
    /// counts and the sidebar's dots.
    Badges,
    /// The open DM's name or note changed (the DM list arrived).
    DirectHead,
    /// The New DM dialog's lookup `request` answered: who it found, or why
    /// not.
    DirectFound {
        request: u64,
        result: Result<core::Person, String>,
    },
    /// A DM you asked for opened (None), or why it couldn't.
    DirectCreated(Option<String>),
    /// Settings' account choices loaded, saved or failed.
    Settings,
    /// A notification was clicked: dialogs, settings and menus close over
    /// the conversation it opens.
    Notified,
    /// The notification inbox's rows, filters or unread count changed, or
    /// it closed to open one of its notifications.
    Inbox,
    /// The inbox's reply dialog sent (`true`: its field clears), reacted
    /// or failed.
    InboxReply(bool),
    /// Manage space's icon uploaded, was removed or failed.
    SpaceIcon,
    /// Another space's channels loaded for the open quick switcher.
    Switcher,
    Search,
    SearchHistory,
    /// Dictation `key`'s words, or the HTTP status of its failure.
    Dictated {
        key: u64,
        result: Result<String, Option<u16>>,
    },
    /// Voice changed: who is in a channel's voice, whether a channel can be
    /// joined, or your call's state.
    Voice,
    /// Who is speaking in your call changed (lightweight speaking-ring update).
    VoiceSpeaking,
    /// Something for the header's status line that leaves the sign-in
    /// screen alone (a toast that failed to show, say).
    Warning(String),
    /// A block asked for in the Block dialog finished: None once blocked,
    /// else why not.
    Blocked(Option<String>),
    /// A leave or an invitation's answer asked for in a dialog finished:
    /// None once done (another space or channel may be opening), else
    /// why not.
    Left(Option<String>),
    /// Joining the previewed channel failed: its bar shows why.
    Joining,
    /// The Join with invite link dialog's request `request` answered:
    /// the link's preview, None once joined (the space is opening), or
    /// why not.
    InviteLink {
        request: u64,
        result: Result<Option<caper_client::invites::InvitePreview>, String>,
    },
    /// A notification opened an invitation: its dialog shows.
    Invitation(Invitation),
    /// Invite people's link or invitation answer.
    InvitePeople(Box<crate::invite_people::Answer>),
    /// A new private channel's settings open, as on web.
    ChannelSettings(String),
    /// `space.permissions` reloaded the open space: its bits, roles and
    /// members changed.
    Permissions,
    /// A roles request (`Live::roles`) answered.
    Roles(u64, Box<RolesUpdate>),
    /// A category change saved: the sidebar's channels in their new order
    /// (`conversation`'s channels, categories and channel ids).
    Categories(Box<(Conversation, Ids)>),
    /// Your space or channel invitations changed: the rail and sidebar
    /// redraw.
    Invitations,
    /// The open thread's messages or state changed (or it closed): the
    /// pane rebuilds from `Live::thread_view`.
    Thread,
    /// A new message, or the latest state of a shown one (its reactions,
    /// text or deletion changed), whose row is then rebuilt.
    Message(Box<core::Message>),
    /// The reply to edit (or reload) request `request`: the message's new
    /// copy, or why it failed.
    Edited {
        request: u64,
        reloaded: bool,
        result: Result<Box<core::Message>, String>,
    },
    /// The reply to delete request `request`: None once deleted.
    Deleted(u64, Option<String>),
    /// Attachment images loaded or their URLs were refreshed: rows with
    /// attachments redraw.
    Media,
    /// An attachment to open in the browser or player, once its URL was
    /// refreshed.
    Open(String),
    /// The composer's files or whether uploads are available changed.
    Drafts,
    /// An edited replacement finished; the original survives any failure.
    AttachmentEdited(u64, Option<String>),
    /// A page of message `message`'s versions for request `request`, or
    /// why it failed (for its history).
    Versions {
        request: u64,
        message: String,
        result: Result<core::MessageVersions, String>,
    },
    /// The profile card changed; Some((person, clear_draft)) closes it.
    Profile(Option<(String, bool)>),
    /// Presence statuses for watched accounts in the open space.
    Presence(HashMap<String, model::Presence>),
    /// A large space's member list loaded a page or a search answered:
    /// the history rebuilt with them listed (`None` without a channel), and
    /// `Live::paging` changed.
    Members(Option<Box<(Conversation, Ids)>>),
    /// The gateway's state while not live ("Connecting…"); None once live.
    Connection(Option<String>),
    Failed(String),
    /// A send was confirmed: a waiting resend's note can go.
    SendConfirmed,
    /// The official Caper space's offer, or its answer.
    Official(crate::official::Answer),
}

/// What a roles request brought back, once the space it reloaded is kept
/// (`Live::detail`).
pub enum RolesUpdate {
    /// A role change saved; the role created or changed.
    Saved(Option<String>),
    MemberRoles {
        member: String,
        role_ids: Vec<String>,
    },
    Overwrites {
        channel: String,
        overwrites: Vec<core::Overwrite>,
    },
    Audit {
        before: Option<String>,
        page: core::AuditPage,
    },
    Failed(String),
}

fn invite_answer(answer: crate::invite_people::Answer) -> Update {
    Update::InvitePeople(Box::new(answer))
}

/// An invitation to answer: to a space, or to one of its private
/// channels.
#[derive(Clone)]
pub enum Invitation {
    Space(core::Space),
    Channel(core::ChannelInvitation),
}

/// How often invitations and memberships are read again (web's 15 s).
const MEMBERSHIP_EVERY: Duration = Duration::from_secs(15);
/// Marks the rail order's admin request in its generation (the worker
/// echoes it untouched), so its answer is not taken for a dialog's.
const ORDER_SPACES: u64 = 1 << 63;
const ORDER_FAILED: &str = "Couldn't save the new order of your spaces.";

/// A large space's member list (`Live::paging`, `caper_client::member_pages`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paging {
    /// A search shows: who the server found (account ids), `None` while it
    /// answers ("Searching…").
    pub found: Option<Option<HashSet<String>>>,
    /// Listed members nothing watches: under "More members", no status.
    pub unwatched: HashSet<String>,
    /// "Show more members", and whether a page loads.
    pub more: Option<bool>,
    /// Everyone in the space, for the heading.
    pub count: usize,
}

/// Server ids behind the displayed conversation.
#[derive(Clone, Default)]
pub struct Ids {
    /// Account id of each `Conversation::members` entry.
    pub members: Vec<String>,
    /// O(1) lookup from account id to index in `members`.
    member_index: HashMap<String, usize>,
    /// Id of each `Conversation::spaces` and `Conversation::channels` entry.
    pub spaces: Vec<String>,
    pub channels: Vec<String>,
    /// The open conversation's id (a channel or a DM), for its draft.
    pub open: Option<String>,
    /// The newest row's author and parsed local timestamp, for grouping.
    last: Option<(String, Option<chrono::DateTime<chrono::Local>>)>,
    /// Messages shown, so a send's reply and its gateway echo appear once.
    seen: HashSet<String>,
    /// Each shown message's index in `Conversation::messages`.
    pub rows: HashMap<String, usize>,
    /// The newest row's local day, for the next date divider.
    last_date: Option<chrono::NaiveDate>,
}

/// A timestamp's local day (its key) and divider label, as the egui client
/// formats them ("Thursday, November 5, 2026"), in `order`.
fn date_label(created_at: &str, order: DateOrder) -> Option<(String, String)> {
    let local = chrono::DateTime::parse_from_rfc3339(created_at)
        .ok()?
        .with_timezone(&chrono::Local);
    Some((
        local.format("%Y-%m-%d").to_string(),
        dates::long(local.date_naive(), order),
    ))
}

/// A pinned message's full date and time ("Nov 5, 2026 · 3:04 PM").
fn pinned_time(created_at: &str, order: DateOrder) -> Option<String> {
    let local = chrono::DateTime::parse_from_rfc3339(created_at)
        .ok()?
        .with_timezone(&chrono::Local);
    Some(format!(
        "{} · {}",
        dates::medium(local.date_naive(), order),
        dates::clock(&local)
    ))
}

/// Each shown message's date and time labels as they read now, by id: its
/// header time, its pinned time and its day divider. Taken before a date or
/// time format change so [`relabel_dates`] can find the old text.
pub type Labels = HashMap<String, [Option<String>; 3]>;

pub fn labels(c: &Conversation, created: &HashMap<String, String>) -> Labels {
    let now = chrono::Local::now();
    let order = dates::current();
    c.messages
        .iter()
        .filter_map(|shown| {
            let at = created.get(&shown.id)?;
            Some((
                shown.id.clone(),
                [
                    Some(grouping::header_time_at(at, now, order)),
                    pinned_time(at, order),
                    date_label(at, order).map(|(_, label)| label),
                ],
            ))
        })
        .collect()
}

/// Rewrites the dates and times `c` shows from `before` to the current
/// formats once one changes: each row's time and day divider whose text
/// still begins with the old label (edits and other suffixes stay).
/// `created` is each shown message's time by id.
pub fn relabel_dates(c: &mut Conversation, created: &HashMap<String, String>, before: &Labels) {
    let now = chrono::Local::now();
    let order = dates::current();
    let swap = |text: &mut String, old: &Option<String>, new: Option<String>| {
        if let (Some(old), Some(new)) = (old, new)
            && let Some(rest) = text.strip_prefix(old.as_str())
        {
            *text = format!("{new}{rest}");
            return true;
        }
        false
    };
    for shown in &mut c.messages {
        let (Some(at), Some([header, pinned, day])) =
            (created.get(&shown.id), before.get(&shown.id))
        else {
            continue;
        };
        shown.full_time = grouping::full_time(at);
        if !swap(
            &mut shown.time,
            header,
            Some(grouping::header_time_at(at, now, order)),
        ) {
            swap(&mut shown.time, pinned, pinned_time(at, order));
        }
        if let Some(date) = &mut shown.date {
            swap(date, day, date_label(at, order).map(|(_, label)| label));
        }
    }
}

impl Ids {
    /// Your sent message `id` takes over the row its pending copy showed
    /// in, keyed by its client message ID; false when none is shown.
    pub fn confirm(&mut self, client_id: &str, id: &str) -> bool {
        if client_id == id || self.rows.contains_key(id) {
            return false;
        }
        let Some(i) = self.rows.remove(client_id) else {
            return false;
        };
        self.seen.insert(id.to_owned());
        self.rows.insert(id.to_owned(), i);
        true
    }

    /// Where a new message goes: its author's index (one past the end for a
    /// new author, whom the caller adds) and whether it groups under the
    /// previous one, and the date divider above it when it starts a new
    /// local day. `None` when it is already shown.
    pub fn place(&mut self, m: &core::Message) -> Option<(usize, bool, Option<String>)> {
        self.place_parsed(m, dates::current())
            .map(|(author, grouped, date, _)| (author, grouped, date))
    }

    fn place_parsed(
        &mut self,
        m: &core::Message,
        order: DateOrder,
    ) -> Option<(
        usize,
        bool,
        Option<String>,
        Option<chrono::DateTime<chrono::Local>>,
    )> {
        const GROUP_WINDOW_MS: i64 = 5 * 60 * 1_000;
        if !self.seen.insert(m.id.clone()) {
            return None;
        }
        self.rows.insert(m.id.clone(), self.rows.len());
        if self.member_index.len() != self.members.len() {
            self.member_index = self
                .members
                .iter()
                .enumerate()
                .map(|(i, id)| (id.clone(), i))
                .collect();
        }
        let author = match self.member_index.get(&m.author.id).copied() {
            Some(index) => index,
            None => {
                let index = self.members.len();
                self.members.push(m.author.id.clone());
                self.member_index.insert(m.author.id.clone(), index);
                index
            }
        };
        let local = chrono::DateTime::parse_from_rfc3339(&m.created_at)
            .ok()
            .map(|dt| dt.with_timezone(&chrono::Local));
        // Replies and thread broadcasts keep their header, as in egui's history.
        let header = m.thread_root_id.is_some() || m.reply_to.is_some();
        // As in egui's history: a divider at the first message and at each
        // new local day; it also ends the group above.
        let day = local.map(|dt| dt.date_naive());
        let new_day = day.filter(|day| self.last_date != Some(*day));
        // Join announcements and call records never group with the messages around them.
        let system = caper_client::joins::is_join(m) || m.call.is_some();
        let grouped = !system
            && new_day.is_none()
            && !header
            && match (self.last.as_ref(), local) {
                (Some((prev_author, Some(prev_dt))), Some(dt)) if *prev_author == m.author.id => {
                    (dt - *prev_dt).num_milliseconds().abs() <= GROUP_WINDOW_MS
                        && prev_dt.date_naive() == dt.date_naive()
                }
                _ => false,
            };
        self.last = (!system).then(|| (m.author.id.clone(), local));
        let date = new_day.map(|day| {
            self.last_date = Some(day);
            dates::long(day, order)
        });
        Some((author, grouped, date, local))
    }
}

/// Shows `row` as `join`: "Ana joined the space." with their name emphasised,
/// keeping reactions, thread replies and pins so it behaves like a normal
/// message.
pub fn set_join(row: &mut model::Message, join: model::Join) {
    row.spans = vec![
        Span::Rich {
            text: join.name.clone(),
            style: crate::formatting::BOLD,
            mention: false,
            mention_color: None,
            href: None,
        },
        Span::Text(caper_client::joins::SUFFIX.into()),
    ];
    row.grouped = true;
    row.edited_inline = false;
    row.reply = None;
    row.thread_context = false;
    row.attachments.clear();
    row.embeds.clear();
    row.forward = None;
    row.links.clear();
    row.join = Some(join);
}

/// The open profile card's requests, as egui's `MentionCard` keeps them:
/// its send or open in flight and what it says, the invitation in flight,
/// and spaces already answered. Drafts and retries survive closing it.
#[derive(Default)]
pub struct CardState {
    pub person: String,
    pub sending: bool,
    pub status: Option<String>,
    pub error: Option<String>,
    pub choosing_space: bool,
    pub inviting: Option<(u64, String)>,
    pub invited: HashMap<String, &'static str>,
}

/// Recipient-scoped files and a failed write's exact payload. An uncertain
/// write cannot be edited into a different message under the same key.
#[derive(Default)]
pub struct ProfileDraft {
    pub files: Vec<caper_client::profile_dm::File>,
    pub retry: Option<Box<caper_client::profile_dm::Send>>,
    pub error: Option<String>,
}

/// What the call bar, the voice rows and the Audio test show
/// (`Live::receive_voice`), compared field by field rather than formatted.
#[derive(PartialEq)]
struct VoiceSeen {
    phase: Phase,
    audio: caper_client::state::AudioIntent,
    participants: Vec<(String, String, bool, bool)>,
    error: Option<String>,
    pending_join: Option<(String, u64, u64)>,
    microphone: caper_client::voice::MicrophoneState,
    microphone_error: Option<String>,
    speaker_testing: bool,
    speaker_failed: bool,
    inputs: Vec<(String, String)>,
    outputs: Vec<(String, String)>,
    preferences: caper_client::voice::Preferences,
    default_input: Option<String>,
    default_output: Option<String>,
    device_error: Option<String>,
    refreshing_devices: bool,
    microphone_lost: bool,
}

impl VoiceSeen {
    fn of(live: &Live) -> Self {
        let v = &live.voice;
        Self {
            phase: v.state.phase.clone(),
            audio: v.state.audio,
            participants: v
                .participants
                .iter()
                .map(|p| (p.id.clone(), p.name.clone(), p.muted, p.deafened))
                .collect(),
            error: v.error.clone(),
            pending_join: live.pending_join.clone(),
            microphone: v.microphone.clone(),
            microphone_error: v.microphone_error.clone(),
            speaker_testing: v.speaker_testing,
            speaker_failed: v.speaker_failed,
            inputs: v.inputs.clone(),
            outputs: v.outputs.clone(),
            preferences: v.preferences.clone(),
            default_input: v.default_input.clone(),
            default_output: v.default_output.clone(),
            device_error: v.device_error.clone(),
            refreshing_devices: v.refreshing_devices,
            microphone_lost: v.microphone_lost,
        }
    }
}

pub struct Live {
    worker: Worker<WinHost>,
    /// When input last reported activity, so the server's phone push hold
    /// sees this session as active (GTK's `active`).
    input_reported: std::time::Instant,
    /// Attachment images (the shared cache, as in egui), and whether one of
    /// its fetches finished since it was last polled.
    pub media: caper_client::media::Media<crate::files::D2d>,
    media_ready: Arc<std::sync::atomic::AtomicBool>,
    pub host: WinHost,
    generation: u64,
    /// The latest navigation; results for earlier ones are dropped.
    navigation: u64,
    token: Option<String>,
    name: String,
    spaces: Option<core::Spaces>,
    space: Option<String>,
    channel: Option<String>,
    chat_token: Option<String>,
    /// The signed-in author's public id, for "your" reactions.
    pub me: Option<String>,
    /// Who is typing in the open conversation, and your typing.
    pub typing: crate::typing::Typing,
    /// The open channel's history as the core keeps it: gateway messages,
    /// reactions and edits apply here in sequence, then reach the rows.
    /// Changed only through `timeline_mut`.
    timeline: core::Timeline,
    /// When `request_link_cards` last looked through the timeline; None
    /// once it changed.
    links_scanned: Option<Instant>,
    /// Your reactions not yet acknowledged, drawn over the server's counts
    /// (the shared queue: one request per message in flight).
    pub reactions: Reactions,
    /// Updates made on the UI thread (a reaction toggled), drained first.
    queued: Vec<Update>,
    /// An incoming DM call (`caper_client::calls::Ring`), and an accepted
    /// one waiting for its DM to load before it joins.
    pub ring: Option<caper_client::calls::Ring>,
    call_answer: Option<String>,
    /// Your edits and pin changes awaiting their reply, drawn over the
    /// server's copy (the core's projection, as in the egui client).
    mutations: core::MessageMutations,
    pending_pins: HashSet<String>,
    /// The last edit or delete request, so only its reply reaches a dialog.
    request: u64,
    /// The signed-in chat author (pins you make carry it).
    author: Option<core::Author>,
    /// The open space, for rebuilding the conversation after an older page.
    detail: Option<core::SpaceDetail>,
    /// The space currently being opened, so the rail glow starts moving at once.
    pending_space: Option<String>,
    /// Last joined channel opened in each space, restored when switching back.
    last_channel: HashMap<String, String>,
    /// A large space's member list past its first page, the members last
    /// watched by id, the search the list shows, and who the first page's
    /// presence says is online (`caper_client::member_pages`).
    member_pages: Option<caper_client::member_pages::MemberPages>,
    member_watch: Option<(String, Vec<String>)>,
    member_query: String,
    presence_first: HashMap<String, model::Presence>,
    /// The space ID `presence_first` belongs to, so switching spaces never shows stale statuses.
    presence_space: Option<String>,
    /// True while the gateway connection is live, driving your own online dot in the account bar.
    gateway_online: bool,
    /// Unread thread roots in the open channel (`root_id -> unread_seq`), synced via `ThreadUnread`.
    thread_unread: std::collections::BTreeMap<String, String>,
    thread_unread_revision: u64,
    thread_unread_busy: bool,
    thread_unread_dirty: bool,
    /// Older history: whether the server has more, a request in flight,
    /// and why the last one failed.
    pub has_more: bool,
    pub loading_older: bool,
    pub older_error: Option<String>,
    /// The open thread, and the last thread request (results for earlier
    /// ones drop).
    pub thread: Option<Thread>,
    thread_request: u64,
    /// Preloaded or recently opened thread pages in the open channel:
    /// `(has_more, before)` (the messages live in `timeline`).
    thread_cache: HashMap<String, (bool, Option<String>)>,
    /// In-flight initial thread loads by root ID, shared between hover
    /// prefetch and explicit open.
    thread_prefetch: HashMap<String, u64>,
    /// Cached thread notification states by root ID in the open channel.
    thread_subscriptions: HashMap<String, (String, bool)>,
    /// In-flight thread subscription fetches by root ID.
    thread_subscription_prefetch: HashSet<String>,
    /// Channel messages the timeline holds only because a thread loaded
    /// them (its root, its broadcast replies): kept out of the channel's
    /// rows, as in the egui client, until an older page brings them.
    thread_only: HashSet<String>,
    /// The shown slice of the channel after View original jumped into its
    /// past: from sequence `start`, up to `end` while newer messages exist
    /// past it (egui's context window). None shows the latest history.
    window: Option<(u64, Option<u64>)>,
    /// Context (or newer messages) is loading.
    pub context_loading: bool,
    /// Read state, as in the egui client: this visit's unread range (read,
    /// last, and how many) for the "New messages" divider and the unread
    /// banner, whether its snapshot is still
    /// loading (reads wait for it), the visit and its channel, the last
    /// read acknowledged per channel, and whether the window has focus.
    unread: Option<(u64, u64, u64)>,
    unread_pending: bool,
    /// Mark unread this visit: (channel, thread root, message). The divider
    /// sits above that message and the conversation stops acknowledging
    /// reads until it is left.
    marked: Option<(String, Option<String>, String)>,
    visit: u64,
    visit_channel: Option<String>,
    /// The last visit id handed out.
    next_visit: u64,
    /// The unread snapshot a navigation started beside its history: its
    /// navigation, the visit id it was requested under, and once it
    /// arrived each channel's unread range.
    prefetch: Option<(u64, u64, Option<HashMap<String, (u64, u64, u64)>>)>,
    reads: HashMap<String, String>,
    foreground: bool,
    /// The window isn't in front (minimized, in the tray or not focused): the
    /// 15 s spaces, voice activity and unread polls wait until it is, as on
    /// Linux; notifications and the taskbar badge keep their own reads.
    background: bool,
    /// A 15 s unread read skipped in the background, made once it is back.
    unread_skipped: bool,
    /// When the window moved to the background, so returning after 15 s
    /// catches up without waking `TIMER_UNREAD` while hidden or inactive.
    background_since: Option<Instant>,
    /// Who reacted, per message, for the chips' cards (the shared cache).
    reactors: HashMap<String, ReactorCache>,
    /// Spaces and channels with anything new (and mentions of you), as the
    /// server last listed them; the last refresh (older replies drop).
    pub unread_spaces: Vec<core::UnreadSpace>,
    unread_revision: u64,
    /// Files staged in composers (every channel's, as in the egui client),
    /// the server's compression settings once uploads are known to work,
    /// and own decoded images to show for sent attachments.
    pub drafts: Vec<crate::uploads::Draft>,
    /// Removed files waiting `REMOVAL_GRACE` to be added again, by channel
    /// and thread, their uploads still running.
    parked: caper_client::drafts::Parked<(String, Option<String>), crate::uploads::Draft>,
    draft_keys: u64,
    edit_upload: Option<(u64, crate::uploads::Draft)>,
    /// The last dictation sent, so only its answer is used.
    dictations: u64,
    /// The main composer's link card, and its request in flight.
    pub preview: caper_client::embeds::ComposerPreview,
    preview_pending: Option<std::sync::mpsc::Receiver<(String, Option<core::Embed>)>>,
    /// The same for the open thread's reply box.
    pub thread_preview: caper_client::embeds::ComposerPreview,
    thread_preview_pending: Option<std::sync::mpsc::Receiver<(String, Option<core::Embed>)>>,
    pub uploads: Option<caper_client::compress::Compression>,
    pub uploads_checked: bool,
    local: Vec<(String, caper_client::Rgba)>,
    /// KLIPY's key once `GET /api/klipy` answers (GIFs stay hidden until
    /// then, as in egui), when it was last asked, and the shares to send
    /// once their GIF messages are confirmed (by client id).
    pub klipy: Option<caper_client::klipy::Config>,
    klipy_checked: Option<std::time::Instant>,
    shares: HashMap<String, caper_client::klipy::Share>,
    /// Message sends not yet confirmed, by client id, and whether the last
    /// attempt failed with an unknown outcome (a network drop or 5xx): those
    /// go again unchanged, same client message ID, on retry or when live.
    outgoing: std::cell::RefCell<HashMap<String, OutgoingSend>>,
    /// Sends shown as a pending row in the channel (`send`'s), by client id.
    sending: std::cell::RefCell<HashSet<String>>,
    /// Your DMs as the server last listed them, your account (for your own
    /// DM), and the open DM while one is open instead of a channel.
    pub directs: Vec<core::DirectConversation>,
    pub account_id: Option<String>,
    pub account_name: String,
    pub feedback_team: bool,
    /// The app-review account, whose read-only channels say why.
    pub review_account: bool,
    pub debug_enabled: bool,
    pub feedback: caper_client::feedback::Inbox,
    pub feedback_waiting: u64,
    pub feedback_shown: bool,
    pub feedback_visit: Option<caper_client::feedback::Visit>,
    report_target: Option<(u64, caper_client::feedback::VisitTarget)>,
    /// Your avatar, as the account last said.
    pub account_avatar: crate::avatars::Avatar,
    /// The open profile card's requests, and the last invitation's number.
    pub card: Option<CardState>,
    pub profile_drafts: HashMap<String, ProfileDraft>,
    profile_cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    /// The card whose send or open is navigating to its DM: it stays, inert,
    /// until the DM replaces the channel, so the old channel never shows
    /// between them. (person, whether its draft was sent).
    profile_handoff: Option<(String, bool)>,
    card_request: u64,
    username: Option<String>,
    pub direct: Option<String>,
    /// The open DM's name as its history named it, until the list knows it.
    direct_name: String,
    /// People you share a space or a DM with, for the New DM dialog's exact
    /// match (egui's `people`), and the last username lookup.
    people: Vec<core::Person>,
    lookup: u64,
    /// "Message requests" opened in the sidebar; the open request's
    /// Accept or Decline in flight (true: declining) and why the last one
    /// failed.
    pub requests_open: bool,
    answer: Option<bool>,
    answer_error: Option<String>,
    /// Settings' account choices, as egui keeps them: who can start a DM,
    /// a save in flight and why the last load or save failed; your blocked
    /// accounts, an unblock in flight and why it failed; notifications.
    privacy: Option<String>,
    privacy_saving: bool,
    privacy_error: Option<String>,
    /// Typing status as saved (None until it loads), a save in flight, why
    /// the last load or save failed, how many new saved values arrived (each
    /// resets the dialog's draft) and whether the last save succeeded.
    pub typing_status: Option<core::TypingStatus>,
    pub typing_status_saving: bool,
    pub typing_status_error: Option<String>,
    pub typing_status_loaded: u64,
    pub typing_status_notice: bool,
    blocks: Option<Vec<core::BlockedAccount>>,
    blocks_error: Option<String>,
    block_busy: bool,
    block_error: Option<String>,
    notifications: caper_client::notifications::Notifications,
    /// A Do Not Disturb save is in flight, and the last one failed.
    /// What a failure of the account save in flight says, when it is Do
    /// Not Disturb or a status, and what the last such failure said.
    pause_saving: Option<&'static str>,
    pause_error: Option<&'static str>,
    /// When the unread badges are read again after a notification arrived.
    unread_due: Option<Instant>,
    /// The signed-in account's epoch, as egui's `account_epoch`: what its
    /// notifications and inbox results carry (`generation` moves on with
    /// every navigation).
    account_epoch: u64,
    /// The account's pending and failed scheduled messages, and each
    /// conversation's readers' zones (`caper_client::scheduled`).
    pub scheduled: caper_client::scheduled::Scheduled,
    /// The schedule on its way, by client message id (one at a time).
    schedule_pending: Option<String>,
    /// Other spaces' details for the open quick switcher, read again each
    /// time it opens (as on web).
    switcher_spaces: Vec<core::SpaceDetail>,
    search_request: u64,
    search_hits: Vec<caper_client::search::SearchHit>,
    search_has_more: bool,
    search_next_offset: Option<usize>,
    search_error: Option<String>,
    search_history: Vec<caper_client::search::SearchHistoryItem>,
    /// The notification inbox, as every client keeps it.
    pub activity: caper_client::activity::Inbox,
    /// The inbox row being answered in its reply dialog (`inbox_reply`).
    pub activity_reply: Option<crate::inbox_reply::Reply>,
    /// Manage space's icon change (`space_icon`).
    pub space_icon: crate::space_icon::IconState,
    /// Where an opened notification points: its navigation, the message
    /// and its thread's root, shown once that navigation loads.
    focus: Option<(u64, String, Option<String>)>,
    /// Who is in voice in each joined channel of the open space, as the
    /// gateway last listed them (egui's `channel_rosters`), and when each
    /// session started.
    rosters: HashMap<String, (Vec<core::VoiceOccupant>, Option<u64>)>,
    /// Dedicated media-watch epoch so same-space channel switches keep the
    /// same `MediaWatch` and reuse the live WebSocket via `switch_channel`.
    media_epoch: u64,
    media_watched: Option<Vec<gateway::MediaChannel>>,
    /// Account-wide activity, including spaces whose gateway isn't open.
    voice_spaces: HashSet<String>,
    voice_activity_at: Option<Instant>,
    voice_activity_pending: bool,
    /// The space your call was in at the last poll, to notice you leaving it.
    voice_space_was: Option<String>,
    /// Your call (the shared engine, as egui's `voice`).
    pub voice: Voice,
    pub preferences: crate::settings::preferences::Preferences,
    /// Category ids whose sidebar headings are collapsed on this device.
    collapsed_categories: Vec<String>,
    /// The call a restart to update left, joined again once it can be;
    /// true once its space was opened for it.
    rejoin: Option<(caper_client::updates::Rejoin, bool)>,
    pub whats_new: caper_client::whats_new::WhatsNew,
    pub highlights: crate::updates::History,
    /// Whether each channel's voice can be joined, as the server said for
    /// this account (egui's `media_availability`), and which were asked.
    availability: HashMap<String, bool>,
    status_asked: HashSet<String>,
    /// The last join's membership check: its channel, the call generation
    /// it was made in and when Join was clicked (epoch ms).
    join_request: u64,
    pending_join: Option<(String, u64, u64)>,
    /// Joins prepared ahead of a click, by channel (at most every 4 s).
    prepared: HashMap<String, Instant>,
    /// What voice last showed, so only changes redraw.
    voice_seen: Option<VoiceSeen>,
    /// A previewed channel's Join in flight, and why the last one failed.
    pub joining: bool,
    pub join_error: Option<String>,
    /// Spaces you're invited to (the rail's tiles), the last invite link
    /// request (answers to earlier ones drop), the background membership
    /// refresh (when it last went, the one in flight), and the channel
    /// invitation a notification opens once its space has loaded.
    pub invitations: Vec<core::Space>,
    /// The account's space and channel limits, as the space list said.
    limits: Option<core::SpaceLimits>,
    invite_request: u64,
    membership_at: Option<Instant>,
    membership_request: u64,
    membership_pending: bool,
    order_revision: u64,
    /// `space.permissions` asked for the open space again: the next
    /// membership answer replaces it whole.
    permissions_fresh: bool,
    /// The account feed is live, so `space.permissions` reports every change
    /// to the open space...
    feed_live: bool,
    /// ...and this space's detail was read since it came up: the membership
    /// poll reads only the spaces list until another space opens, the feed
    /// reconnects, or `space.permissions` arrives.
    detail_checked: Option<String>,
    /// The last roles request (`Live::roles`).
    roles_request: u64,
    invite_focus: Option<(u64, String)>,
}

/// What a channel's voice offers now (egui's `VoiceAction`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VoiceAction {
    /// Join (or Switch, from a call elsewhere), and whether it can now.
    Join {
        switching: bool,
        enabled: bool,
    },
    Joining,
    Leave,
}

/// Your call as the sidebar's card shows it.
#[derive(Clone, PartialEq, Debug)]
pub struct CallView {
    /// Connecting, reconnecting, a lost microphone or connected (None).
    pub status: Option<&'static str>,
    /// Your DM call while nobody has joined: "Calling…", then "No answer".
    pub ring: Option<&'static str>,
    /// `#channel`, or a DM call's person or group.
    pub channel: String,
    pub space: String,
    pub names: String,
    pub count: usize,
    /// The session's running time.
    pub timer: Option<String>,
    pub muted: bool,
    pub deafened: bool,
    /// Share your screen: None where this call can't share, else whether
    /// you are sharing (or starting to).
    pub share: Option<bool>,
    /// The call has as many shares as it allows, none of them yours.
    pub shares_full: bool,
    /// The share button's tooltip, as web words it.
    pub share_tooltip: String,
    /// Who is sharing: id, name, whether it is you, and whether you watch it.
    pub sharers: Vec<(String, String, bool, bool)>,
    /// Why a share stopped or was refused, or that it has no sound.
    pub share_notice: Option<String>,
    /// Your active share's title and whether sound is shared.
    pub own_share: Option<(String, bool)>,
    /// "Still sharing your screen?" is showing, with this many seconds left.
    pub share_check: Option<u64>,
}

/// What a send with composer files did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sent {
    Sent,
    /// Files are still uploading (failed ones were restarted): the send
    /// waits for them.
    Waiting,
}

/// The thread beside the channel, as in the egui client's thread panel.
pub struct Thread {
    pub root: String,
    request: u64,
    pub loading: bool,
    /// Older replies exist before `before`.
    pub has_more: bool,
    before: Option<String>,
    pub error: Option<String>,
    /// The failed request was an older page, so Retry repeats it.
    retry_older: bool,
    /// An explicit target; older pages load until it can be shown without
    /// leaving a gap between that reply and the latest history.
    focus: Option<String>,
    /// Thread notification state (`(state, participating)`), when loaded.
    subscription: Option<(String, bool)>,
    subscription_saving: bool,
}

impl Thread {
    pub fn is_following(&self) -> Option<bool> {
        self.subscription.as_ref().map(|(state, participating)| {
            state == "following" || (state == "default" && *participating)
        })
    }
}

/// What the top of the history offers, as in the egui client.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Older {
    /// "Load older messages".
    More,
    /// "Loading…".
    Loading,
    /// "Couldn't load older messages." and Retry.
    Failed,
    /// "Beginning of conversation".
    Start,
}

/// The production server, which release builds use unless told otherwise.
pub const PRODUCTION: &str = "https://caper.chat";

/// The server, as egui picks it: `--api-url`, then `CAPER_API_URL`, then
/// production in release builds. Development builds without either show
/// the sample conversation instead (`None`).
pub fn endpoint() -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.windows(2)
        .find(|pair| pair[0] == "--api-url")
        .map(|pair| pair[1].clone())
        .or_else(|| std::env::var("CAPER_API_URL").ok())
        .or_else(|| (!cfg!(debug_assertions)).then(|| PRODUCTION.into()))
}

/// Whether this copy talks to production. Only then does it share the
/// installed Caper's OS registrations (launch at login), as egui keeps
/// fixture runs off them.
pub fn production() -> bool {
    endpoint().is_some_and(|u| u.trim_end_matches('/') == PRODUCTION)
}

/// Starts the worker and restores the stored session; `None` without a
/// server (`endpoint`).
pub fn start(hwnd: HWND) -> Option<Live> {
    let url = endpoint()?;
    let host = WinHost {
        hwnd: hwnd.0 as isize,
        requests: Arc::default(),
    };
    let api = match Api::new(&url) {
        Ok(api) => api,
        Err(e) => {
            eprintln!("Caper could not start: {e}");
            return None;
        }
    };
    let media_ready = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let media = caper_client::media::Media::new(Some(api.clone()), {
        let (host, ready) = (host.clone(), media_ready.clone());
        Arc::new(move || {
            ready.store(true, std::sync::atomic::Ordering::Release);
            host.wake();
        })
    });
    // Voice wakes the window like the worker does.
    let mut voice = Voice::new(api.base().clone(), {
        let host = host.clone();
        caper_client::voice::Repaint::new(move |delay| match delay {
            None => host.wake(),
            Some(delay) => host.wake_after(delay),
        })
    });
    if let Some(saved) = crate::settings::audio::restore_preferences() {
        voice.preferences = saved;
    }
    crate::avatars::connect(api.clone(), hwnd);
    let worker = Worker::new(api, host.clone());
    let generation = 1;
    worker.send(Command::Restore { generation });
    Some(Live::fresh(
        worker,
        media,
        media_ready,
        host,
        generation,
        voice,
        crate::settings::preferences::Preferences::load(
            production()
                .then(|| std::env::var_os("APPDATA").map(std::path::PathBuf::from))
                .flatten(),
        ),
    ))
}

/// The preference holding collapsed category ids (a JSON list), as web's
/// `caper:collapsed-categories`.
const COLLAPSED_CATEGORIES: &str = "collapsed-categories-v1";
const REJOIN: &str = "rejoin-call-v1";

impl Live {
    /// A signed-out Live around `worker`, at `generation`.
    fn fresh(
        worker: Worker<WinHost>,
        media: caper_client::media::Media<crate::files::D2d>,
        media_ready: Arc<std::sync::atomic::AtomicBool>,
        host: WinHost,
        generation: u64,
        voice: Voice,
        mut preferences: crate::settings::preferences::Preferences,
    ) -> Self {
        let origin = media
            .api()
            .map(|a| a.base().origin().ascii_serialization())
            .unwrap_or_default();
        let mut whats_new = caper_client::whats_new::WhatsNew::new(&origin, "windows");
        whats_new.restore(preferences.get(whats_new.key()));
        let collapsed_categories = preferences
            .get(COLLAPSED_CATEGORIES)
            .and_then(|v| serde_json::from_str(v).ok())
            .unwrap_or_default();
        let rejoin = preferences
            .get(REJOIN)
            .and_then(caper_client::updates::Rejoin::restore);
        // Taken once: a later launch starts out of any call.
        preferences.set(REJOIN, String::new());
        Live {
            rejoin: rejoin.map(|rejoin| (rejoin, false)),
            worker,
            switcher_spaces: Vec::new(),
            search_request: 0,
            search_hits: Vec::new(),
            search_has_more: false,
            search_next_offset: None,
            search_error: None,
            search_history: Vec::new(),
            input_reported: std::time::Instant::now(),
            media,
            media_ready,
            host,
            generation,
            navigation: 0,
            token: None,
            name: String::new(),
            spaces: None,
            space: None,
            channel: None,
            chat_token: None,
            me: None,
            typing: crate::typing::Typing::default(),
            timeline: core::Timeline::default(),
            links_scanned: None,
            reactions: Reactions::default(),
            queued: Vec::new(),
            ring: None,
            call_answer: None,
            mutations: core::MessageMutations::default(),
            pending_pins: HashSet::new(),
            request: 0,
            author: None,
            detail: None,
            pending_space: None,
            last_channel: HashMap::new(),
            member_pages: None,
            member_watch: None,
            member_query: String::new(),
            presence_first: HashMap::new(),
            presence_space: None,
            gateway_online: false,
            thread_unread: std::collections::BTreeMap::new(),
            thread_unread_revision: 0,
            thread_unread_busy: false,
            thread_unread_dirty: false,
            has_more: false,
            loading_older: false,
            older_error: None,
            thread: None,
            thread_request: 0,
            thread_cache: HashMap::new(),
            thread_prefetch: HashMap::new(),
            thread_subscriptions: HashMap::new(),
            thread_subscription_prefetch: HashSet::new(),
            thread_only: HashSet::new(),
            window: None,
            context_loading: false,
            unread: None,
            unread_pending: false,
            marked: None,
            visit: 0,
            visit_channel: None,
            next_visit: 0,
            prefetch: None,
            reads: HashMap::new(),
            foreground: false,
            background: false,
            unread_skipped: false,
            background_since: None,
            reactors: HashMap::new(),
            unread_spaces: Vec::new(),
            unread_revision: 0,
            drafts: Vec::new(),
            parked: Default::default(),
            draft_keys: 0,
            edit_upload: None,
            dictations: 0,
            preview: Default::default(),
            preview_pending: None,
            thread_preview: Default::default(),
            thread_preview_pending: None,
            uploads: None,
            uploads_checked: false,
            local: Vec::new(),
            klipy: None,
            klipy_checked: None,
            shares: HashMap::new(),
            outgoing: Default::default(),
            sending: Default::default(),
            directs: Vec::new(),
            account_id: None,
            account_name: String::new(),
            feedback_team: false,
            review_account: false,
            debug_enabled: false,
            feedback: Default::default(),
            feedback_waiting: 0,
            feedback_shown: false,
            feedback_visit: None,
            report_target: None,
            account_avatar: crate::avatars::Avatar::default(),
            card: None,
            profile_drafts: HashMap::new(),
            profile_cancel: None,
            profile_handoff: None,
            card_request: 0,
            username: None,
            direct: None,
            direct_name: String::new(),
            people: Vec::new(),
            lookup: 0,
            requests_open: false,
            answer: None,
            answer_error: None,
            privacy: None,
            privacy_saving: false,
            privacy_error: None,
            typing_status: None,
            typing_status_saving: false,
            typing_status_error: None,
            typing_status_loaded: 0,
            typing_status_notice: false,
            blocks: None,
            blocks_error: None,
            block_busy: false,
            block_error: None,
            notifications: Default::default(),
            pause_saving: None,
            pause_error: None,
            unread_due: None,
            account_epoch: 0,
            scheduled: Default::default(),
            schedule_pending: None,
            activity: Default::default(),
            activity_reply: None,
            space_icon: Default::default(),
            focus: None,
            rosters: HashMap::new(),
            media_epoch: 0,
            media_watched: None,
            voice_spaces: HashSet::new(),
            voice_activity_at: None,
            voice_activity_pending: false,
            voice_space_was: None,
            voice,
            preferences,
            collapsed_categories,
            whats_new,
            highlights: Default::default(),
            availability: HashMap::new(),
            status_asked: HashSet::new(),
            join_request: 0,
            pending_join: None,
            prepared: HashMap::new(),
            voice_seen: None,
            joining: false,
            join_error: None,
            invitations: Vec::new(),
            limits: None,
            invite_request: 0,
            membership_at: None,
            membership_request: 0,
            membership_pending: false,
            order_revision: 0,
            permissions_fresh: false,
            feed_live: false,
            detail_checked: None,
            roles_request: 0,
            invite_focus: None,
        }
    }

    /// Signs out (egui's `logout`): the stored session is forgotten and the
    /// server revokes it. A signed-out Live replaces this one on the same
    /// worker, so nothing can restore the old session meanwhile.
    pub fn logout(mut self) -> Live {
        if let Some(cancel) = self.profile_cancel.take() {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.profile_drafts.clear();
        self.discard_voice_sends();
        self.release_parked();
        if let Some((_, draft)) = self.edit_upload.take() {
            draft.upload.abandon();
        }
        let generation = self.generation + 1;
        self.worker.send(Command::StopNotifications);
        self.media_watched = None;
        self.media_epoch += 1;
        self.rosters.clear();
        self.worker.send(Command::StopGateway);
        self.worker.send(Command::ClearCredential { generation });
        if let Some(token) = self.token.clone() {
            self.worker.send(Command::Logout { generation, token });
        }
        let Live {
            worker,
            mut media,
            media_ready,
            host,
            mut voice,
            preferences,
            ..
        } = self;
        media.clear();
        voice.leave();
        voice.error = None;
        Live::fresh(
            worker,
            media,
            media_ready,
            host,
            generation,
            voice,
            preferences,
        )
    }

    pub fn load_highlights(&mut self, manual: bool) {
        if self.whats_new.begin(Instant::now(), manual) {
            self.highlights.loading = true;
            self.highlights.error = None;
            self.worker.send(Command::WhatsNew);
        }
    }

    pub fn save_highlights_read(&mut self) {
        if let Some(value) = self.whats_new.stored() {
            self.preferences.set(self.whats_new.key(), value);
        }
    }

    /// Keyboard or pointer input: tell the gateway, at most every 5 seconds.
    pub fn active(&mut self) {
        if self.input_reported.elapsed() > std::time::Duration::from_secs(5) {
            self.input_reported = std::time::Instant::now();
            self.worker.send(Command::Activity);
        }
    }

    pub fn account(&self, operation: AccountOperation) {
        if let Some(token) = &self.token {
            self.worker.send(Command::Account {
                epoch: 0,
                token: token.clone(),
                operation,
            });
        }
    }

    /// Settings opened (egui's `open_settings`): privacy (unless a save is
    /// in flight), blocks, and notifications until they have loaded.
    pub fn load_settings(&mut self) {
        if !self.privacy_saving {
            self.load_privacy();
        }
        self.load_typing_status();
        self.load_blocks();
        if !self.notifications.ready() {
            self.load_notifications();
        }
    }

    pub fn load_privacy(&mut self) {
        self.privacy_error = None;
        self.account(AccountOperation::LoadPrivacy);
    }

    /// Typing status for its dialog and Settings' preview.
    pub fn load_typing_status(&mut self) {
        if self.typing_status_saving {
            return;
        }
        self.typing_status_error = None;
        self.typing_status_notice = false;
        self.account(AccountOperation::LoadTypingStatus);
    }

    pub fn save_typing_status(&mut self, status: core::TypingStatus) {
        if self.typing_status_saving || self.typing_status.is_none() {
            return;
        }
        self.typing_status_saving = true;
        self.typing_status_error = None;
        self.typing_status_notice = false;
        self.account(AccountOperation::SaveTypingStatus(status));
    }

    /// A typing status loaded or saved: the dialog's draft follows it when
    /// it differs from the one shown (`always` after a save).
    fn typing_status_saved(&mut self, status: core::TypingStatus, always: bool) {
        if always || self.typing_status.as_ref() != Some(&status) {
            self.typing_status = Some(status);
            self.typing_status_loaded += 1;
        }
    }

    pub fn load_blocks(&mut self) {
        self.blocks_error = None;
        self.account(AccountOperation::LoadBlocks);
    }

    pub fn load_notifications(&mut self) {
        if self.token.is_some()
            && let Some(revision) = self.notifications.start_load()
        {
            self.account(AccountOperation::LoadNotifications { revision });
        }
    }

    /// Applies a notification choice at once and saves it; a failed save
    /// reverts with an inline error.
    pub fn change_notifications(&mut self, scope: Scope, change: Change) {
        if self.token.is_some() && self.notifications.begin(&scope, &change) {
            if scope == Scope::Account {
                self.pause_saving = pause_failure(&change);
                self.pause_error = None;
            }
            self.account(AccountOperation::SaveNotifications { scope, change });
        }
    }

    /// Do Not Disturb by `PAUSE_PRESETS` index, or `None` to turn it off.
    pub fn pause(&mut self, preset: Option<usize>) {
        use caper_client::notifications::{PAUSE_PRESETS, pause_value};
        let until = preset.map(|k| pause_value(PAUSE_PRESETS[k].1, &chrono::Local::now()));
        self.change_notifications(Scope::Account, Change::Pause(until));
    }

    /// The status menu's choice: Do Not Disturb by `PAUSE_PRESETS` index.
    pub fn set_status(&mut self, status: Status, preset: Option<usize>) {
        use caper_client::notifications::{PAUSE_PRESETS, pause_value};
        let until = preset.map(|k| pause_value(PAUSE_PRESETS[k].1, &chrono::Local::now()));
        self.change_notifications(Scope::Account, Change::status(status, until));
    }

    /// The status you chose, as your avatar and the status menu show it.
    pub fn status(&self) -> Status {
        self.notifications.status(chrono::Utc::now())
    }

    /// When Do Not Disturb ends ("Until 3:45 PM"), while it is on.
    pub fn paused(&self) -> Option<String> {
        self.notifications
            .paused(chrono::Utc::now())
            .map(|p| caper_client::notifications::pause_label(p, &chrono::Local::now()))
    }

    /// Whether Do Not Disturb can change now: loaded. A change during
    /// another save waits its turn (`Notifications::begin`).
    pub fn can_pause(&self) -> bool {
        self.token.is_some() && self.notifications.account_level().is_some()
    }

    /// How long until the earliest timed mute ends.
    pub fn next_mute_expiry(&self) -> Option<Duration> {
        self.notifications.next_expiry(chrono::Utc::now())
    }

    /// The channels of `detail`'s space that its "Hide muted channels"
    /// leaves out of the sidebar now: each muted on its own, except the
    /// voice channel you're in (`conversation` keeps the open one).
    pub fn hidden_channels(&self, detail: Option<&core::SpaceDetail>) -> HashSet<String> {
        let Some(detail) = detail else {
            return HashSet::new();
        };
        let space = detail.space.id.as_str();
        let call = caper_client::background::ongoing(&self.voice.state.phase)
            .map(|c| c.channel_id.as_str());
        let now = chrono::Utc::now();
        detail
            .channels
            .iter()
            .filter(|c| {
                Some(c.id.as_str()) != call && self.notifications.hidden_channel(space, &c.id, now)
            })
            .map(|c| c.id.clone())
            .collect()
    }

    /// The open space's channel list (`sidebar`) when it no longer lists
    /// `shown`: Hide muted channels, a channel's mute or the call changed
    /// what it leaves out.
    pub fn relisted(&self, shown: &[String]) -> Option<Box<(Conversation, Ids)>> {
        let detail = self.detail.as_ref()?;
        let hidden = self.hidden_channels(Some(detail));
        let open = self.channel.as_deref();
        let listed = detail
            .channel_groups(true)
            .into_iter()
            .flat_map(|(_, channels)| channels)
            .filter(|c| Some(c.id.as_str()) == open || !hidden.contains(&c.id))
            .map(|c| c.id.as_str());
        (!listed.eq(shown.iter().map(String::as_str))).then(|| self.sidebar())
    }

    /// A DM's bell-slash label while it is muted.
    pub fn direct_muted(&self, id: &str) -> Option<String> {
        self.notifications
            .muted_label(&Scope::Direct(id.to_owned()), &chrono::Local::now())
    }

    /// Why a DM's last notification change failed.
    pub fn direct_notify_error(&self, id: &str) -> Option<String> {
        self.notifications
            .error(&Scope::Direct(id.to_owned()))
            .map(str::to_owned)
    }

    /// A space's, channel's or DM's bell-slash label while it is muted.
    pub fn muted(&self, scope: &Scope) -> Option<String> {
        self.notifications.muted_label(scope, &chrono::Local::now())
    }

    /// Why a space's, channel's or DM's last notification change failed.
    pub fn notify_error(&self, scope: &Scope) -> Option<String> {
        self.notifications.error(scope).map(str::to_owned)
    }

    /// A space's, channel's or DM's notification menu, as egui's
    /// `notification_items`: whether its choices can change now, and its
    /// items.
    pub fn notify_menu(&self, scope: &Scope) -> (bool, Vec<crate::directs::MenuItem>) {
        use crate::directs::MenuItem;
        use caper_client::model::NotificationLevel as Level;
        use caper_client::notifications::{MUTE_PRESETS, default_label, level_label, mute_label};
        let n = &self.notifications;
        let now = chrono::Local::now();
        let utc = now.with_timezone(&chrono::Utc);
        // Loaded: changes while another save is in flight queue in
        // `Notifications::begin`, so rapid toggles (like Hide muted channels)
        // never dim the menu or drop a second click.
        let enabled = n.ready();
        let noun = match scope {
            Scope::Space(_) => "space",
            Scope::Channel { .. } => "channel",
            _ => "conversation",
        };
        let level = n.level(scope);
        let mut items = Vec::new();
        if let Scope::Space(_) = scope {
            let voice = n.voice_started(scope);
            items.push(MenuItem::VoiceHeading);
            items.extend([None, Some(true), Some(false)].map(|v| MenuItem::Voice(v, voice == v)));
        }
        if let Scope::Direct(_) = scope {
            // A mute already silences all but @mentions, so a muted DM only
            // offers turning notifications back on.
            let off = level == Some(Level::Nothing);
            if off || n.mute(scope, utc).is_none() {
                items.push(MenuItem::Toggle(!off));
            }
        } else {
            let inherited = n.inherited(scope);
            items.push(MenuItem::LevelHeading);
            items.extend(
                [
                    None,
                    Some(Level::All),
                    Some(Level::Mentions),
                    Some(Level::Nothing),
                ]
                .map(|choice| {
                    let label =
                        choice.map_or_else(|| default_label(inherited), |l| level_label(l).into());
                    MenuItem::Level(choice, label, level == choice)
                }),
            );
        }
        match n.mute(scope, utc) {
            Some(mute) => {
                items.push(MenuItem::Unmute(noun));
                items.push(MenuItem::Note(mute_label(mute, &now), false));
            }
            None => {
                items.push(MenuItem::MuteHeading(noun));
                items.extend((0..MUTE_PRESETS.len()).map(MenuItem::Mute));
            }
        }
        if let Scope::Channel { space, .. } = scope
            && n.mute(&Scope::Space(space.clone()), utc).is_some()
        {
            items.push(MenuItem::Note("Muted with the space".into(), false));
        }
        if let Scope::Space(space) = scope {
            items.push(MenuItem::HideMuted(n.hide_muted_channels(space)));
        }
        if !n.ready() {
            items.push(match n.load_error() {
                Some(e) => MenuItem::Note(e.to_owned(), true),
                None => MenuItem::Note("Loading\u{2026}".into(), false),
            });
        }
        if let Some(e) = n.error(scope) {
            items.push(MenuItem::Note(e.to_owned(), true));
        }
        (enabled, items)
    }

    /// A choice in a notification menu, applied at once and saved.
    pub fn menu_choose(&mut self, scope: &Scope, item: &crate::directs::MenuItem) {
        use crate::directs::MenuItem;
        use caper_client::notifications::{MUTE_PRESETS, mute_value};
        let change = match item {
            MenuItem::Toggle(on) => Change::Level(on.then_some(core::NotificationLevel::Nothing)),
            MenuItem::Level(choice, ..) => Change::Level(*choice),
            MenuItem::Voice(value, _) => Change::VoiceStarted(*value),
            // On saves true, off resets the override (web's null).
            MenuItem::HideMuted(on) => Change::HideMutedChannels((!on).then_some(true)),
            MenuItem::Mute(k) => {
                Change::Mute(Some(mute_value(MUTE_PRESETS[*k].1, chrono::Utc::now())))
            }
            MenuItem::Unmute(_) => Change::Mute(None),
            _ => return,
        };
        self.change_notifications(scope.clone(), change);
    }

    /// Who can start a DM with you: shown at once, reverted if the save
    /// fails.
    pub fn save_privacy(&mut self, value: &str) {
        if self.privacy_saving || self.privacy.as_deref() == Some(value) {
            return;
        }
        let previous = self.privacy.replace(value.to_owned());
        self.privacy_saving = true;
        self.privacy_error = None;
        self.account(AccountOperation::SavePrivacy {
            value: value.to_owned(),
            previous,
        });
    }

    /// Unblocks the `k`th blocked account.
    pub fn unblock(&mut self, k: usize) {
        if let Some(account) = self.blocks.as_ref().and_then(|b| b.get(k)).cloned() {
            self.unblock_account(account);
        }
    }

    /// Unblocks the open DM's other person (its blocked bar's Unblock).
    pub fn unblock_open(&mut self) {
        if let Some(peer) = self
            .open_direct_conversation()
            .and_then(|d| d.peer.as_ref())
        {
            let account = peer.into();
            self.unblock_account(account);
        }
    }

    pub fn unblock_account(&mut self, account: core::BlockedAccount) {
        self.block_busy = true;
        self.block_error = None;
        self.account(AccountOperation::SetBlock {
            account,
            blocked: false,
            request: None,
        });
    }

    /// The account's half of what Settings shows.
    pub fn settings_snapshot(&self, snap: &mut crate::settings::Snapshot) {
        let n = &self.notifications;
        snap.account = self.token.is_some();
        snap.level = n.account_level();
        snap.voice_started = n.account_voice_started();
        snap.notify_load_error = n.load_error().map(str::to_owned);
        snap.notify_error = n.error(&Scope::Account).map(str::to_owned);
        snap.pause = self.paused();
        // A failed Do Not Disturb change says so in its own group.
        if let Some(failed) = self.pause_error
            && snap.notify_error.take().is_some()
        {
            snap.pause_error = Some(failed.into());
        }
        if let Some(me) = &self.account_id {
            let p = person(me, &self.account_name, self.account_avatar.clone());
            snap.me = Some((
                self.account_name.clone(),
                self.username.clone().unwrap_or_default(),
                p.color,
                p.initials,
                p.avatar,
            ));
        }
        snap.privacy.clone_from(&self.privacy);
        snap.privacy_error.clone_from(&self.privacy_error);
        snap.typing = self.typing_status.as_ref().map(|status| {
            caper_client::typing_status::indicator(&[(self.account_name.as_str(), Some(status))])
        });
        snap.typing_error.clone_from(&self.typing_status_error);
        snap.blocks = self.blocks.as_ref().map(|list| {
            list.iter()
                .map(|a| {
                    let p = person(&a.id, &a.display_name, a.avatar());
                    (
                        a.display_name.clone(),
                        a.username.clone(),
                        p.color,
                        p.initials,
                        p.avatar,
                    )
                })
                .collect()
        });
        snap.blocks_error.clone_from(&self.blocks_error);
        snap.block_busy = self.block_busy;
        snap.block_error.clone_from(&self.block_error);
    }

    /// Settings' Account results (egui's handling of each).
    fn account_settings(&mut self, result: AccountResult, out: &mut Vec<Update>) {
        match result {
            AccountResult::Group { id, change, result } => {
                let me = self.account_id.clone();
                match (&result, &change) {
                    (Ok(Some(updated)), _) => match self.directs.iter_mut().find(|d| d.id == id) {
                        Some(d) => *d = updated.clone(),
                        None => self.directs.push(updated.clone()),
                    },
                    // You left: it leaves the list, and an open one closes.
                    (Ok(None), caper_client::worker::GroupChange::Remove(member))
                        if Some(member) == me.as_ref() =>
                    {
                        self.directs.retain(|d| d.id != id);
                        if self.direct.as_deref() == Some(id.as_str()) {
                            self.navigate(self.space.clone(), None);
                        }
                    }
                    (Ok(None), caper_client::worker::GroupChange::Remove(member)) => {
                        if let Some(d) = self.directs.iter_mut().find(|d| d.id == id) {
                            d.without_member(member);
                        }
                    }
                    _ => {}
                }
                if result.is_ok() {
                    out.push(Update::Badges);
                    if self.direct.is_some() {
                        out.push(Update::DirectHead);
                    }
                }
                out.push(invite_answer(crate::invite_people::Answer::Group {
                    id,
                    change,
                    result: result.map(|_| ()),
                }));
            }
            AccountResult::Blocks(Ok(blocks)) => {
                self.blocks = Some(blocks);
                self.blocks_error = None;
            }
            AccountResult::Blocks(Err(e)) => self.blocks_error = Some(e),
            AccountResult::Block {
                account,
                blocked,
                request,
                result,
            } => {
                self.block_busy = false;
                match result {
                    Err(e) => {
                        if blocked {
                            out.push(Update::Blocked(Some(e.clone())));
                        }
                        self.block_error = Some(e);
                    }
                    Ok(()) => {
                        self.block_error = None;
                        let blocks = self.blocks.get_or_insert_with(Vec::new);
                        blocks.retain(|b| b.id != account.id);
                        if blocked {
                            blocks.insert(0, account.clone());
                        }
                        for d in &mut self.directs {
                            if d.is_with(&account.id) {
                                d.blocked = blocked;
                            }
                        }
                        if blocked {
                            // Blocking also declines their pending request.
                            let mut requests: Vec<String> = self
                                .directs
                                .iter()
                                .filter(|d| {
                                    d.is_with(&account.id)
                                        && d.status == core::DirectStatus::Incoming
                                })
                                .map(|d| d.id.clone())
                                .collect();
                            requests.extend(request.filter(|r| !requests.contains(r)));
                            for id in requests {
                                self.leave_request(&id);
                            }
                            out.push(Update::Blocked(None));
                        }
                        out.extend([Update::Badges, Update::DirectHead]);
                    }
                }
            }
            // A save in flight owns the displayed value.
            AccountResult::Privacy(Ok(value)) if !self.privacy_saving => {
                self.privacy = Some(value);
            }
            AccountResult::Privacy(Ok(_)) => {}
            AccountResult::Privacy(Err(e)) => self.privacy_error = Some(e),
            // A save in flight owns the shown value.
            AccountResult::TypingStatus(Ok(status)) if !self.typing_status_saving => {
                self.typing_status_saved(status, false);
                self.typing_status_error = None;
            }
            AccountResult::TypingStatus(Ok(_)) => {}
            AccountResult::TypingStatus(Err(e)) => self.typing_status_error = Some(e),
            AccountResult::TypingStatusSaved(result) => {
                self.typing_status_saving = false;
                match result {
                    Ok(status) => {
                        self.typing_status_saved(status, true);
                        self.typing_status_error = None;
                        self.typing_status_notice = true;
                    }
                    Err(e) => self.typing_status_error = Some(format!("Could not save: {e}")),
                }
            }
            AccountResult::PrivacySaved { previous, result } => {
                self.privacy_saving = false;
                match result {
                    Ok(value) => {
                        self.privacy = Some(value);
                        self.privacy_error = None;
                    }
                    Err(e) => {
                        self.privacy = previous;
                        self.privacy_error = Some(e);
                    }
                }
            }
            AccountResult::Notifications { revision, result } => {
                self.notifications.finish_load(revision, result);
            }
            AccountResult::NotificationsSaved { scope, result } => {
                if scope == Scope::Account
                    && let Some(failed) = self.pause_saving.take()
                {
                    self.pause_error = result.is_err().then_some(failed);
                    if result.is_err() {
                        out.push(Update::Warning(failed.into()));
                    }
                }
                // A change made while this one saved goes next.
                if let Some(change) = self.notifications.finish_save(&scope, result) {
                    if scope == Scope::Account {
                        self.pause_saving = pause_failure(&change);
                    }
                    self.account(AccountOperation::SaveNotifications { scope, change });
                }
            }
            AccountResult::Invitation {
                space,
                user,
                request,
                result,
            } => {
                if let Some(card) = self.card.as_mut().filter(|c| {
                    c.person == user && c.inviting.as_ref() == Some(&(request, space.id.clone()))
                }) {
                    card.inviting = None;
                    match result {
                        Ok(_) => {
                            card.invited.insert(space.id, "Invited");
                            card.status = Some(format!("Invitation sent to {}.", space.name));
                        }
                        Err(error) => {
                            if let Some(already) =
                                caper_client::invites::redundant_invitation(&error)
                            {
                                card.invited.insert(space.id, already);
                            }
                            card.error = Some(error);
                        }
                    }
                    out.push(Update::Profile(None));
                }
            }
            AccountResult::DefaultInviteLink {
                space,
                request,
                result,
            } => {
                out.push(invite_answer(crate::invite_people::Answer::Default {
                    space,
                    request,
                    result,
                }));
                return;
            }
            AccountResult::InviteLinks {
                space,
                request,
                result,
            } => {
                out.push(invite_answer(crate::invite_people::Answer::Links {
                    space,
                    request,
                    result,
                }));
                return;
            }
            AccountResult::InviteLinkRevoked {
                space,
                request,
                code,
                result,
            } => {
                out.push(invite_answer(crate::invite_people::Answer::Revoked {
                    space,
                    request,
                    code,
                    result,
                }));
                return;
            }
            AccountResult::VanityLink { space, result, .. } => {
                out.push(invite_answer(crate::invite_people::Answer::Vanity {
                    space,
                    result,
                }));
                return;
            }
            AccountResult::InviteLinkCreated {
                space,
                request,
                result,
            } => {
                out.push(invite_answer(crate::invite_people::Answer::Created {
                    space,
                    request,
                    result,
                }));
                return;
            }
            AccountResult::InvitePreview { request, result } => {
                if request == self.invite_request {
                    out.push(Update::InviteLink {
                        request,
                        result: result.map(Some),
                    });
                }
                return;
            }
            AccountResult::JoinChannel { space, result } => {
                if let (Ok(channel), Some(d)) = (&result, self.detail.as_mut())
                    && d.space.id == space
                {
                    d.join_channel_id.clone_from(channel);
                }
                out.push(invite_answer(crate::invite_people::Answer::JoinChannel {
                    space,
                    result,
                }));
                return;
            }
            AccountResult::MemberPage {
                space,
                after,
                query,
                result,
            } => {
                let first = self
                    .detail
                    .as_ref()
                    .filter(|d| d.space.id == space)
                    .map_or(&[][..], |d| d.members.as_slice());
                let Some(pages) = self.member_pages.as_mut().filter(|p| p.space == space) else {
                    return;
                };
                let changed = match (query, after) {
                    (Some(query), _) => pages.search_answered(&query, result),
                    (None, Some(after)) => pages.page_loaded(first, &after, result),
                    (None, None) => false,
                };
                if changed {
                    out.push(Update::Members(self.rebuilt().map(Box::new)));
                }
                return;
            }
            // Best effort: no answer leaves the offer for the next launch.
            AccountResult::OfficialSpace(Ok(official)) => {
                if official.offer && official.space.is_some() {
                    out.push(Update::Official(crate::official::Answer::Offer(Box::new(
                        official,
                    ))));
                }
                return;
            }
            AccountResult::OfficialSpaceJoined(Ok(joined)) => {
                let space = joined.space;
                // An account already in a space (one an invite brought it
                // to, say) stays where it is.
                let stayed = self
                    .spaces
                    .as_ref()
                    .is_some_and(|s| s.spaces.iter().any(|s| s.id != space.id));
                if let Some(s) = &mut self.spaces {
                    match s.spaces.iter_mut().find(|s| s.id == space.id) {
                        Some(existing) => *existing = space.clone(),
                        None => s.spaces.push(space.clone()),
                    }
                }
                if !stayed {
                    self.navigate(Some(space.id.clone()), joined.channel_id);
                }
                out.push(Update::Official(crate::official::Answer::Joined {
                    space: Box::new(space),
                    stayed,
                }));
                return;
            }
            AccountResult::OfficialSpaceDismissed(Ok(())) => {
                out.push(Update::Official(crate::official::Answer::Dismissed));
                return;
            }
            AccountResult::OfficialSpaceJoined(Err(e))
            | AccountResult::OfficialSpaceDismissed(Err(e)) => {
                out.push(Update::Official(crate::official::Answer::Failed(e)));
                return;
            }
            AccountResult::InviteJoined { request, result } => {
                if request == self.invite_request {
                    let result = result.map(|joined| {
                        self.joined_invite(joined, out);
                        None
                    });
                    out.push(Update::InviteLink { request, result });
                }
                return;
            }
            _ => return,
        }
        out.push(Update::Settings);
    }
}

impl Live {
    /// Applies finished image loads and starts queued ones, and asks for
    /// fresh signed URLs of shown attachments about to expire. Returns
    /// whether an image arrived.
    pub fn pump_media(&mut self, tex: &mut crate::files::D2d) -> bool {
        let now = std::time::Instant::now();
        let ready = self
            .media_ready
            .swap(false, std::sync::atomic::Ordering::Acquire);
        self.media.poll(tex, now);
        for (id, image) in self.local.drain(..) {
            self.media.insert_local(tex, &id, image);
        }
        for draft in &mut self.drafts {
            draft.prepare(tex);
        }
        if let Some(token) = &self.token {
            let ids = self.media.take_refresh(now);
            if !ids.is_empty() {
                self.worker.send(Command::RefreshAttachmentUrls {
                    token: token.clone(),
                    ids,
                });
            }
        }
        ready
    }

    pub fn request_code(&self, email: String) {
        self.worker.send(Command::RequestCode {
            generation: self.generation,
            email,
        });
    }

    pub fn verify(&self, challenge: String, code: String) {
        self.worker.send(Command::VerifyCode {
            generation: self.generation,
            challenge,
            code,
        });
    }

    /// A profile request belongs to this sign-in, not a navigation generation.
    pub fn profile_session(&self) -> Option<(u64, caper_client::api::Api, String)> {
        Some((
            self.account_epoch,
            self.media.api()?.clone(),
            self.token.clone()?,
        ))
    }

    /// Forward requests remain tied to the signed-in account.
    pub fn forward_session(&self) -> Option<(u64, caper_client::api::Api, String)> {
        self.profile_session()
    }

    /// Fire-and-forget batch of loader caper squishes and dizzy flings.
    pub fn report_squishes(&self, squishes: u32, flings: u32) {
        if squishes == 0 && flings == 0 {
            return;
        }
        let Some(api) = self.media.api().cloned() else {
            return;
        };
        let token = self.token.clone();
        std::thread::spawn(move || {
            api.report_squishes(token.as_deref(), squishes, flings, "windows");
        });
    }

    /// Whether this signed-in account still needs initial profile setup.
    pub fn needs_profile(&self) -> bool {
        self.username.is_none() || self.name.trim().is_empty()
    }

    /// Whether the account has loaded its space list and belongs to none.
    pub fn has_no_spaces(&self) -> bool {
        self.spaces.as_ref().is_some_and(|s| s.spaces.is_empty())
    }

    /// Whether the open view is a solo non-demo space where the viewer can invite people.
    pub fn solo_space_can_invite(&self) -> bool {
        self.direct.is_none()
            && self.detail.as_ref().is_some_and(|d| {
                !d.space.demo && d.member_count.unwrap_or(d.members.len() as i64) <= 1
            })
            && self.can(caper_client::permissions::CREATE_INVITES)
    }

    /// Apply the saved identity to retained snapshots without navigating or
    /// resetting cursors, pending sends, or composer drafts.
    pub fn profile_saved(&mut self, account: &core::Account) {
        if self.account_id.as_deref() != Some(&account.id) {
            return;
        }
        let was_unset = self.needs_profile();
        let update = core::PersonUpdate::from(account);
        self.feedback_team = account.feedback_team;
        self.review_account = account.review_account;
        self.debug_enabled = account.debug_enabled;
        self.account_avatar = account.avatar();
        self.username.clone_from(&account.username);
        self.name = account
            .display_name
            .as_ref()
            .or(account.username.as_ref())
            .cloned()
            .unwrap_or_default();
        self.account_name.clone_from(&self.name);
        if was_unset && !self.needs_profile() {
            self.account(AccountOperation::LoadOfficialSpace);
        }
        if let Some(author) = &mut self.author {
            author.apply_person(&update);
        }
        if let Some(detail) = &mut self.detail {
            for member in &mut detail.members {
                member.apply_person(&update);
            }
        }
        for person in &mut self.people {
            person.apply_person(&update);
        }
        for direct in &mut self.directs {
            direct.apply_person(&update);
        }
        for person in self.blocks.iter_mut().flatten() {
            person.apply_person(&update);
        }
        for person in self
            .reactors
            .values_mut()
            .flat_map(|r| &mut r.groups)
            .flat_map(|g| &mut g.authors)
        {
            person.apply_person(&update);
        }
        for person in self.rosters.values_mut().flat_map(|(people, _)| people) {
            person.apply_person(&update);
        }
        for (message, pin) in self.mutations.pins.values_mut() {
            message.apply_person(&update);
            if let Some(pin) = pin {
                pin.author.apply_person(&update);
            }
        }
        self.timeline_mut().apply_person(&update);
        self.queued.push(Update::Badges);
    }

    pub fn profile_snapshot(&self) -> Option<(Conversation, Ids)> {
        self.rebuilt()
    }

    /// Opens the space and channel this account last had open (as web and
    /// the Mac do), else its first space and first joined channel.
    fn open(
        &mut self,
        token: String,
        account: core::Account,
        spaces: core::Spaces,
        out: &mut Vec<Update>,
    ) {
        self.account_id = Some(account.id.clone());
        crate::actions::set_quick(account.quick_reactions());
        crate::actions::settle_quick();
        self.feedback_team = account.feedback_team;
        self.review_account = account.review_account;
        self.debug_enabled = account.debug_enabled;
        self.account_avatar = account.avatar();
        self.username.clone_from(&account.username);
        self.name = account
            .display_name
            .or(account.username)
            .unwrap_or_default();
        self.account_name.clone_from(&self.name);
        let saved = self.landings().get(&account.id).cloned();
        let ids: Vec<&str> = spaces.spaces.iter().map(|s| s.id.as_str()).collect();
        let space = caper_client::navigation::initial_space(&ids, saved.as_ref());
        if let Some(saved) = saved
            && space.as_deref() == Some(saved.space.as_str())
            && let Some(channel) = saved.channel
        {
            // Opened only while still joined; else the first joined one.
            self.last_channel.entry(saved.space).or_insert(channel);
        }
        // Uploads are offered once the server's usage answers.
        self.worker.send(Command::AssetUsage {
            token: token.clone(),
        });
        self.token = Some(token);
        self.check_klipy();
        // Whether to offer the official Caper space, once profile setup is complete.
        if !self.needs_profile() {
            self.account(AccountOperation::LoadOfficialSpace);
        }
        // The DM list arrives with the account (`SignedInDirects`).
        // Blocked people's DMs show the blocked bar; muted ones their bell.
        self.load_blocks();
        self.load_notifications();
        // Mentions and DMs toast while the window isn't showing them.
        self.account_epoch = self.generation;
        self.feed_live = false;
        self.detail_checked = None;
        // Another account's scheduled messages never show.
        self.scheduled.clear();
        self.schedule_pending = None;
        // Another account's answers say nothing about this one's access.
        LINK_CARDS.with(|cards| cards.borrow_mut().clear());
        self.voice_spaces.clear();
        self.voice_activity_at = None;
        self.voice_activity_pending = false;
        if let Some(token) = self.token.clone() {
            self.worker.send(Command::StartNotifications {
                epoch: self.account_epoch,
                token,
            });
        }
        self.invitations = spaces.invitations.clone();
        self.limits = spaces.limits.clone();
        self.membership_at = Some(Instant::now());
        self.host.wake_after(MEMBERSHIP_EVERY);
        if space.is_none() {
            out.push(Update::Loaded(Box::new(conversation(
                &spaces,
                None,
                None,
                &[],
                None,
                false,
                None,
                None,
                &[],
                &HashSet::new(),
            ))));
        }
        self.spaces = Some(spaces);
        if space.is_some() {
            self.navigate(space, None);
        }
    }

    /// Whether files can be attached to the open channel now (Attach
    /// files there).
    pub fn can_attach(&self) -> bool {
        self.token.is_some()
            && self.uploads.is_some()
            && self.channel.is_some()
            && self.chat_token.is_some()
            && self.can_here(permissions::ATTACH_FILES)
    }

    /// Refreshes the DM list (with the unread badges, as egui does).
    fn load_directs(&self) {
        if let Some(token) = &self.token {
            self.worker.send(Command::LoadDirects {
                generation: self.generation,
                token: token.clone(),
            });
        }
    }

    /// Opens a DM in place of the channel; the space's channels stay.
    pub fn open_direct(&mut self, id: String) {
        if self.direct.as_deref() != Some(id.as_str()) {
            self.navigate(None, Some(id));
        }
    }

    /// Your own DM: opened, or created first (egui's
    /// `select_or_create_self_direct`).
    pub fn open_self_direct(&mut self) {
        let me = self.account_id.clone();
        if let Some(d) = self
            .directs
            .iter()
            .find(|d| me.as_deref().is_some_and(|me| d.is_with(me)))
        {
            let id = d.id.clone();
            return self.open_direct(id);
        }
        if let Some(username) = self.username.clone() {
            self.create_direct(username);
        }
    }

    /// Whom the empty stage's Message button reaches: the open space's
    /// owner, when it has no channel to browse or invitation to accept and
    /// you can't create a channel.
    pub fn space_owner_to_message(&self) -> Option<&core::Member> {
        let d = self.detail.as_ref()?;
        if !d.has_no_channels() || self.can(caper_client::permissions::MANAGE_CHANNELS) {
            return None;
        }
        d.owner_other_than(self.account_id.as_deref())
    }

    /// The empty stage's Message button: opens your DM with the space's
    /// owner as it is (a pending request is previewed, not accepted), or
    /// starts it.
    pub fn message_space_owner(&mut self) {
        let Some(owner) = self.space_owner_to_message() else {
            return;
        };
        let (id, username) = (owner.id.clone(), owner.username.clone());
        let existing = self
            .directs
            .iter()
            .find(|d| d.group.is_none() && d.peer.as_ref().is_some_and(|p| p.id == id))
            .map(|d| d.id.clone());
        match existing {
            Some(direct) => self.open_direct(direct),
            None => self.create_direct(username),
        }
    }

    /// Starts a group with `usernames` (two or more), or reopens the one
    /// with exactly them unless `separate`; it opens like a created DM.
    pub fn create_group(&mut self, usernames: Vec<String>, separate: bool) {
        let Some(token) = self.token.clone() else {
            return;
        };
        self.navigation += 1;
        self.worker.send(Command::CreateGroup {
            generation: self.generation,
            navigation: self.navigation,
            token,
            usernames,
            separate,
        });
    }

    /// The group whose members are exactly `accounts` (you included): its
    /// ID and title.
    pub fn group_with(&self, accounts: &[&str]) -> Option<(String, String)> {
        core::group_with(&self.directs, accounts).map(|d| (d.id.clone(), d.title().to_owned()))
    }

    /// Opens the DM with `username`, creating it first when it is new.
    pub fn create_direct(&mut self, username: String) {
        let Some(token) = self.token.clone() else {
            return;
        };
        self.navigation += 1;
        self.worker.send(Command::CreateDirect {
            generation: self.generation,
            navigation: self.navigation,
            token,
            username,
        });
    }

    /// The open two-person DM, unless it is your own (or a group, or a feedback visit).
    pub fn open_direct_conversation(&self) -> Option<&core::DirectConversation> {
        if self.feedback_visit.is_some() {
            return None;
        }
        let id = self.direct.as_ref()?;
        self.directs.iter().find(|d| {
            &d.id == id
                && d.peer_id()
                    .is_some_and(|p| Some(p) != self.account_id.as_deref())
        })
    }

    /// The other person in the open two-person DM.
    pub fn open_direct_peer(&self) -> Option<&core::DirectPeer> {
        self.open_direct_conversation()?.peer.as_ref()
    }

    /// Whether DM `id` is a group.
    pub fn is_group(&self, id: &str) -> bool {
        self.directs.iter().any(|d| d.id == id && d.is_group())
    }

    /// The open group DM.
    pub fn open_group(&self) -> Option<&core::DirectConversation> {
        let id = self.direct.as_ref()?;
        self.directs.iter().find(|d| &d.id == id && d.is_group())
    }

    pub fn is_blocked(&self, account: &str) -> bool {
        self.blocks
            .as_ref()
            .is_some_and(|b| b.iter().any(|a| a.id == account))
    }

    /// `id`'s profile card from what is loaded (the open space's members,
    /// people you share a space with, your DMs), as every client builds it.
    pub fn profile_of(
        &self,
        entry: &core::Mention,
        author: Option<&core::Author>,
    ) -> Option<caper_client::mentions::Profile> {
        let me = self.account_id.as_deref();
        // A large space's later pages and search results know people too.
        let members: Vec<core::Member> = self
            .detail
            .iter()
            .flat_map(|d| &d.members)
            .chain(self.member_pages.iter().flat_map(|p| p.known()))
            .cloned()
            .collect();
        let members = members.as_slice();
        let mut profile = match author {
            Some(a) => Some(mentions::author_profile(
                a,
                me,
                members,
                &self.people,
                &self.directs,
            )),
            None => mentions::profile(entry, me, members, &self.people, &self.directs),
        }?;
        if profile.me {
            profile.username.clone_from(&self.username);
            profile.display_name = Some(self.account_name.clone());
            profile.avatar_id = self.account_avatar.mascot.map(i32::from);
            profile.avatar_asset = self.account_avatar.picture.as_ref().map(|p| p.0.clone());
            profile.avatar_url = self
                .account_avatar
                .picture
                .as_ref()
                .and_then(|p| p.1.clone());
        }
        Some(profile)
    }

    /// You blocked `id`, from Settings' list or their DM.
    pub fn blocked_person(&self, id: &str) -> bool {
        self.is_blocked(id) || self.directs.iter().any(|d| d.is_with(id) && d.blocked)
    }

    /// Sends the card's `text` to `person` (`open_only`: only opens their
    /// DM), creating the conversation when it is new, as egui's
    /// `profile_action`. False when it can't go now.
    pub fn profile_send(
        &mut self,
        person: &str,
        username: String,
        text: String,
        open_only: bool,
    ) -> bool {
        if self.token.is_none()
            || self
                .card
                .as_ref()
                .is_none_or(|c| c.person != person || c.sending || c.inviting.is_some())
        {
            return false;
        }
        let draft = self.profile_drafts.entry(person.into()).or_default();
        if !open_only && text.trim().is_empty() && draft.files.is_empty() && draft.retry.is_none() {
            return false;
        }
        if text.chars().count() > 4_000 && !open_only && draft.retry.is_none() {
            draft.error = Some("Messages can be at most 4,000 characters.".into());
            return false;
        }
        let send = if !open_only && draft.retry.is_some() {
            draft.retry.take().unwrap()
        } else {
            Box::new(caper_client::profile_dm::Send {
                person: person.into(),
                username,
                name: self.account_name.clone(),
                client_id: uuid::Uuid::new_v4().to_string(),
                text: if open_only { String::new() } else { text },
                files: if open_only {
                    Vec::new()
                } else {
                    draft.files.clone()
                },
                settings: self.uploads.clone(),
                cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                retrying: false,
                open_only,
                voice_only: false,
                gif: None,
                direct: None,
            })
        };
        self.dispatch_profile(send)
    }

    pub fn profile_voice(
        &mut self,
        person: &str,
        username: String,
        file: caper_client::profile_dm::File,
    ) {
        if !self.preferences.voice_send_on_stop() {
            self.profile_drafts
                .entry(person.into())
                .or_default()
                .files
                .push(file);
            self.upload_profile_files(person, &username);
            return;
        }
        self.dispatch_profile(Box::new(caper_client::profile_dm::Send {
            person: person.into(),
            username,
            name: self.account_name.clone(),
            client_id: uuid::Uuid::new_v4().to_string(),
            text: String::new(),
            files: vec![file],
            settings: self.uploads.clone(),
            cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            retrying: false,
            open_only: false,
            voice_only: true,
            gif: None,
            direct: None,
        }));
    }

    /// Eager uploads are account/recipient scoped, never the selected channel.
    pub fn upload_profile_files(&mut self, person: &str, username: &str) {
        let Some((_, api, token)) = self.profile_session() else {
            return;
        };
        let Some(settings) = &self.uploads else {
            return;
        };
        if let Some(draft) = self
            .profile_drafts
            .get_mut(person)
            .filter(|d| d.retry.is_none())
        {
            for file in &mut draft.files {
                if file.upload.is_none() && file.attachment.is_none() {
                    file.upload_eagerly(
                        &api,
                        &token,
                        (person, username, None),
                        settings,
                        &self.host,
                    );
                }
            }
        }
    }

    fn dispatch_profile(&mut self, send: Box<caper_client::profile_dm::Send>) -> bool {
        let Some(token) = self.token.clone() else {
            return false;
        };
        let Some(card) = self.card.as_mut().filter(|c| c.person == send.person) else {
            return false;
        };
        if card.sending || card.inviting.is_some() {
            return false;
        }
        self.profile_drafts
            .entry(send.person.clone())
            .or_default()
            .error = None;
        card.sending = true;
        card.error = None;
        // Opening shows only as its disabled button, as on web: a line here
        // would grow the card just before it closes.
        card.status = (!send.open_only).then(|| {
            if send.voice_only {
                "Sending voice message\u{2026}"
            } else {
                "Sending\u{2026}"
            }
            .into()
        });
        self.profile_cancel = Some(send.cancel.clone());
        self.worker.send(Command::SendProfile {
            epoch: self.account_epoch,
            person: send.person.clone(),
            token,
            send,
        });
        true
    }

    /// Who `@` can suggest, never yourself, and which specials apply, as on
    /// egui: a space channel offers its members, `everyone` and `here`; a
    /// DM, or a profile card's message to `peer`, offers `GET /api/people`
    /// plus the peer.
    pub fn mention_people(
        &self,
        peer: Option<mentions::Person>,
    ) -> (Vec<mentions::Person>, mentions::Specials) {
        let me = self.account_id.as_deref();
        let open = self
            .direct
            .as_ref()
            .and_then(|id| self.directs.iter().find(|d| &d.id == id));
        // As web: a group offers only its members, never you.
        if peer.is_none()
            && let Some(group) = open.and_then(|d| d.group.as_ref())
        {
            let people = group
                .others(me)
                .map(|p| mentions::Person {
                    username: p.username.clone(),
                    display_name: p.display_name.clone(),
                    avatar_id: p.avatar_id,
                    avatar_asset: p.avatar_asset.clone(),
                    avatar_url: p.avatar_url.clone(),
                    invited: false,
                })
                .collect();
            return (
                people,
                mentions::Specials {
                    channel: false,
                    feedback: true,
                },
            );
        }
        let dm_peer = open
            .and_then(|d| d.peer.as_ref())
            .map(|p| mentions::Person {
                username: p.username.clone(),
                display_name: p.display_name.clone(),
                avatar_id: p.avatar_id,
                avatar_asset: p.avatar_asset.clone(),
                avatar_url: p.avatar_url.clone(),
                invited: false,
            });
        if peer.is_some() || self.direct.is_some() {
            let mut people: Vec<mentions::Person> = self
                .people
                .iter()
                .filter(|p| Some(p.id.as_str()) != me)
                .map(mentions::Person::from)
                .collect();
            if let Some(peer) = peer.or(dm_peer)
                && !people.iter().any(|p| p.username == peer.username)
                && self.username.as_deref() != Some(peer.username.as_str())
            {
                people.push(peer);
            }
            return (
                people,
                mentions::Specials {
                    channel: false,
                    feedback: true,
                },
            );
        }
        let people = self
            .detail
            .as_ref()
            .filter(|d| self.space.as_ref() == Some(&d.space.id))
            .map_or_else(Vec::new, |d| {
                d.members
                    .iter()
                    .filter(|m| Some(m.id.as_str()) != me)
                    .map(mentions::Person::from)
                    .collect()
            });
        (
            people,
            mentions::Specials {
                channel: true,
                feedback: true,
            },
        )
    }

    /// Spaces you can invite to (Create invites) that `id` is not in (the
    /// open one only if they aren't), for the card's Invite to space.
    pub fn invitable_spaces(&self, id: &str) -> Vec<core::Space> {
        let me = self.account_id.as_deref();
        let member_of_open = self
            .detail
            .as_ref()
            .filter(|d| {
                d.members
                    .iter()
                    .chain(self.member_pages.iter().flat_map(|p| p.known()))
                    .any(|m| m.id == id)
            })
            .map(|d| d.space.id.as_str());
        self.spaces
            .iter()
            .flat_map(|s| &s.spaces)
            .filter(|s| {
                s.can(me, permissions::CREATE_INVITES) && member_of_open != Some(s.id.as_str())
            })
            .cloned()
            .collect()
    }

    /// Invites the card's person (`username`) to `space`.
    pub fn profile_invite(&mut self, space: core::Space, username: String, user: String) {
        self.card_request += 1;
        let request = self.card_request;
        let Some(card) = self.card.as_mut().filter(|c| c.person == user) else {
            return;
        };
        card.inviting = Some((request, space.id.clone()));
        card.error = None;
        card.status = None;
        self.account(AccountOperation::InviteToSpace {
            space,
            username,
            user,
            request,
        });
    }

    /// Whether a block or unblock is in flight.
    pub fn block_busy(&self) -> bool {
        self.block_busy
    }

    /// Server-stamped Caper identities, which can't be blocked (egui's
    /// `protected_account`).
    pub fn protected(&self, id: &str) -> bool {
        self.directs
            .iter()
            .flat_map(core::DirectConversation::people)
            .any(|p| p.id == id && (p.admin || p.team))
            || self.people.iter().any(|p| p.id == id && p.admin)
            || self
                .detail
                .iter()
                .flat_map(|d| &d.members)
                .any(|m| m.id == id && m.admin)
    }

    /// The bar replacing the open DM's composer: an incoming request's,
    /// or a blocked person's.
    pub fn dm_bar(&self) -> Option<crate::directs::Bar> {
        use crate::directs::{Bar, BarKind};
        if let Some(c) = self.open_preview() {
            return Some(Bar {
                kind: BarKind::Preview,
                name: c.name.clone(),
                username: String::new(),
                busy: self.joining.then_some(false),
                unblocking: false,
                protected: true,
                error: self.join_error.clone(),
            });
        }
        // Without Send messages a muted line replaces the composer.
        if self.direct.is_none()
            && self.channel.is_some()
            && self.detail.as_ref().is_some_and(|d| !d.space.demo)
            && !self.can_here(permissions::SEND_MESSAGES)
        {
            return Some(Bar {
                kind: BarKind::NoSend(permissions::send_denied(self.review_account)),
                name: String::new(),
                username: String::new(),
                busy: None,
                unblocking: false,
                protected: true,
                error: None,
            });
        }
        let d = self.open_direct_conversation()?;
        let peer = d.peer.as_ref()?;
        let kind = if d.status == core::DirectStatus::Incoming {
            BarKind::Request
        } else if d.blocked || self.is_blocked(&peer.id) {
            BarKind::Blocked
        } else {
            return None;
        };
        Some(Bar {
            kind,
            name: peer.display_name.clone(),
            username: peer.username.clone(),
            busy: self.answer,
            unblocking: self.block_busy,
            protected: self.protected(&peer.id),
            error: match kind {
                BarKind::Request => self.answer_error.clone(),
                BarKind::Blocked | BarKind::Preview => self.block_error.clone(),
                BarKind::NoSend(_) => None,
            },
        })
    }

    /// Above your own request's composer, until they accept.
    pub fn waiting_note(&self) -> Option<String> {
        let d = self.open_direct_conversation()?;
        let peer = d.peer.as_ref()?;
        (d.status == core::DirectStatus::Outgoing && !d.blocked && !self.is_blocked(&peer.id)).then(
            || {
                format!(
                    "Waiting for @{} to accept. They'll see your messages when they do.",
                    peer.username
                )
            },
        )
    }

    /// Whom the open DM's Block would block, and the request it declines.
    pub fn block_target(&self) -> Option<(core::BlockedAccount, Option<String>)> {
        let d = self.open_direct_conversation()?;
        let peer = d.peer.as_ref()?;
        (!self.protected(&peer.id)).then(|| {
            (
                peer.into(),
                (d.status == core::DirectStatus::Incoming).then(|| d.id.clone()),
            )
        })
    }

    /// Blocks `account` (the Block dialog's confirmation), declining
    /// `request` too.
    pub fn block(&mut self, account: core::BlockedAccount, request: Option<String>) {
        if self.protected(&account.id) {
            return;
        }
        self.block_busy = true;
        self.block_error = None;
        self.account(AccountOperation::SetBlock {
            account,
            blocked: true,
            request,
        });
    }

    /// Accepts or declines the open request.
    pub fn answer_request(&mut self, accept: bool) {
        let (Some(token), Some(id)) = (self.token.clone(), self.direct.clone()) else {
            return;
        };
        if self.answer.is_some() {
            return;
        }
        self.answer = Some(!accept);
        self.answer_error = None;
        let operation = if accept {
            AccountOperation::Accept(id)
        } else {
            AccountOperation::Decline(id)
        };
        self.worker.send(Command::Account {
            epoch: 0,
            token,
            operation,
        });
    }

    /// A declined request leaves the list; when it was open, the next
    /// request opens, else the space's first channel (egui's
    /// `leave_request`).
    fn leave_request(&mut self, id: &str) {
        self.directs.retain(|d| d.id != id);
        if self.direct.as_deref() != Some(id) {
            return;
        }
        let next = self
            .directs
            .iter()
            .find(|d| d.status == core::DirectStatus::Incoming)
            .map(|d| d.id.clone());
        match next {
            Some(next) => {
                self.requests_open = true;
                self.open_direct(next);
            }
            None => self.navigate(self.space.clone(), None),
        }
    }

    /// Refreshes the people the New DM dialog matches (egui's `load_people`).
    pub fn load_people(&self) {
        if let Some(token) = &self.token {
            self.worker.send(Command::LoadPeople {
                generation: self.generation,
                token: token.clone(),
            });
        }
    }

    /// People you share a space or a DM with (`GET /api/people`).
    pub fn people(&self) -> &[core::Person] {
        &self.people
    }

    /// Someone you already know, by exact username.
    pub fn person_named(&self, username: &str) -> Option<&core::Person> {
        self.people.iter().find(|p| p.username == username)
    }

    /// Looks a username up (`POST /api/dms/lookup`); returns the request,
    /// which `Update::DirectFound` answers.
    pub fn lookup_direct(&mut self, username: String) -> u64 {
        self.lookup += 1;
        if let Some(token) = self.token.clone() {
            self.worker.send(Command::LookupDirect {
                generation: self.generation,
                navigation: self.navigation,
                request: self.lookup,
                token,
                username,
            });
        }
        self.lookup
    }

    /// The open DM's header and empty note.
    pub fn direct_head(&self) -> Option<crate::model::Direct> {
        if let Some(visit) = &self.feedback_visit {
            return Some(crate::model::Direct {
                name: format!("{} · Feedback visit", visit.title),
                own: false,
                note: "Visiting as the Caper team. Replies are visible in this conversation. Return through Feedback in the sidebar.".into(),
            });
        }
        let id = self.direct.as_ref()?;
        let d = self.directs.iter().find(|d| &d.id == id);
        Some(crate::model::Direct {
            name: d.map_or_else(|| self.direct_name.clone(), |d| d.title().to_owned()),
            own: d.is_some_and(|d| self.account_id.as_deref().is_some_and(|me| d.is_with(me))),
            note: d.map_or_else(
                || "Only you and this person can read this conversation.".into(),
                core::DirectConversation::empty_note,
            ),
        })
    }

    /// The shown space's id, once its detail has loaded.
    pub fn detail_space_id(&self) -> Option<&str> {
        self.detail.as_ref().map(|d| d.space.id.as_str())
    }

    /// The space currently being opened, before its detail returns.
    pub fn pending_space(&self) -> Option<&str> {
        self.pending_space.as_deref()
    }

    /// Cancels an in-flight space switch when the user clicks back to the open space.
    pub fn cancel_pending_space(&mut self) -> bool {
        if self.pending_space.take().is_some() {
            self.navigation += 1;
            true
        } else {
            false
        }
    }

    /// The open channel's or DM's id.
    pub fn channel_id(&self) -> Option<&str> {
        self.channel.as_deref()
    }

    /// Asks for KLIPY's key while GIFs are unavailable, at most once a
    /// minute (egui's rule).
    fn check_klipy(&mut self) {
        let Some(token) = &self.token else { return };
        if self.klipy.is_none()
            && self
                .klipy_checked
                .is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(60))
        {
            self.klipy_checked = Some(std::time::Instant::now());
            self.worker.send(Command::Klipy {
                token: token.clone(),
            });
        }
    }

    /// Whether a GIF can be sent to the open channel now.
    pub fn can_gif(&self) -> bool {
        self.klipy.is_some()
            && self.token.is_some()
            && self.channel.is_some()
            && self.chat_token.is_some()
            && self.can_here(permissions::ATTACH_FILES)
    }

    /// Whether a profile card can send a GIF: the account has KLIPY.
    pub fn can_profile_gif(&self) -> bool {
        self.klipy.is_some() && self.token.is_some()
    }

    /// Sends a GIF chosen from `person`'s card on its own to their DM,
    /// keeping the card's draft. KLIPY hears of it once the send succeeds.
    pub fn profile_gif(
        &mut self,
        person: &str,
        username: String,
        gif: caper_client::klipy::Gif,
        share: caper_client::klipy::Share,
    ) -> bool {
        if self
            .profile_drafts
            .get(person)
            .is_some_and(|d| d.retry.is_some())
        {
            return false;
        }
        let client_id = uuid::Uuid::new_v4().to_string();
        self.shares.insert(client_id.clone(), share);
        let sent = self.dispatch_profile(Box::new(caper_client::profile_dm::Send {
            person: person.into(),
            username,
            name: self.account_name.clone(),
            client_id: client_id.clone(),
            text: String::new(),
            files: Vec::new(),
            settings: self.uploads.clone(),
            cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            retrying: false,
            open_only: false,
            voice_only: false,
            gif: Some(gif),
            direct: None,
        }));
        if !sent {
            self.shares.remove(&client_id);
        }
        sent
    }

    /// Sends a GIF chosen in the picker as its own message, replying to
    /// `reply_to`; with `thread`, into that root's thread (and to the
    /// channel too when its flag is set). KLIPY hears of it once the
    /// server confirms the send.
    pub fn send_gif(
        &mut self,
        gif: caper_client::klipy::Gif,
        share: caper_client::klipy::Share,
        reply_to: Option<String>,
        thread: Option<(String, bool)>,
    ) {
        let (Some(channel), Some(chat_token)) = (&self.channel, &self.chat_token) else {
            return;
        };
        let outgoing = core_worker::Outgoing {
            broadcast: thread.as_ref().is_some_and(|(_, b)| *b),
            thread_root_id: thread.map(|(root, _)| root),
            reply_to_id: reply_to,
            gif: Some(gif),
            ..core_worker::Outgoing::new(channel.clone(), String::new())
        };
        self.shares.insert(outgoing.client_id.clone(), share);
        let chat_token = chat_token.clone();
        self.dispatch(outgoing, chat_token);
    }

    /// Why Attach files is unavailable, as the egui client words it.
    pub fn attach_unavailable(&self) -> &'static str {
        if self.token.is_some() && !self.uploads_checked {
            "Checking file uploads\u{2026}"
        } else {
            "File uploads are unavailable"
        }
    }

    fn is_open_draft(&self, draft: &crate::uploads::Draft) -> bool {
        Some(&draft.upload.channel) == self.channel.as_ref()
            && draft.upload.thread_root_id.is_none()
    }

    /// Files for the next manual Send; automatic voice messages send alone.
    pub fn open_drafts(&self) -> Vec<&crate::uploads::Draft> {
        self.visible_drafts()
            .into_iter()
            .filter(|d| d.auto_send.is_none())
            .collect()
    }

    /// Also show uploading/sending voice messages without consuming the draft.
    pub fn visible_drafts(&self) -> Vec<&crate::uploads::Draft> {
        self.drafts
            .iter()
            .filter(|d| self.is_open_draft(d))
            .collect()
    }

    /// Manual-send files belong to exactly one channel or thread composer.
    pub fn composer_drafts(&self, root: Option<&str>) -> Vec<&crate::uploads::Draft> {
        self.drafts
            .iter()
            .filter(|d| {
                Some(d.upload.channel.as_str()) == self.channel.as_deref()
                    && d.upload.thread_root_id.as_deref() == root
                    && d.auto_send.is_none()
            })
            .collect()
    }

    /// The open space channel's ID, if any.
    pub fn open_channel(&self) -> Option<&str> {
        self.channel.as_deref()
    }

    /// Stashes the open channel's manual-send drafts while an inline edit owns
    /// the composer, without cancelling their uploads.
    pub fn stash_open_drafts(&mut self) -> Vec<crate::uploads::Draft> {
        let mut kept = Vec::new();
        let mut stashed = Vec::new();
        for draft in std::mem::take(&mut self.drafts) {
            if self.is_open_draft(&draft) && draft.auto_send.is_none() {
                stashed.push(draft);
            } else {
                kept.push(draft);
            }
        }
        self.drafts = kept;
        stashed
    }

    /// Restores drafts previously returned by `stash_open_drafts`.
    pub fn restore_open_drafts(&mut self, drafts: Vec<crate::uploads::Draft>) {
        self.drafts.extend(drafts);
    }

    /// Loads an edited message's current attachments as ready composer tiles
    /// (`synced = true`, so removing them never cancels the server asset).
    pub fn seed_edit_attachments(&mut self, message: &core::Message) {
        let Some(channel) = self.channel.clone() else {
            return;
        };
        let mut added = Vec::new();
        for attachment in &message.content.attachments {
            self.draft_keys += 1;
            let key = self.draft_keys;
            added.push(key);
            self.drafts.push(crate::uploads::Draft::new(
                caper_client::drafts::Upload::synced(
                    key,
                    channel.clone(),
                    None,
                    attachment.clone(),
                ),
            ));
        }
        let Some(token) = &self.token else {
            return;
        };
        for d in self.drafts.iter().filter(|d| added.contains(&d.upload.key)) {
            if let Some(url) = d.upload.thumbnail_url() {
                self.worker.send(Command::DraftThumbnail {
                    key: d.upload.key,
                    token: token.clone(),
                    url: url.to_owned(),
                });
            }
        }
    }

    /// Clears the open channel's edit drafts when an inline edit finishes or
    /// cancels. Newly uploaded files are cancelled on the server only when
    /// `cancel_new_uploads` is true; existing (`synced`) attachments are never
    /// cancelled.
    pub fn clear_edit_drafts(&mut self, cancel_new_uploads: bool) {
        let mut kept = Vec::new();
        let mut removed = Vec::new();
        for draft in std::mem::take(&mut self.drafts) {
            if self.is_open_draft(&draft) && draft.auto_send.is_none() {
                removed.push(draft);
            } else {
                kept.push(draft);
            }
        }
        self.drafts = kept;
        for draft in removed {
            self.cancel_draft_edit(draft.upload.key);
            if cancel_new_uploads {
                self.release_draft(draft);
            } else {
                draft.upload.abandon();
            }
        }
    }

    /// Stages picked, dropped or pasted files in the open channel's
    /// composer and starts uploading them; at most ten. Returns the
    /// error to show when some (or all) did not fit.
    pub fn add_files(
        &mut self,
        files: Vec<(
            std::path::PathBuf,
            Option<Arc<caper_client::uploads::Scratch>>,
        )>,
        root: Option<&str>,
    ) -> Option<String> {
        if files.is_empty() {
            return None;
        }
        let (Some(token), Some(settings), Some(channel)) = (
            self.token.clone(),
            self.uploads.clone(),
            self.channel.clone(),
        ) else {
            return Some(self.attach_unavailable().into());
        };
        let used = self.composer_drafts(root).len();
        let room = caper_client::uploads::MAX_ATTACHMENTS.saturating_sub(used);
        if room == 0 {
            return Some(caper_client::drafts::room_error(0));
        }
        let error = (files.len() > room).then(|| caper_client::drafts::room_error(room));
        let target = (channel.clone(), root.map(str::to_owned));
        for (path, scratch) in files.into_iter().take(room) {
            let source = scratch
                .is_none()
                .then(|| caper_client::drafts::source_key(&path))
                .flatten();
            // The same file removed moments ago comes back as it was.
            if let Some(mut draft) = source
                .as_ref()
                .and_then(|source| self.parked.restore(&target, source))
            {
                draft.upload.spoiler = false;
                self.drafts.push(draft);
                continue;
            }
            self.draft_keys += 1;
            let name = if scratch.is_some() {
                "Pasted image.png".to_owned()
            } else {
                path.file_name()
                    .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned())
            };
            let mut upload = caper_client::drafts::Upload::picked(
                self.draft_keys,
                channel.clone(),
                root.map(str::to_owned),
                name,
                Some(path),
            );
            upload.source_scratch = scratch;
            upload.source_key = source;
            self.worker
                .send(upload.command(token.clone(), settings.clone()));
            self.drafts.push(crate::uploads::Draft::new(upload));
        }
        error
    }

    /// Why a recording can't become a voice message here: one per
    /// message, within the attachment limit (egui's `voice_note_blocked`).
    pub fn voice_note_blocked(&self) -> Option<&'static str> {
        let drafts = self.open_drafts();
        (drafts.iter().any(|d| d.upload.voice().is_some())
            || drafts.len() >= caper_client::uploads::MAX_ATTACHMENTS)
            .then_some("Remove the voice message to record another")
    }

    /// Uploads a voice note and sends it directly (used by the inline voice-note
    /// preview pill's Send button). Returns whether the caller should consume its
    /// reply, never its text.
    pub fn send_voice_now(
        &mut self,
        prepared: Arc<caper_client::uploads::Prepared>,
        reply: Option<String>,
    ) -> Result<bool, String> {
        let (Some(token), Some(settings), Some(channel)) = (
            self.token.clone(),
            self.uploads.clone(),
            self.channel.clone(),
        ) else {
            return Err(self.attach_unavailable().into());
        };
        let auto_send = Some(crate::uploads::AutoSend {
            client_id: uuid::Uuid::new_v4().to_string(),
            chat_token: self
                .chat_token
                .clone()
                .ok_or("The conversation is not connected.")?,
            reply,
            sending: false,
            attempted: false,
        });
        self.draft_keys += 1;
        let mut upload =
            caper_client::drafts::Upload::recorded(self.draft_keys, channel, None, prepared);
        upload.restart();
        self.worker.send(upload.command(token, settings));
        let mut draft = crate::uploads::Draft::new(upload);
        draft.auto_send = auto_send;
        self.drafts.push(draft);
        Ok(true)
    }

    /// Uploads a recording as a staged draft without auto-sending (used when
    /// attaching a voice note to a message being edited).
    pub fn stage_voice_draft(
        &mut self,
        prepared: Arc<caper_client::uploads::Prepared>,
    ) -> Result<(), String> {
        let (Some(token), Some(settings), Some(channel)) = (
            self.token.clone(),
            self.uploads.clone(),
            self.channel.clone(),
        ) else {
            return Err(self.attach_unavailable().into());
        };
        if let Some(blocked) = self.voice_note_blocked() {
            return Err(blocked.into());
        }
        self.draft_keys += 1;
        let mut upload =
            caper_client::drafts::Upload::recorded(self.draft_keys, channel, None, prepared);
        upload.restart();
        self.worker.send(upload.command(token, settings));
        self.drafts.push(crate::uploads::Draft::new(upload));
        Ok(())
    }

    /// Uploads a recording now. When enabled, it sends alone with the reply.
    /// Returns whether the caller should consume its reply, never its text.
    pub fn stage_voice(
        &mut self,
        prepared: Arc<caper_client::uploads::Prepared>,
        reply: Option<String>,
    ) -> Result<bool, String> {
        let (Some(token), Some(settings), Some(channel)) = (
            self.token.clone(),
            self.uploads.clone(),
            self.channel.clone(),
        ) else {
            return Err(self.attach_unavailable().into());
        };
        if let Some(blocked) = self.voice_note_blocked() {
            return Err(blocked.into());
        }
        let auto = self.preferences.voice_send_on_stop();
        let auto_send = if auto {
            Some(crate::uploads::AutoSend {
                client_id: uuid::Uuid::new_v4().to_string(),
                chat_token: self
                    .chat_token
                    .clone()
                    .ok_or("The conversation is not connected.")?,
                reply,
                sending: false,
                attempted: false,
            })
        } else {
            None
        };
        self.draft_keys += 1;
        let mut upload =
            caper_client::drafts::Upload::recorded(self.draft_keys, channel, None, prepared);
        upload.restart();
        self.worker.send(upload.command(token, settings));
        let mut draft = crate::uploads::Draft::new(upload);
        draft.auto_send = auto_send;
        self.drafts.push(draft);
        Ok(auto)
    }

    fn send_voice(&mut self, key: u64) {
        let Some(d) = self.drafts.iter_mut().find(|d| d.upload.key == key) else {
            return;
        };
        let Some(send) = d.auto_send.as_mut() else {
            return;
        };
        if send.sending || d.upload.uploading || d.upload.error.is_some() {
            return;
        }
        let Some(file) = &d.upload.attachment else {
            return;
        };
        send.sending = true;
        send.attempted = true;
        self.worker.send(Command::Send {
            generation: self.generation,
            token: self.token.clone(),
            chat_token: send.chat_token.clone(),
            channel: d.upload.channel.clone(),
            client_id: send.client_id.clone(),
            text: String::new(),
            thread_root_id: None,
            broadcast: false,
            reply_to_id: send.reply.clone(),
            attachment_ids: vec![file.id.clone()],
            spoiler_attachment_ids: Vec::new(),
            gif: None,
            suppress_embeds: false,
        });
    }

    /// Navigation/logout cancel unfinished uploads, but never delete an asset
    /// whose send has already reached the server (including a lost response).
    fn discard_voice_sends(&mut self) {
        let mut ids = Vec::new();
        self.drafts.retain(|d| {
            let Some(send) = &d.auto_send else {
                return true;
            };
            d.upload.abandon();
            if !send.attempted
                && let Some(file) = &d.upload.attachment
            {
                ids.push(file.id.clone());
            }
            false
        });
        self.cancel_assets(ids);
    }

    /// A recording's words: live dictation's final words when `live` has
    /// them, otherwise `POST /api/dictation`'s. Its key, or None when signed
    /// out.
    pub fn dictate(
        &mut self,
        audio: Arc<[u8]>,
        content_type: String,
        live: Option<caper_client::voice_note::LiveDictation>,
    ) -> Option<u64> {
        let token = self.token.clone()?;
        self.dictations += 1;
        self.worker.send(Command::Dictate {
            token,
            key: self.dictations,
            audio,
            content_type,
            live,
        });
        Some(self.dictations)
    }

    /// The link card for `draft`, the main composer's or (with `thread`) the
    /// open thread's reply box: takes an answer that arrived, then asks
    /// about the draft's link once it has stayed for the debounce. Whether
    /// the card changed, and when to look again.
    pub fn preview_tick(&mut self, thread: bool, draft: &str) -> (bool, Option<Duration>) {
        let (preview, pending) = if thread {
            (&mut self.thread_preview, &mut self.thread_preview_pending)
        } else {
            (&mut self.preview, &mut self.preview_pending)
        };
        let before = preview.card().cloned();
        if let Some(receiver) = pending.as_ref()
            && let Ok((url, embed)) = receiver.try_recv()
        {
            *pending = None;
            preview.answer(url, embed);
        }
        let mut wait = None;
        match preview.due(draft, self.token.is_some(), std::time::Instant::now()) {
            (Some(url), _) => {
                if let (Some(api), Some(token)) = (self.media.api().cloned(), self.token.clone()) {
                    let (sender, receiver) = std::sync::mpsc::channel();
                    let host = self.host.clone();
                    std::thread::spawn(move || {
                        let embed = api.embed_preview(&token, &url);
                        let _ = sender.send((url, embed));
                        host.wake();
                    });
                    *pending = Some(receiver);
                }
            }
            (None, after) => wait = after,
        }
        (before.as_ref() != preview.card(), wait)
    }

    /// Removes a composer file. An unedited picked file is parked for
    /// `REMOVAL_GRACE`, still uploading, in case it is added again; anything
    /// else stops its upload and gives up the server's copy now.
    pub fn remove_draft(&mut self, key: u64) {
        self.cancel_draft_edit(key);
        if let Some(i) = self.drafts.iter().position(|d| d.upload.key == key) {
            if self.drafts[i].auto_send.as_ref().is_some_and(|s| s.sending) {
                return;
            }
            let draft = self.drafts.remove(i);
            match draft
                .upload
                .parkable()
                .filter(|_| draft.auto_send.is_none())
            {
                Some(source) => {
                    let target = (
                        draft.upload.channel.clone(),
                        draft.upload.thread_root_id.clone(),
                    );
                    self.parked
                        .park(target, source, draft, std::time::Instant::now());
                }
                None => self.release_draft(draft),
            }
        }
    }

    /// Stops a removed file's upload and gives up the server's copy. Another
    /// device's file (a synced draft's) is only dropped, never cancelled.
    fn release_draft(&self, draft: crate::uploads::Draft) {
        draft.upload.abandon();
        if !draft.upload.synced
            && !draft.auto_send.as_ref().is_some_and(|s| s.attempted)
            && let Some(file) = draft.upload.attachment
        {
            self.cancel_assets(vec![file.id]);
        }
    }

    /// Releases parked files whose grace ended by `now`; how long until the
    /// next one's ends.
    pub fn release_expired(&mut self, now: std::time::Instant) -> Option<Duration> {
        for draft in self.parked.expired(now) {
            self.release_draft(draft);
        }
        self.parked.next_due(now)
    }

    /// Releases every parked file now: signing out or leaving.
    fn release_parked(&mut self) {
        for draft in self.parked.take_all() {
            self.release_draft(draft);
        }
    }

    pub fn toggle_spoiler(&mut self, key: u64) {
        if let Some(d) = self.drafts.iter_mut().find(|d| d.upload.key == key) {
            d.upload.spoiler = !d.upload.spoiler;
        }
    }

    /// Stage an edited replacement separately. Never consume the original
    /// draft or its server reservation until preparation and upload succeed.
    pub fn save_draft_edit(
        &mut self,
        key: u64,
        edit: Option<caper_client::attachment_edit::Edit>,
    ) -> Result<(), &'static str> {
        let (Some(token), Some(settings)) = (self.token.clone(), self.uploads.clone()) else {
            return Err("Uploads are unavailable. Your original attachment is unchanged.");
        };
        if self.edit_upload.is_some() {
            return Err("An attachment edit is already uploading.");
        }
        let d = self
            .drafts
            .iter()
            .find(|d| d.upload.key == key)
            .ok_or("The attachment is no longer available.")?;
        let source = &d.upload;
        let path = source
            .local_path
            .clone()
            .ok_or("The original file is unavailable.")?;
        self.draft_keys += 1;
        let mut replacement = caper_client::drafts::Upload::picked(
            self.draft_keys,
            source.channel.clone(),
            source.thread_root_id.clone(),
            source.source_name.clone(),
            Some(path),
        );
        replacement.slot = source.slot;
        replacement.spoiler = source.spoiler;
        replacement.source_scratch = source.source_scratch.clone();
        replacement.edit = edit;
        self.worker.send(replacement.command(token, settings));
        self.edit_upload = Some((key, crate::uploads::Draft::new(replacement)));
        Ok(())
    }

    pub fn cancel_draft_edit(&mut self, key: u64) {
        if self
            .edit_upload
            .as_ref()
            .is_some_and(|(old, _)| *old == key)
            && let Some((_, replacement)) = self.edit_upload.take()
        {
            replacement.upload.abandon();
        }
    }

    /// Uploads a failed or expired file again.
    pub fn retry_draft(&mut self, key: u64) {
        let (Some(token), Some(settings)) = (self.token.clone(), self.uploads.clone()) else {
            return;
        };
        let Some(d) = self.drafts.iter_mut().find(|d| d.upload.key == key) else {
            return;
        };
        if let Some(send) = &d.auto_send {
            if send.sending {
                return;
            }
            // Retry the exact send after an uncertain response. Reuploading or
            // deleting its asset could damage an already accepted message.
            if send.attempted {
                d.upload.error = None;
                self.send_voice(key);
                return;
            }
        }
        let Some(old) = d.upload.restart() else {
            return;
        };
        self.worker.send(d.upload.command(token, settings));
        if let Some(old) = old {
            self.cancel_assets(vec![old.id]);
        }
    }

    pub(crate) fn cancel_assets(&self, ids: Vec<String>) {
        if let Some(token) = &self.token
            && !ids.is_empty()
        {
            self.worker.send(Command::CancelAssets {
                token: token.clone(),
                ids,
            });
        }
    }

    /// Sends `text` with the open channel's composer files once they are
    /// all uploaded: failed or expired ones start again and the send waits
    /// (`Sent::Waiting`). Sent files leave the composer.
    pub fn send_with_files(
        &mut self,
        text: String,
        reply_to: Option<String>,
        thread: Option<(String, bool)>,
    ) -> Sent {
        let root = thread.as_ref().map(|(root, _)| root.as_str());
        let keys: Vec<u64> = self
            .composer_drafts(root)
            .iter()
            .map(|d| d.upload.key)
            .collect();
        if self
            .edit_upload
            .as_ref()
            .is_some_and(|(old, _)| keys.contains(old))
        {
            return Sent::Waiting;
        }
        for key in &keys {
            self.retry_draft(*key);
        }
        if self
            .composer_drafts(root)
            .iter()
            .any(|d| d.upload.uploading || d.upload.needs_upload())
        {
            return Sent::Waiting;
        }
        let (Some(channel), Some(chat_token)) = (&self.channel, &self.chat_token) else {
            return Sent::Waiting;
        };
        let files: Vec<_> = self
            .composer_drafts(root)
            .iter()
            .filter_map(|d| d.upload.send_attachment())
            .collect();
        // A removed card sends the message without previews.
        let suppress_embeds = if thread.is_some() {
            self.thread_preview.removed(&text)
        } else {
            self.preview.removed(&text)
        };
        let outgoing = core_worker::Outgoing {
            broadcast: thread.as_ref().is_some_and(|(_, broadcast)| *broadcast),
            thread_root_id: thread.map(|(root, _)| root),
            reply_to_id: reply_to,
            spoiler_attachment_ids: files
                .iter()
                .filter(|f| f.spoiler)
                .map(|f| f.id.clone())
                .collect(),
            attachment_ids: files.into_iter().map(|f| f.id).collect(),
            suppress_embeds,
            ..core_worker::Outgoing::new(channel.clone(), text)
        };
        let chat_token = chat_token.clone();
        self.dispatch(outgoing, chat_token);
        // The message owns the files now: nothing is cancelled.
        self.drafts.retain(|d| !keys.contains(&d.upload.key));
        Sent::Sent
    }

    /// Opens a space (its last visited joined channel, or first joined, unless
    /// `channel` is given) or a channel. The open conversation stays until the
    /// new one loads.
    pub fn navigate(&mut self, space: Option<String>, channel: Option<String>) {
        if let Some(typing) = self.typing.stop() {
            self.send_typing(typing);
        }
        self.navigation += 1;
        self.pending_space = if space.is_some() && (self.space != space || self.direct.is_some()) {
            space.clone()
        } else {
            None
        };
        let preferred = if channel.is_none() {
            space
                .as_deref()
                .and_then(|id| self.last_channel.get(id).cloned())
        } else {
            None
        };
        self.join_error = None;
        self.marked = None;
        let visiting = self.report_target.as_ref().is_some_and(|(n, t)| {
            *n == self.navigation && channel.as_deref() == Some(t.channel.as_str())
        });
        // A visit's unread snapshot loads beside its history, not after it.
        self.prefetch = None;
        if self.token.is_some() {
            self.next_visit += 1;
            self.prefetch = Some((self.navigation, self.next_visit, None));
            self.load_unread(Some(self.next_visit));
        }
        self.worker.send(Command::PrepareNavigation {
            generation: self.generation,
            navigation: self.navigation,
            token: self.token.clone(),
            space,
            channel,
            name: self.name.clone(),
            cached: None,
            visit: visiting,
            preferred,
        });
    }

    /// The main composer changed: announces your typing, or its end.
    pub fn typed(&mut self, draft: &str) {
        if let Some(typing) = self.typing.edited(draft, Instant::now()) {
            self.send_typing(typing);
        }
    }

    /// Expires who is typing and ends yours after a pause. True when the
    /// row changed.
    pub fn typing_tick(&mut self) -> bool {
        let (send, changed) = self.typing.tick(Instant::now());
        if let Some(typing) = send {
            self.send_typing(typing);
        }
        changed
    }

    fn send_typing(&mut self, typing: bool) {
        let (Some(chat_token), Some(channel)) = (&self.chat_token, &self.channel) else {
            return;
        };
        self.worker.send(Command::Typing {
            token: self.token.clone(),
            chat_token: chat_token.clone(),
            channel: channel.clone(),
            typing,
        });
    }

    /// Sends `text` to the open channel, replying to message `reply_to`;
    /// with `thread`, into that root's thread (and to the channel too when
    /// its flag is set). A channel message comes back as it shows while it
    /// sends, keyed by its client message ID, until the server's copy (with
    /// that `client_message_id`) replaces it.
    pub fn send(
        &self,
        text: String,
        reply_to: Option<String>,
        thread: Option<(String, bool)>,
    ) -> Option<core::Message> {
        let (Some(channel), Some(chat_token)) = (&self.channel, &self.chat_token) else {
            return None;
        };
        // A removed card sends without previews: the channel composer's,
        // or the reply box's for a thread reply.
        let suppress_embeds = if thread.is_some() {
            self.thread_preview.removed(&text)
        } else {
            self.preview.removed(&text)
        };
        let outgoing = core_worker::Outgoing {
            broadcast: thread.as_ref().is_some_and(|(_, b)| *b),
            thread_root_id: thread.map(|(root, _)| root),
            reply_to_id: reply_to,
            suppress_embeds,
            ..core_worker::Outgoing::new(channel.clone(), text)
        };
        let pending = outgoing
            .thread_root_id
            .is_none()
            .then(|| self.pending(&outgoing))
            .flatten();
        if pending.is_some() {
            self.sending.borrow_mut().insert(outgoing.client_id.clone());
        }
        self.dispatch(outgoing, chat_token.clone());
        pending
    }

    /// `outgoing` as your message while it sends: now, by you, quoting the
    /// message it replies to.
    fn pending(&self, outgoing: &core_worker::Outgoing) -> Option<core::Message> {
        let mut m: core::Message = serde_json::from_value(serde_json::json!({
            "id": outgoing.client_id,
            "channelId": outgoing.channel,
            "seq": "0",
            "createdAt": chrono::Utc::now().to_rfc3339(),
            "clientMessageId": outgoing.client_id,
            "author": self.author.as_ref()?,
            "content": { "version": 1, "type": "text", "text": outgoing.text },
        }))
        .ok()?;
        m.reply_to = outgoing
            .reply_to_id
            .as_deref()
            .and_then(|id| self.timeline.get(id))
            .map(core::MessageReply::from_message);
        Some(m)
    }

    /// Sends `outgoing`, keeping it until the server confirms it.
    fn dispatch(&self, outgoing: core_worker::Outgoing, chat_token: String) {
        self.worker
            .send(outgoing.command(self.generation, self.token.clone(), chat_token));
        self.outgoing.borrow_mut().insert(
            outgoing.client_id.clone(),
            OutgoingSend {
                outgoing,
                unconfirmed: false,
                retry_attempts: 0,
                retry_at: None,
            },
        );
    }

    /// Back online: each send whose outcome was unknown goes again unchanged.
    fn resend_unconfirmed(&self) {
        let Some(chat_token) = &self.chat_token else {
            return;
        };
        for entry in self.outgoing.borrow_mut().values_mut() {
            if entry.unconfirmed && self.channel.as_deref() == Some(entry.outgoing.channel.as_str())
            {
                entry.unconfirmed = false;
                entry.retry_at = None;
                self.worker.send(entry.outgoing.command(
                    self.generation,
                    self.token.clone(),
                    chat_token.clone(),
                ));
            }
        }
    }

    /// Retries unconfirmed sends whose backoff timer (`3s`, `10s`, `30s`) has
    /// elapsed while the gateway is online, and schedules the next wake.
    fn retry_due_unconfirmed(&self) {
        if !self.gateway_online {
            return;
        }
        let Some(chat_token) = &self.chat_token else {
            return;
        };
        let now = Instant::now();
        let mut next_wait: Option<Duration> = None;
        for entry in self.outgoing.borrow_mut().values_mut() {
            if !entry.unconfirmed
                || self.channel.as_deref() != Some(entry.outgoing.channel.as_str())
            {
                continue;
            }
            let Some(at) = entry.retry_at else {
                continue;
            };
            if now >= at {
                entry.unconfirmed = false;
                entry.retry_at = None;
                entry.retry_attempts += 1;
                self.worker.send(entry.outgoing.command(
                    self.generation,
                    self.token.clone(),
                    chat_token.clone(),
                ));
            } else {
                let wait = at.saturating_duration_since(now);
                next_wait = Some(next_wait.map_or(wait, |cur| cur.min(wait)));
            }
        }
        if let Some(wait) = next_wait {
            self.host.wake_after(wait);
        }
    }

    /// The open channel's gateway position.
    fn seq(&self) -> u64 {
        self.timeline.cursor().parse().unwrap_or(0)
    }

    /// After a gateway update for message `id`: the messages it (and any
    /// buffered ones it released) made visible, past sequence `old`, and the
    /// message's own new state. A gap the core cannot bridge reloads the
    /// channel, as the egui client does.
    fn publish(
        &mut self,
        old: u64,
        applied: Result<core::Apply, String>,
        id: &str,
        out: &mut Vec<Update>,
    ) {
        match applied {
            Ok(core::Apply::Resync) | Err(_) => return self.reload(),
            Ok(core::Apply::Buffered) => return,
            Ok(core::Apply::Applied | core::Apply::Duplicate) => {}
        }
        let mut root = None;
        let mut deleted = false;
        if let Some(m) = self.timeline.get(id) {
            root = m.thread_root_id.clone();
            deleted = m.is_deleted();
        }
        for m in self.timeline.messages_after(old) {
            if m.id != id && self.in_channel(m) {
                out.push(Update::Message(Box::new(self.shown(m))));
            }
        }
        // When a message is deleted, republish loaded messages that quote it so
        // their reply previews stop showing the deleted content immediately.
        if deleted {
            for m in self.timeline.messages() {
                if m.id != id
                    && m.seq.parse::<u64>().is_ok_and(|seq| seq <= old)
                    && m.reply_to.as_ref().is_some_and(|r| r.id == id)
                    && self.in_channel(m)
                {
                    out.push(Update::Message(Box::new(self.shown(m))));
                }
            }
        }
        // A thread reply also changes its root's summary.
        for id in [Some(id), root.as_deref()].into_iter().flatten() {
            if let Some(m) = self.timeline.get(id).filter(|m| self.in_channel(m)) {
                out.push(Update::Message(Box::new(self.shown(m))));
            }
        }
        if self.in_thread(id) || root.is_some_and(|r| self.in_thread(&r)) {
            out.push(Update::Thread);
        }
    }

    /// Whether `m` is one of the channel's rows (not a thread-only reply or
    /// a message only a thread loaded).
    fn in_channel(&self, m: &core::Message) -> bool {
        m.is_channel_message() && !self.thread_only.contains(&m.id) && self.in_window(m)
    }

    /// Whether `m` falls inside the shown window (always, at the latest).
    fn in_window(&self, m: &core::Message) -> bool {
        let Some((start, end)) = self.window else {
            return true;
        };
        core::sequence(&m.seq).is_ok_and(|seq| seq >= start && end.is_none_or(|end| seq <= end))
    }

    /// Newer messages exist after the shown window: "Load newer messages"
    /// ends the history, and the "You're viewing older messages" toast
    /// always shows.
    pub fn has_newer(&self) -> bool {
        self.window.is_some_and(|(_, end)| end.is_some())
    }

    /// View original on a reply's quote: the original's thread for a thread
    /// reply, the shown row when it is loaded, or the history around it.
    pub fn view_original(&mut self, id: &str, thread_root: Option<&str>) {
        if let Some(root) = thread_root {
            self.open_thread_at(root, id);
            return;
        }
        if self
            .timeline
            .messages()
            .any(|m| m.id == id && self.in_channel(m))
        {
            self.queued.push(Update::Focus(id.to_owned()));
            return;
        }
        self.load_context(id.to_owned(), false);
    }

    /// The next page after the shown window.
    pub fn load_newer(&mut self) {
        if self.context_loading {
            return;
        }
        if let Some((_, Some(end))) = self.window {
            self.load_context(end.to_string(), true);
        }
    }

    /// Leaves the window for the channel's latest history (the toast's
    /// Jump to latest, and End).
    pub fn back_to_latest(&mut self) {
        self.reload();
    }

    fn load_context(&mut self, anchor: String, newer: bool) {
        let Some(channel) = self.channel.clone() else {
            return;
        };
        // Older pages and context for the previous view drop.
        self.navigation += 1;
        self.loading_older = false;
        self.context_loading = true;
        self.worker.send(Command::LoadContext {
            generation: self.generation,
            request: self.navigation,
            token: self.token.clone(),
            channel,
            root: None,
            anchor,
            newer,
        });
        self.queued.push(Update::OlderState);
    }

    /// Whether message `id` is the open thread's root or one of its replies.
    fn in_thread(&self, id: &str) -> bool {
        let Some(t) = &self.thread else {
            return false;
        };
        id == t.root
            || self
                .timeline
                .get(id)
                .is_some_and(|m| m.thread_root_id.as_deref() == Some(&t.root))
    }

    /// A message as the viewer sees it: your pending reactions drawn over
    /// the server's counts, and blocked reply quotes redacted.
    fn shown(&self, m: &core::Message) -> core::Message {
        let mut m = self.mutations.project(m).into_owned();
        m.reactions = self
            .reactions
            .projected(&m.reactions, &m.id, self.me.as_deref());
        if let Some(r) = m.reply_to.as_mut()
            && self.is_blocked(&r.author.id)
        {
            r.author.name = "Blocked message".to_owned();
            r.author.avatar_id = None;
            r.author.avatar_asset = None;
            r.author.avatar_url = None;
            r.text.clear();
            r.full_text = None;
            r.has_attachments = false;
            r.mentions.clear();
            r.attachments.clear();
            r.gif = None;
            r.embeds.clear();
            r.deleted = false;
        }
        m
    }

    /// Message `id` again, after its pending reactions changed.
    fn republish(&mut self, id: &str) {
        if let Some(m) = self.timeline.get(id)
            && self.in_channel(m)
        {
            let shown = self.shown(m);
            self.queued.push(Update::Message(Box::new(shown)));
        }
        if self.in_thread(id) {
            self.queued.push(Update::Thread);
        }
    }

    /// You react with `emoji` to message `id` (or take it back): shown at
    /// once, sent through the shared queue.
    pub fn react(&mut self, id: &str, emoji: &str, active: bool) {
        if self.chat_token.is_none()
            || self.channel.is_none()
            || (active && !self.can_here(permissions::ADD_REACTIONS))
        {
            return;
        }
        self.reactions.set(id, emoji, active);
        self.send_next_reaction(id);
        self.republish(id);
    }

    /// Starts reading who reacted to message `id` unless its current
    /// reaction revision is known or already loading, as egui's hover card.
    pub fn load_reactors(&mut self, id: &str) {
        let Some(m) = self.reactor_message(id) else {
            return;
        };
        let revision = m.reaction_seq.clone().unwrap_or_else(|| "0".into());
        if self
            .reactors
            .get(id)
            .is_some_and(|cached| !cached.wants_request(&revision))
        {
            return;
        }
        let channel = m.channel_id.clone();
        if self.reactors.len() >= REACTOR_CACHE_LIMIT && !self.reactors.contains_key(id) {
            self.reactors.clear();
        }
        let now = std::time::Instant::now();
        self.reactors
            .entry(id.to_owned())
            .and_modify(|cached| {
                cached.revision = revision.clone();
                cached.state = ReactorState::Loading(now);
            })
            .or_insert_with(|| ReactorCache {
                revision: revision.clone(),
                state: ReactorState::Loading(now),
                groups: Vec::new(),
            });
        self.worker.send(Command::LoadReactors {
            generation: self.generation,
            token: self.token.clone(),
            channel,
            message: id.to_owned(),
            revision,
        });
    }

    /// The live reaction snapshot, including a thread reply or a pinned row.
    pub fn reactor_message(&self, id: &str) -> Option<core::Message> {
        self.timeline
            .messages()
            .chain(self.timeline.pinned_messages())
            .find(|m| m.id == id)
            .map(|m| self.shown(m))
            .filter(|m| !m.is_deleted())
    }

    pub fn reactor_cache(&self, id: &str) -> Option<&ReactorCache> {
        self.reactors.get(id)
    }

    /// The open conversation's pins as egui's Pins dialog lists them, newest
    /// pin first with pending pins and unpins applied: one ungrouped card
    /// each, dated in full, with whether you pinned it and its thread root.
    pub fn pinned_view(&self) -> Option<(Conversation, Vec<(bool, Option<String>)>)> {
        self.channel.as_ref()?;
        let spaces = core::Spaces {
            spaces: Vec::new(),
            invitations: Vec::new(),
            limits: None,
        };
        let pins: Vec<core::Message> = self
            .mutations
            .pinned(&self.timeline)
            .iter()
            .map(|m| self.shown(m))
            .collect();
        let (mut c, ids) = conversation(
            &spaces,
            self.detail.as_ref(),
            self.channel.as_deref(),
            &pins,
            self.me.as_deref(),
            true,
            None,
            self.direct_head(),
            &[],
            &self.hidden_channels(self.detail.as_ref()),
        );
        let mut about = vec![(false, None); c.messages.len()];
        for m in &pins {
            let Some(&k) = ids.rows.get(&m.id) else {
                continue;
            };
            let shown = &mut c.messages[k];
            shown.grouped = false;
            shown.date = None;
            shown.edited_inline = false;
            shown.thread_replies = None;
            shown.thread_context = false;
            shown.time = pinned_time(&m.created_at, dates::current())
                .unwrap_or_else(|| m.created_at.clone());
            if m.revision > 1 && !m.is_deleted() {
                shown.time.push_str(" (edited)");
            }
            about[k] = (
                m.pin
                    .as_ref()
                    .is_some_and(|p| self.me.as_deref() == Some(p.author.id.as_str())),
                m.thread_root_id.clone(),
            );
        }
        Some((c, about))
    }

    /// The open space's members' usernames by id, for member search.
    pub fn member_usernames(&self) -> HashMap<&str, &str> {
        self.detail.as_ref().map_or_else(HashMap::new, |d| {
            d.members
                .iter()
                .chain(self.member_pages.iter().flat_map(|p| p.known()))
                .map(|m| (m.id.as_str(), m.username.as_str()))
                .collect()
        })
    }

    /// The open space's pages past its first (`member_pages`), when they
    /// belong to it: listed after the first page.
    fn extra_members(&self) -> Vec<core::Member> {
        match (&self.member_pages, &self.detail) {
            (Some(pages), Some(d)) if pages.space == d.space.id => pages.known().cloned().collect(),
            _ => Vec::new(),
        }
    }

    /// Whether your own account is currently online (gateway live or in space presence).
    pub fn own_online(&self) -> bool {
        if self.gateway_online {
            return true;
        }
        self.account_id
            .as_deref()
            .and_then(|me| self.presence_first.get(me))
            .is_some_and(|p| p.is_connected())
    }

    /// Whether thread root `id` has unread replies in the open channel.
    pub fn thread_is_unread(&self, id: &str) -> bool {
        self.thread_unread.contains_key(id)
    }

    /// Applies permission and unread-thread state from `Live` onto a built conversation.
    fn decorate_conversation(&self, c: &mut Conversation) {
        c.can_add_reactions = self.can_add_reactions();
        for m in &mut c.messages {
            m.thread_unread = self.thread_unread.contains_key(&m.id);
        }
    }

    /// Keeps the open channel's thread unread badges current: marks the open
    /// thread read through its newest reply, else asks for a fresh snapshot.
    fn sync_thread_unread(&mut self) {
        if self.thread_unread_busy || self.direct.is_some() {
            return;
        }
        let (Some(token), Some(channel)) = (self.token.clone(), self.channel.clone()) else {
            return;
        };
        let read = self
            .thread
            .as_ref()
            .filter(|thread| !thread.loading)
            .filter(|thread| {
                self.marked
                    .as_ref()
                    .is_none_or(|(_, root, _)| root.as_ref() != Some(&thread.root))
            })
            .and_then(|thread| {
                let unread = self.thread_unread.get(&thread.root)?.parse::<u64>().ok()?;
                let newest = self
                    .timeline
                    .messages()
                    .filter(|m| m.thread_root_id.as_deref() == Some(&thread.root))
                    .filter_map(|m| m.seq.parse::<u64>().ok())
                    .max()?;
                (newest >= unread).then(|| (thread.root.clone(), newest.to_string()))
            });
        if read.is_none() && !self.thread_unread_dirty {
            return;
        }
        if read.is_none() {
            self.thread_unread_dirty = false;
        }
        self.thread_unread_revision += 1;
        self.thread_unread_busy = true;
        self.worker.send(Command::ThreadUnread {
            scope: (self.account_epoch, self.navigation, channel),
            revision: self.thread_unread_revision,
            token,
            read,
        });
    }

    /// Presence for every watched member in the open space: the first page's
    /// snapshot plus members watched by id. Your own row shows the status you
    /// chose, as your account bar does, without waiting for the gateway to
    /// echo it.
    pub fn presence(&self) -> HashMap<String, model::Presence> {
        let same_space = self
            .detail
            .as_ref()
            .is_some_and(|d| self.presence_space.as_deref() == Some(d.space.id.as_str()));
        let mut map = if same_space {
            self.presence_first.clone()
        } else {
            HashMap::new()
        };
        if let (Some(pages), Some((_, watched))) = (&self.member_pages, &self.member_watch) {
            map.extend(watched.iter().filter_map(|id| {
                let status = pages.statuses.get(id)?;
                Some((id.clone(), model::Presence::from_status(status)))
            }));
        }
        let chosen = self
            .notifications
            .account_level()
            .is_some()
            .then(|| self.status());
        if let (Some(chosen), Some(shown)) = (
            chosen,
            self.account_id.as_ref().and_then(|me| map.get_mut(me)),
        ) {
            use model::Presence;
            *shown = match (chosen, *shown) {
                (Status::Invisible, _) => Presence::Offline,
                (Status::Idle, _) => Presence::Idle,
                (Status::DoNotDisturb, _) => Presence::Dnd,
                // Connected, you aren't the offline or moon you just left.
                (Status::Online, Presence::Offline | Presence::Dnd) if self.own_online() => {
                    Presence::Online
                }
                (Status::Online, shown) => shown,
            };
        }
        map
    }

    /// A large space's member list for search `query` (`None` for small
    /// spaces): keeps its pages with the open space and watches the members
    /// it shows by id.
    pub fn paging(&mut self, query: &str) -> Option<Paging> {
        use caper_client::member_pages::{self, MemberPages, search_key};
        let detail = self.detail.as_ref().filter(|_| self.token.is_some());
        MemberPages::follow(&mut self.member_pages, detail);
        self.member_query = query.to_owned();
        let paging = match (&self.member_pages, detail) {
            (Some(pages), Some(d)) => {
                let watched = pages.watched(&d.members, query);
                let first: HashSet<&str> = d.members.iter().map(|m| m.id.as_str()).collect();
                let searching = !search_key(query).is_empty();
                Some((
                    Paging {
                        found: searching.then(|| {
                            pages
                                .results(query)
                                .map(|found| found.iter().map(|m| m.id.clone()).collect())
                        }),
                        unwatched: pages
                            .known()
                            .map(|m| m.id.as_str())
                            .filter(|id| {
                                !first.contains(id) && !watched.iter().any(|w| w.as_str() == *id)
                            })
                            .map(str::to_owned)
                            .collect(),
                        more: pages
                            .next
                            .as_ref()
                            .filter(|_| !searching)
                            .map(|_| pages.loading),
                        count: member_pages::count(d),
                    },
                    (pages.space.clone(), watched),
                ))
            }
            _ => None,
        };
        let (paging, watch) = match paging {
            Some((paging, watch)) => (Some(paging), Some(watch)),
            None => (None, None),
        };
        let watch = watch.filter(|(_, ids)| !ids.is_empty());
        if watch != self.member_watch {
            let command = match (&watch, &self.member_watch) {
                (Some((space, ids)), _) => Some((space.clone(), ids.clone())),
                (None, Some((space, _))) => Some((space.clone(), Vec::new())),
                (None, None) => None,
            };
            if let Some((space, ids)) = command {
                self.worker.send(Command::WatchPresence { space, ids });
            }
            self.member_watch = watch;
        }
        paging
    }

    /// A large space's next page of members (its list reached the end, or
    /// Show more members), unless one loads, everyone loaded or a search
    /// shows instead. Whether one started.
    pub fn load_more_members(&mut self) -> bool {
        if !caper_client::member_pages::search_key(&self.member_query).is_empty() {
            return false;
        }
        let Some(pages) = self.member_pages.as_mut() else {
            return false;
        };
        let space = pages.space.clone();
        let Some(after) = pages.load_more() else {
            return false;
        };
        self.account(AccountOperation::LoadMemberPage {
            space,
            after: Some(after),
            query: None,
        });
        true
    }

    /// A large space's search, once typing paused (`SEARCH_DELAY`).
    pub fn search_members(&mut self, query: &str) {
        let Some(pages) = self.member_pages.as_mut() else {
            return;
        };
        let space = pages.space.clone();
        let before = pages.known().count();
        let key = pages.search(query);
        // The last search's results leave the list with it.
        let dropped = pages.known().count() != before;
        if let Some(key) = key {
            self.account(AccountOperation::LoadMemberPage {
                space,
                after: None,
                query: Some(key),
            });
        }
        if dropped {
            let rebuilt = self.rebuilt().map(Box::new);
            self.queued.push(Update::Members(rebuilt));
        }
    }

    /// Runs a custom emoji request for the signed-in account; its answer
    /// arrives as `Update::Emoji`.
    pub fn emoji(&self, operation: caper_client::custom_emoji::Operation) {
        let Some(token) = self.token.clone() else {
            return;
        };
        self.worker.send(Command::Emoji {
            epoch: self.account_epoch,
            token,
            operation,
        });
    }

    pub fn retry_reactors(&mut self, id: &str) {
        if let Some(cached) = self.reactors.get_mut(id) {
            cached.revision.clear();
        }
        self.load_reactors(id);
    }

    /// A pending own reaction may not have an identity in the loaded groups.
    pub fn reactor_self(&self) -> core::Reactor {
        core::Reactor {
            id: self
                .me
                .as_ref()
                .or(self.account_id.as_ref())
                .cloned()
                .unwrap_or_default(),
            username: self.username.clone(),
            display_name: Some(self.account_name.clone()),
            avatar_id: self.account_avatar.mascot.map(i32::from),
            avatar_asset: self.account_avatar.picture.as_ref().map(|p| p.0.clone()),
            avatar_url: self
                .account_avatar
                .picture
                .as_ref()
                .and_then(|p| p.1.clone()),
        }
    }

    /// Who reacted to message `id` with `emoji`, as every client words it:
    /// known names (yours as "You"), else a count until they load.
    pub fn reactor_summary(&self, id: &str, emoji: &str) -> Option<String> {
        let m = self.timeline.get(id)?;
        let shown = self.shown(m);
        let reaction = shown.reactions.iter().find(|r| r.emoji == emoji)?;
        let me = self.me.as_deref();
        let groups = self
            .reactors
            .get(id)
            .map_or(&[][..], |cached| cached.groups.as_slice());
        let name = caper_client::custom_emoji::summary_name(reaction, groups);
        let name = name.as_deref();
        Some(match core::reactor_list(groups, reaction, me) {
            Some(authors) => core::reactor_summary(&authors, me, name, emoji),
            None => core::reactor_fallback(&reaction.author_ids, me, name, emoji),
        })
    }

    /// Each loaded message's `created_at` by id, to relabel shown dates.
    pub fn created_times(&self) -> HashMap<String, String> {
        self.timeline
            .messages()
            .map(|m| (m.id.clone(), m.created_at.clone()))
            .collect()
    }

    /// A shown message as the server last sent it, by id.
    pub fn message(&self, id: &str) -> Option<core::Message> {
        self.timeline.get(id).cloned()
    }

    pub fn forward_sent(&mut self, message: core::Message) {
        if self.channel.as_deref() != Some(&message.channel_id) {
            return;
        }
        if self.timeline_mut().merge_sent(message.clone()).is_err() || self.has_newer() {
            self.reload();
        } else if self.in_channel(&message) {
            self.queued.push(Update::Message(Box::new(message)));
            self.host.wake();
        }
    }

    /// Only a server-authorized ForwardSource can enter this path. A root
    /// opens its thread too, rather than merely focusing its channel row.
    pub fn open_forward_source(&mut self, source: core::ForwardSource) {
        let root = source
            .message
            .thread_root_id
            .clone()
            .unwrap_or_else(|| source.message.id.clone());
        if self.channel.as_deref() == Some(&source.message.channel_id) {
            self.open_thread_at(&root, &source.message.id);
        } else {
            self.navigate(source.space_id, Some(source.message.channel_id));
            self.focus = Some((self.navigation, source.message.id, Some(root)));
        }
    }

    /// Mark unread is offered for a signed-in reader's channel or DM message,
    /// and in a thread only to people who started or replied in it (only
    /// they have thread unread state).
    pub fn can_mark_unread(&self, m: &core::Message, in_thread: bool) -> bool {
        if self.token.is_none()
            || m.is_deleted()
            || caper_client::joins::is_join(m)
            || self.feedback_visit.is_some()
        {
            return false;
        }
        if !in_thread {
            return (self.direct.is_some() && self.direct == self.channel) || self.space.is_some();
        }
        let (Some(me), Some(thread)) = (self.me.as_deref(), &self.thread) else {
            return false;
        };
        self.timeline.messages().any(|r| {
            (r.id == thread.root || r.thread_root_id.as_deref() == Some(thread.root.as_str()))
                && r.author.id == me
        })
    }

    /// Mark unread: moves the read position to just before `m`, synced
    /// through the server.
    pub fn mark_unread(&mut self, m: &core::Message, in_thread: bool) {
        if !self.can_mark_unread(m, in_thread) {
            return;
        }
        let (Some(token), Some(channel)) = (self.token.clone(), self.channel.clone()) else {
            return;
        };
        let seq = core::sequence(&m.seq)
            .unwrap_or(1)
            .saturating_sub(1)
            .to_string();
        let root = if in_thread {
            self.thread.as_ref().map(|t| t.root.clone())
        } else {
            None
        };
        let target = match (&root, &self.direct, &self.space) {
            (Some(root), ..) => caper_client::api::UnreadTarget::Thread {
                channel: channel.clone(),
                root: root.clone(),
            },
            (None, Some(direct), _) if *direct == channel => {
                caper_client::api::UnreadTarget::Direct {
                    conversation: channel.clone(),
                }
            }
            (None, _, Some(space)) => caper_client::api::UnreadTarget::Channel {
                space: space.clone(),
                channel: channel.clone(),
            },
            _ => return,
        };
        self.marked = Some((channel, root.clone(), m.id.clone()));
        if root.is_none() {
            self.queued.push(Update::Unread(m.id.clone()));
        }
        self.worker.send(Command::MarkUnread {
            epoch: self.account_epoch,
            token,
            target,
            seq,
        });
        self.host.wake();
    }

    /// A message link (`caper.chat/m/...`): asks the API whether this account
    /// may see it, then opens it like a notification.
    pub fn open_message_link(&mut self, channel: &str, message: &str) {
        let Some(token) = self.token.clone() else {
            return;
        };
        self.worker.send(Command::ResolveMessageLink {
            epoch: self.account_epoch,
            token,
            channel: channel.to_owned(),
            message: message.to_owned(),
            open: true,
        });
    }

    /// The open history to change: its message links are looked through
    /// again on the next drain.
    fn timeline_mut(&mut self) -> &mut core::Timeline {
        self.links_scanned = None;
        &mut self.timeline
    }

    /// Asks about the message links in loaded messages whose cards are due
    /// (never asked, or older than `link_cards::REFRESH`): at once when the
    /// timeline changed, else at most once a second, so refreshes stay on
    /// time without searching every message on every drain. Out of front
    /// (`background`) they wait, and catch up once the window is back.
    fn request_link_cards(&mut self) {
        let now = Instant::now();
        if self.background
            || self
                .links_scanned
                .is_some_and(|at| now.duration_since(at) < Duration::from_secs(1))
        {
            return;
        }
        let Some(token) = self.token.clone() else {
            return;
        };
        self.links_scanned = Some(now);
        let due: Vec<(String, String)> = LINK_CARDS.with(|cards| {
            let mut cards = cards.borrow_mut();
            self.timeline
                .messages()
                .filter(|m| !m.is_deleted() && m.content.text.contains("/m/"))
                .flat_map(|m| cards.due(&m.content.text, now))
                .collect()
        });
        for (channel, message) in due {
            self.worker.send(Command::ResolveMessageLink {
                epoch: self.account_epoch,
                token: token.clone(),
                channel,
                message,
                open: false,
            });
        }
    }

    /// Whether `m` is yours, signed in and not a guest, and not deleted.
    fn own_message(&self, m: &core::Message) -> bool {
        !m.is_deleted()
            && self.chat_token.is_some()
            && self
                .author
                .as_ref()
                .is_some_and(|a| !a.is_guest && a.id == m.author.id)
    }

    /// Its author may delete `m`, as in the egui client, and so may anyone
    /// with Manage messages in its channel.
    pub fn can_delete(&self, m: &core::Message) -> bool {
        self.own_message(m)
            || (!m.is_deleted()
                && self.chat_token.is_some()
                && self.author.as_ref().is_some_and(|a| !a.is_guest)
                && self.can_here(permissions::MANAGE_MESSAGES))
    }

    /// Only its author edits `m`, unless it is a forward or join announcement.
    pub fn can_edit(&self, m: &core::Message) -> bool {
        m.forward.is_none() && !caper_client::joins::is_join(m) && self.own_message(m)
    }

    /// Up in an empty composer: the message Edit message would open for the
    /// channel's rows, or for thread `root`'s root and replies.
    pub fn last_editable(&self, root: Option<&str>) -> Option<core::Message> {
        let me = self.author.as_ref()?.id.as_str();
        let shown = self
            .timeline
            .messages()
            .filter(|m| root.is_some() || self.in_channel(m));
        last_editable(shown, me, root)
            .filter(|m| self.can_edit(m))
            .cloned()
    }

    /// You can reply in the open channel (Send messages there).
    pub fn can_react(&self) -> bool {
        self.chat_token.is_some()
            && self.channel.is_some()
            && self.can_here(permissions::SEND_MESSAGES)
    }

    /// Why the open conversation's threads take no reply, as web says it:
    /// a previewed channel must be joined first, a DM request or block
    /// takes none, and without Send messages it says so. None while you
    /// can reply.
    pub fn reply_notice(&self) -> Option<&'static str> {
        use crate::directs::BarKind;
        match self.dm_bar().map(|bar| bar.kind) {
            Some(BarKind::Preview) => Some("Join the channel to reply."),
            Some(BarKind::Request | BarKind::Blocked) => {
                Some("You can\u{2019}t reply in this conversation.")
            }
            _ if !self.can_react() => Some(permissions::send_denied(self.review_account)),
            _ => None,
        }
    }

    /// You can add reactions in the open channel; removing your own needs
    /// no bit.
    pub fn can_add_reactions(&self) -> bool {
        self.chat_token.is_some()
            && self.channel.is_some()
            && self.can_here(permissions::ADD_REACTIONS)
    }

    pub fn can_pin(&self, m: &core::Message) -> bool {
        !m.is_deleted() && self.chat_token.is_some() && self.can_here(permissions::PIN_MESSAGES)
    }

    pub fn pin_pending(&self, id: &str) -> bool {
        self.pending_pins.contains(id)
    }

    /// Saves `text` as the new content of `original`; returns the request
    /// its reply carries. The new text shows at once.
    pub fn edit(
        &mut self,
        original: &core::Message,
        text: String,
        attachments: Option<Vec<(String, bool)>>,
        gif: Option<Option<caper_client::klipy::Gif>>,
    ) -> u64 {
        self.request += 1;
        let (Some(chat_token), Some(_)) = (&self.chat_token, &self.channel) else {
            return self.request;
        };
        self.mutations
            .edits
            .insert(original.id.clone(), (text.clone(), original.revision));
        self.worker.send(Command::EditMessage {
            generation: self.generation,
            request: self.request,
            token: self.token.clone(),
            chat_token: chat_token.clone(),
            original: Box::new(original.clone()),
            text,
            attachments,
            gif,
        });
        self.republish(&original.id);
        self.request
    }

    /// "Discard draft and load latest": reloads `original` from the server.
    pub fn reload_message(&mut self, original: &core::Message) -> u64 {
        self.request += 1;
        self.worker.send(Command::ReloadMessage {
            generation: self.generation,
            request: self.request,
            token: self.token.clone(),
            channel: original.channel_id.clone(),
            message: original.id.clone(),
        });
        self.request
    }

    /// Reads message `m`'s versions, newest first, or with `before` the
    /// page older than that revision; returns the request its reply carries.
    pub fn load_versions(&mut self, m: &core::Message, before: Option<u32>) -> u64 {
        self.request += 1;
        self.worker.send(Command::MessageVersions {
            generation: self.generation,
            request: self.request,
            token: self.token.clone(),
            channel: m.channel_id.clone(),
            message: m.id.clone(),
            before,
        });
        self.request
    }

    pub fn delete(&mut self, m: &core::Message) -> u64 {
        self.request += 1;
        if let Some(chat_token) = &self.chat_token {
            self.worker.send(Command::DeleteMessage {
                generation: self.generation,
                request: self.request,
                token: self.token.clone(),
                chat_token: chat_token.clone(),
                channel: m.channel_id.clone(),
                message: m.id.clone(),
            });
        }
        self.request
    }

    /// Pins or unpins `m`, shown at once.
    pub fn pin(&mut self, m: &core::Message, active: bool) {
        let (Some(chat_token), Some(channel), Some(author)) =
            (&self.chat_token, &self.channel, &self.author)
        else {
            return;
        };
        if self.pending_pins.contains(&m.id) || m.channel_id != *channel {
            return;
        }
        let pin = active.then(|| core::Pin {
            author: author.clone(),
            created_at: chrono::Utc::now().to_rfc3339(),
        });
        self.mutations.pins.insert(m.id.clone(), (m.clone(), pin));
        self.pending_pins.insert(m.id.clone());
        self.worker.send(Command::Pin {
            generation: self.generation,
            token: self.token.clone(),
            chat_token: chat_token.clone(),
            channel: channel.clone(),
            message: m.id.clone(),
            active,
        });
        self.republish(&m.id);
    }

    /// Retry under a failed reaction.
    pub fn retry_reaction(&mut self, id: &str) {
        if let Some((emoji, active)) = self.reactions.retry(id) {
            self.react(id, &emoji, active);
        }
    }

    /// Dismiss under a failed reaction.
    pub fn dismiss_reaction(&mut self, id: &str) {
        self.reactions.dismiss(id);
        self.republish(id);
    }

    fn send_next_reaction(&mut self, id: &str) {
        let (Some(channel), Some(chat_token)) = (&self.channel, &self.chat_token) else {
            return;
        };
        if let Some(send) = self.reactions.next(id) {
            self.worker.send(Command::React {
                generation: self.generation,
                token: self.token.clone(),
                chat_token: chat_token.clone(),
                channel: channel.clone(),
                message: send.message,
                emoji: send.emoji,
                active: send.active,
            });
        }
    }

    /// What the top of the history shows now.
    pub fn older(&self) -> Older {
        if self.loading_older {
            Older::Loading
        } else if self.older_error.is_some() {
            Older::Failed
        } else if self.has_more {
            Older::More
        } else {
            Older::Start
        }
    }

    /// Asks for the page before the oldest shown message; false when one is
    /// in flight or there is none.
    pub fn load_older(&mut self) -> bool {
        if self.loading_older || !self.has_more {
            return false;
        }
        let Some(channel) = self.channel.clone() else {
            return false;
        };
        let Some(before) = self
            .timeline
            .messages()
            .find(|m| self.in_channel(m))
            .map(|m| m.seq.clone())
        else {
            return false;
        };
        self.loading_older = true;
        self.older_error = None;
        self.worker.send(Command::LoadOlder {
            generation: self.generation,
            request: self.navigation,
            token: self.token.clone(),
            channel,
            before,
        });
        self.queued.push(Update::OlderState);
        true
    }

    /// The shown history as the viewer sees it, rebuilt from the timeline.
    fn rebuilt(&self) -> Option<(Conversation, Ids)> {
        let channel = self.channel.as_ref()?;
        let spaces = self.spaces.clone().unwrap_or(core::Spaces {
            spaces: Vec::new(),
            invitations: Vec::new(),
            limits: None,
        });
        let messages: Vec<core::Message> = self
            .timeline
            .messages()
            .filter(|m| !self.thread_only.contains(&m.id) && self.in_window(m))
            .map(|m| self.shown(m))
            .collect();
        let (mut c, ids) = conversation(
            &spaces,
            self.detail.as_ref(),
            Some(channel),
            &messages,
            self.me.as_deref(),
            false,
            self.unread_row().as_deref(),
            self.direct_head(),
            &self.extra_members(),
            &self.hidden_channels(self.detail.as_ref()),
        );
        self.decorate_conversation(&mut c);
        Some((c, ids))
    }

    /// Preloads `id`'s thread (replies and notification state) on hover so
    /// opening it renders straight into messages without a loading flash.
    pub fn prefetch_thread(&mut self, id: &str) {
        let Some(channel) = self.channel.clone() else {
            return;
        };
        let root = self
            .message(id)
            .and_then(|m| m.thread_root_id.clone())
            .unwrap_or_else(|| id.to_owned());
        if !self.thread_cache.contains_key(&root) && !self.thread_prefetch.contains_key(&root) {
            self.thread_request += 1;
            let request = self.thread_request;
            self.thread_prefetch.insert(root.clone(), request);
            self.worker.send(Command::LoadThread {
                generation: self.generation,
                request,
                token: self.token.clone(),
                channel: channel.clone(),
                root: root.clone(),
                before: None,
            });
        }
        if let Some(token) = self.token.clone()
            && !self.thread_subscriptions.contains_key(&root)
            && self.thread_subscription_prefetch.insert(root.clone())
        {
            self.worker.send(Command::LoadThreadSubscription {
                generation: self.generation,
                token,
                channel,
                root,
            });
        }
    }

    /// Opens message `root`'s thread beside the channel.
    pub fn open_thread(&mut self, root: &str) {
        if self.thread.as_ref().is_some_and(|t| t.root == root) {
            return;
        }
        let cached = self.thread_cache.get(root).cloned();
        let subscription = self.thread_subscriptions.get(root).cloned();
        if let Some((has_more, before)) = cached {
            self.thread = Some(Thread {
                root: root.to_owned(),
                request: 0,
                loading: false,
                has_more,
                before,
                error: None,
                retry_older: false,
                focus: None,
                subscription: subscription.clone(),
                subscription_saving: false,
            });
            self.queued.push(Update::Thread);
        } else if let Some(&pending_request) = self.thread_prefetch.get(root) {
            self.thread = Some(Thread {
                root: root.to_owned(),
                request: pending_request,
                loading: true,
                has_more: false,
                before: None,
                error: None,
                retry_older: false,
                focus: None,
                subscription: subscription.clone(),
                subscription_saving: false,
            });
            self.queued.push(Update::Thread);
        } else {
            self.thread = Some(Thread {
                root: root.to_owned(),
                request: 0,
                loading: true,
                has_more: false,
                before: None,
                error: None,
                retry_older: false,
                focus: None,
                subscription: subscription.clone(),
                subscription_saving: false,
            });
            self.load_thread(false);
        }
        if subscription.is_none()
            && let (Some(token), Some(channel)) = (self.token.clone(), self.channel.clone())
            && self.thread_subscription_prefetch.insert(root.to_owned())
        {
            self.worker.send(Command::LoadThreadSubscription {
                generation: self.generation,
                token,
                channel,
                root: root.to_owned(),
            });
        }
    }

    pub fn thread_following(&self) -> Option<bool> {
        self.token
            .as_ref()
            .and(self.thread.as_ref())
            .and_then(Thread::is_following)
    }

    pub fn toggle_thread_subscription(&mut self) {
        let (Some(token), Some(channel)) = (self.token.clone(), self.channel.clone()) else {
            return;
        };
        let generation = self.generation;
        let Some(t) = self.thread.as_mut() else {
            return;
        };
        if t.subscription_saving {
            return;
        }
        let Some(following) = t.is_following() else {
            return;
        };
        let next = if following { "muted" } else { "following" };
        t.subscription_saving = true;
        self.worker.send(Command::SetThreadSubscription {
            generation,
            token,
            channel,
            root: t.root.clone(),
            state: next.to_owned(),
        });
    }

    /// Opens an exact root/reply, including one older than the latest page.
    /// Pins, inbox navigation and forwarded sources share this path.
    pub fn open_thread_at(&mut self, root: &str, id: &str) {
        self.open_thread(root);
        if let Some(t) = &mut self.thread {
            t.focus = Some(id.to_owned());
        }
        self.advance_thread_focus();
        self.queued.push(Update::Thread);
    }

    fn advance_thread_focus(&mut self) {
        let Some(t) = &self.thread else { return };
        let Some(id) = &t.focus else { return };
        if t.loading || t.error.is_some() {
            return;
        }
        match self.message(id) {
            Some(m)
                if !m.is_deleted()
                    && (m.id == t.root || m.thread_root_id.as_deref() == Some(&t.root)) => {}
            None if t.has_more => self.load_thread(true),
            _ => {
                self.thread.as_mut().unwrap().focus = None;
                self.queued
                    .push(Update::Warning("This reply is no longer available.".into()));
            }
        }
    }

    pub fn take_thread_focus(&mut self) -> Option<String> {
        let t = self.thread.as_mut()?;
        if t.loading || t.error.is_some() {
            return None;
        }
        t.focus.take()
    }

    pub fn close_thread(&mut self) {
        self.thread_request += 1;
        if self.thread.take().is_some() {
            self.queued.push(Update::Thread);
        }
    }

    /// Loads the open thread's latest replies, or (with `older`) the page
    /// before the oldest shown one.
    pub fn load_thread(&mut self, older: bool) {
        let (Some(channel), Some(t)) = (self.channel.clone(), self.thread.as_mut()) else {
            return;
        };
        self.thread_request += 1;
        t.request = self.thread_request;
        t.loading = true;
        t.error = None;
        t.retry_older = older;
        let root = t.root.clone();
        let request = t.request;
        let before = if older { t.before.clone() } else { None };
        if !older {
            self.thread_prefetch.insert(root.clone(), request);
        }
        self.worker.send(Command::LoadThread {
            generation: self.generation,
            request,
            token: self.token.clone(),
            channel,
            root,
            before,
        });
        self.queued.push(Update::Thread);
    }

    /// Retry after a failed thread load repeats the page that failed.
    pub fn retry_thread(&mut self) {
        let older = self.thread.as_ref().is_some_and(|t| t.retry_older);
        self.load_thread(older);
    }

    /// The open thread's root and replies as rows (deleted replies left
    /// out, as in the egui client), with the root's reply count.
    pub fn thread_view(&self) -> Option<(Conversation, Ids, Option<u64>)> {
        let t = self.thread.as_ref()?;
        let channel = self.channel.as_ref()?;
        let spaces = core::Spaces {
            spaces: Vec::new(),
            invitations: Vec::new(),
            limits: None,
        };
        let root = self.timeline.get(&t.root);
        let count = root
            .and_then(|m| m.thread.as_ref())
            .map(|s| s.reply_count)
            .filter(|n| *n > 0);
        let messages: Vec<core::Message> = self
            .timeline
            .messages()
            .filter(|m| {
                !m.is_deleted() && (m.id == t.root || m.thread_root_id.as_deref() == Some(&t.root))
            })
            .map(|m| self.shown(m))
            .collect();
        let (mut c, ids) = conversation(
            &spaces,
            self.detail.as_ref(),
            Some(channel),
            &messages,
            self.me.as_deref(),
            true,
            None,
            self.direct_head(),
            &[],
            &self.hidden_channels(self.detail.as_ref()),
        );
        self.decorate_conversation(&mut c);
        Some((c, ids, count))
    }

    /// Reloads the open channel from history.
    fn reload(&mut self) {
        if let Some(visit) = &self.feedback_visit {
            self.open_feedback_report(caper_client::feedback::VisitTarget {
                channel: visit.channel.clone(),
                message: String::new(),
                thread: None,
                reporter: visit.reporter.clone(),
            });
            return;
        }
        if let Some(channel) = self.channel.clone() {
            let space = if self.direct.is_some() {
                None
            } else {
                self.space.clone()
            };
            self.navigate(space, Some(channel));
        }
    }

    /// Whether the window isn't in front (`background`). Back in front, an
    /// unread read skipped meanwhile is made now; the spaces and voice
    /// activity polls are overdue and run in this drain.
    pub fn set_background(&mut self, background: bool) {
        let was_background = self.background;
        self.background = background;
        if background {
            if !was_background {
                self.background_since = Some(Instant::now());
            }
        } else {
            let overdue = self
                .background_since
                .take()
                .is_some_and(|at| at.elapsed() >= Duration::from_secs(15));
            if self.unread_skipped || overdue {
                self.refresh_unread();
            }
        }
    }

    /// The 15 s unread read (`TIMER_UNREAD`), skipped while the window
    /// isn't in front.
    pub fn unread_tick(&mut self, background: bool) {
        if background {
            self.unread_skipped = true;
        } else {
            self.refresh_unread();
        }
    }

    /// The visible conversation, so the worker suppresses its notifications.
    pub fn showing(&mut self, visible: bool) {
        self.worker
            .showing(self.channel.as_deref().filter(|_| visible));
        // Coming back to the window reads what arrived meanwhile.
        let gained = visible && !self.foreground;
        self.foreground = visible;
        if gained {
            self.mark_read();
            self.refresh_membership();
        }
    }

    /// A new visit to the open channel: its unread range loads before
    /// anything is marked read, as in the egui client.
    /// Takes this navigation's prefetched snapshot when there is one.
    fn begin_visit(&mut self) {
        self.visit_channel = self.channel.clone();
        self.unread = None;
        self.unread_pending = false;
        let prefetch = self
            .prefetch
            .take()
            .filter(|(navigation, ..)| *navigation == self.navigation);
        if let Some((_, visit, ranges)) = prefetch {
            self.visit = visit;
            self.unread_pending = true;
            if let Some(ranges) = ranges {
                self.apply_visit(&ranges);
            }
        } else if self.token.is_some() {
            self.next_visit += 1;
            self.visit = self.next_visit;
            self.unread_pending = true;
            self.load_unread(Some(self.visit));
        }
    }

    /// The visit's snapshot arrived: its "New messages" range; the
    /// channel may be marked read from now on.
    fn apply_visit(&mut self, ranges: &HashMap<String, (u64, u64, u64)>) {
        self.unread_pending = false;
        self.unread = self
            .visit_channel
            .as_ref()
            .and_then(|c| ranges.get(c).copied());
    }

    /// Reads the account's unread state again (the badges); while a visit
    /// waits for its snapshot, this is that snapshot too.
    pub fn refresh_unread(&mut self) {
        self.load_unread(self.unread_pending.then_some(self.visit));
    }

    /// The inbox opened (egui's Notifications button): its first page
    /// loads.
    pub fn open_activity(&mut self) {
        self.activity.shown = true;
        // Rows loaded ahead show at once and refresh in place.
        let ready = self.activity.ready();
        self.load_activity(false, ready);
    }

    pub fn close_activity(&mut self) {
        // A row's reply dialog keeps the rows for the way back.
        if self.activity_reply.is_some() {
            self.activity.shown = false;
            return;
        }
        // Filters' loaded windows are forgotten, as on Linux and web.
        self.activity.close();
    }

    /// Sends `drafts`' saves that are due (`SavedDrafts::due`); signed out,
    /// they wait.
    pub fn save_drafts(&self, drafts: &mut caper_client::saved_drafts::SavedDrafts) {
        let Some(token) = &self.token else {
            return;
        };
        // Files that finished, were removed or re-marked are edits too.
        drafts.note_files(&self.drafts);
        for save in drafts.due(Instant::now()) {
            self.worker.send(Command::SaveDraft {
                epoch: self.account_epoch,
                token: token.clone(),
                save,
            });
        }
    }

    /// A synced draft's files (rule 4): its composer shows them as ready
    /// tiles, keeps this device's files still uploading, and releases the
    /// ones the draft no longer lists without cancelling them: the device
    /// that sent or removed a file may still be sending it, and unsent
    /// files expire anyway.
    pub fn adopt_draft_files(
        &mut self,
        applied: &caper_client::saved_drafts::Applied,
        files: &[core::Attachment],
    ) {
        let mut added = Vec::new();
        let keys = &mut self.draft_keys;
        let dropped = caper_client::drafts::adopt(
            &mut self.drafts,
            &applied.channel_id,
            applied.thread_root_id.as_deref(),
            files,
            |attachment| {
                *keys += 1;
                added.push(*keys);
                crate::uploads::Draft::new(caper_client::drafts::Upload::synced(
                    *keys,
                    applied.channel_id.clone(),
                    applied.thread_root_id.clone(),
                    attachment.clone(),
                ))
            },
        );
        for draft in dropped {
            self.cancel_draft_edit(draft.upload.key);
            draft.upload.abandon();
        }
        let Some(token) = &self.token else {
            return;
        };
        for d in self.drafts.iter().filter(|d| added.contains(&d.upload.key)) {
            if let Some(url) = d.upload.thumbnail_url() {
                self.worker.send(Command::DraftThumbnail {
                    key: d.upload.key,
                    token: token.clone(),
                    url: url.to_owned(),
                });
            }
        }
    }

    /// Edit on a synced draft file: downloads it (`Update::SyncedFileReady`).
    pub fn download_draft(&self, key: u64) {
        let Some(d) = self.drafts.iter().find(|d| d.upload.key == key) else {
            return;
        };
        if let Some(url) = d.upload.attachment.as_ref().and_then(|a| a.url.clone()) {
            self.worker.send(Command::DownloadDraftFile {
                epoch: self.account_epoch,
                key,
                url,
                name: d.upload.name.clone(),
            });
        }
    }

    /// The profiles subscription is ready (startup and every reconnect):
    /// the scheduled list reloads and the device's zone is reported.
    fn scheduled_ready(&mut self) {
        if let Some(token) = self.token.clone() {
            self.worker.send(Command::LoadScheduled {
                epoch: self.account_epoch,
                token,
            });
        }
        self.report_zone();
    }

    /// `PUT /api/account/time-zone` when the device's zone was never
    /// reported or changed since.
    pub fn report_zone(&mut self) {
        let Some(token) = self.token.clone() else {
            return;
        };
        if let Some(zone) = self
            .scheduled
            .zone_to_report(caper_client::scheduled::device_zone())
        {
            self.worker.send(Command::ReportTimeZone {
                epoch: self.account_epoch,
                token,
                zone,
            });
        }
    }

    /// The open conversation, when messages can be scheduled there.
    pub fn schedule_channel(&self) -> Option<&str> {
        self.token.as_ref()?;
        self.chat_token.as_ref()?;
        self.channel.as_deref()
    }

    /// Who a message in `channel` reaches, by time zone, for the schedule
    /// menu (`Update::Scheduled` when it answers).
    pub fn load_time_zones(&self, channel: &str) {
        if let Some(token) = self.token.clone() {
            self.worker.send(Command::LoadTimeZones {
                epoch: self.account_epoch,
                token,
                channel: channel.to_owned(),
            });
        }
    }

    /// The schedule menu's picker for `channel` (none: only your zone, as
    /// for a forward to several destinations).
    pub fn schedule_picker(&self, channel: Option<&str>) -> caper_client::scheduled::Picker {
        caper_client::scheduled::Picker::new(
            caper_client::scheduled::device_zone(),
            channel.and_then(|channel| self.scheduled.zones(channel)),
            caper_client::scheduled::Timestamp::now(),
        )
    }

    /// Schedules the composer's `text` and staged files for `at`, picked
    /// in `zone`, with the conversation's chat token, as a reply to
    /// `reply_to` when one is set. Files must have finished uploading
    /// first; the error says what to do otherwise.
    pub fn schedule(
        &mut self,
        text: String,
        reply_to: Option<String>,
        at: caper_client::scheduled::Timestamp,
        zone: String,
    ) -> Result<(), &'static str> {
        if self.schedule_pending.is_some() {
            return Err("Wait for your last message to be scheduled first.");
        }
        let drafts = self.composer_drafts(None);
        if drafts
            .iter()
            .any(|d| d.upload.uploading || d.upload.needs_upload())
        {
            return Err("Wait for your files to finish uploading.");
        }
        if drafts.iter().any(|d| d.upload.error.is_some()) {
            return Err("Retry or remove the files that failed to upload.");
        }
        let files: Vec<_> = drafts
            .iter()
            .filter_map(|d| d.upload.send_attachment())
            .collect();
        if text.is_empty() && files.is_empty() {
            return Ok(());
        }
        let (Some(channel), Some(chat_token)) = (self.channel.clone(), self.chat_token.clone())
        else {
            return Err("Messages can\u{2019}t be scheduled here.");
        };
        let request = caper_client::scheduled::ScheduleRequest {
            client_id: uuid::Uuid::new_v4().to_string(),
            spoiler_attachment_ids: files
                .iter()
                .filter(|f| f.spoiler)
                .map(|f| f.id.clone())
                .collect(),
            attachment_ids: files.into_iter().map(|f| f.id).collect(),
            suppress_embeds: self.preview.removed(&text),
            reply_to,
            forward: None,
            text,
            send_at: at,
            time_zone: zone,
        };
        self.schedule_pending = Some(request.client_id.clone());
        self.worker.send(Command::Schedule {
            epoch: self.account_epoch,
            token: self.token.clone(),
            chat_token,
            channel,
            request,
        });
        Ok(())
    }

    /// Send now, Reschedule, Delete or Edit's Save on one scheduled message.
    pub fn change_scheduled(&self, id: String, change: caper_client::scheduled::Change) {
        if let Some(token) = self.token.clone() {
            self.worker.send(Command::ChangeScheduled {
                epoch: self.account_epoch,
                token,
                id,
                change,
            });
        }
    }

    /// The account's synced drafts (`Update::ServerDrafts`).
    pub fn load_drafts(&self) {
        if let Some(token) = self.token.clone() {
            self.worker.send(Command::LoadDrafts {
                epoch: self.account_epoch,
                token,
            });
        }
    }

    pub fn load_feedback(&mut self, more: bool) {
        let Some(token) = self.token.clone().filter(|_| self.feedback_team) else {
            return;
        };
        if let Some((request, before)) = self.feedback.start(more) {
            self.worker.send(Command::LoadFeedback {
                epoch: self.account_epoch,
                request,
                token,
                before,
                archived: self.feedback.wanted(),
            });
        }
    }

    pub fn archive_feedback(&mut self, report: &caper_client::feedback::Report) {
        let Some(token) = self.token.clone().filter(|_| self.feedback_team) else {
            return;
        };
        let archived = !self.feedback.archived;
        self.feedback
            .remove_thread(&report.channel.id, &report.thread_root_id);
        self.worker.send(Command::ArchiveFeedback {
            epoch: self.account_epoch,
            token,
            channel: report.channel.id.clone(),
            thread_root: report.thread_root_id.clone(),
            archived,
        });
    }

    pub fn open_feedback_report(&mut self, target: caper_client::feedback::VisitTarget) {
        if !self.feedback_team || self.token.is_none() {
            return;
        }
        self.report_target = Some((self.navigation + 1, target.clone()));
        self.navigate(None, Some(target.channel.clone()));
        self.focus = (!target.message.is_empty()).then(|| {
            (
                self.navigation,
                target.message.clone(),
                target.thread.filter(|root| root != &target.message),
            )
        });
    }

    /// egui's `load_activity_page`: the first page (`more`: the next older
    /// one); as a poll, the loaded rows again. A filter change keeps the
    /// shown rows, dimmed, until its page answers.
    pub fn load_activity(&mut self, more: bool, poll: bool) {
        let Some(token) = self.token.clone() else {
            return;
        };
        let a = &mut self.activity;
        if !a.begin(more, poll) {
            return;
        }
        self.worker.send(Command::LoadActivity {
            epoch: self.account_epoch,
            request: a.request,
            token,
            filter: a.filter,
            unread: a.unread_only,
            cursor: if more { a.cursor.clone() } else { None },
            through: if poll { a.items.last().cloned() } else { None },
            more,
        });
    }

    /// The open inbox's 15 s refresh, or sooner after a notification.
    pub fn poll_activity(&mut self) {
        if self.activity.due() {
            self.load_activity(false, true);
        }
    }

    pub fn set_activity_filter(&mut self, filter: caper_client::activity::Filter) {
        if self.activity.filter != filter {
            self.activity.filter = filter;
            // A window loaded while the inbox is open shows at once (and
            // refreshes when due); otherwise it loads, saying so.
            if self.activity.switched() {
                self.load_activity(false, false);
            }
        }
    }

    pub fn toggle_unread_only(&mut self) {
        self.activity.unread_only = !self.activity.unread_only;
        if self.activity.switched() {
            self.load_activity(false, false);
        }
    }

    /// Opens (`open`) or marks read the inbox's shown row `k`, as egui:
    /// the row's whole group reads at once in one request, and opening
    /// closes the inbox over its oldest item right away rather than after
    /// the read. Reading never accepts an invitation.
    pub fn activity_action(&mut self, k: usize, open: bool) {
        let Some(token) = self.token.clone() else {
            return;
        };
        let Some(group) = self.activity.visible_groups().into_iter().nth(k) else {
            return;
        };
        self.unread_revision += 1;
        // A refresh in flight could bring the row back unread; a filter's
        // page replacing dimmed rows keeps going.
        if !self.activity.stale {
            self.activity.request += 1;
            self.activity.loading = false;
        }
        self.activity.error = None;
        self.activity.mark_read(&group.items);
        if open && let Some(oldest) = group.items.last().cloned() {
            let mut out = vec![Update::Inbox];
            self.open_activity_item(oldest, &mut out);
            self.queued.append(&mut out);
            self.host.wake();
        }
        if group.items.iter().any(|item| item.unread) {
            self.worker.send(Command::ReadActivity {
                epoch: self.account_epoch,
                token,
                items: group.items,
            });
        }
    }

    /// Whether you can write to `item`'s conversation: it takes replies and
    /// is not a blocked DM or an unanswered request.
    pub fn activity_writable(&self, item: &caper_client::activity::Item) -> bool {
        item.can_reply()
            && !self.directs.iter().any(|d| {
                Some(&d.id) == item.conversation_id.as_ref()
                    && (d.blocked || d.status == core::DirectStatus::Incoming)
            })
    }

    /// The newest item of the inbox's shown row `k`, when it can be answered.
    pub fn activity_row_item(&self, k: usize) -> Option<caper_client::activity::Item> {
        let group = self.activity.visible_groups().into_iter().nth(k)?;
        let item = group.newest().clone();
        self.activity_writable(&item).then_some(item)
    }

    /// Stages `files` on the reply dialog's row, up to the attachment limit,
    /// each starting its upload at once, as Linux's inline reply does.
    pub fn add_activity_files(&mut self, files: Vec<caper_client::profile_dm::File>) {
        let Some((_, api, token)) = self.profile_session() else {
            return;
        };
        let Some(settings) = self.uploads.clone() else {
            return;
        };
        let Some(r) = self.activity_reply.as_mut().filter(|r| r.editable()) else {
            return;
        };
        let room = caper_client::uploads::MAX_ATTACHMENTS.saturating_sub(r.files.len());
        r.error = (files.len() > room).then(|| {
            format!(
                "You can attach up to {} files.",
                caper_client::uploads::MAX_ATTACHMENTS
            )
        });
        let key = r.item.draft_key();
        for mut file in files.into_iter().take(room) {
            file.upload_eagerly(
                &api,
                &token,
                (&key, &r.item.actor_name, Some(r.item.clone())),
                &settings,
                &self.host,
            );
            r.files.push(file);
        }
    }

    /// Removes the reply dialog's staged file `k`, cancelling its upload.
    pub fn drop_activity_reply(&mut self) -> bool {
        let Some(r) = self.activity_reply.take() else {
            return false;
        };
        if r.editable() {
            let ids = r
                .files
                .iter()
                .filter_map(|file| file.uploaded_id())
                .collect();
            self.cancel_assets(ids);
        }
        true
    }

    pub fn remove_activity_file(&mut self, k: usize) {
        let Some(r) = self.activity_reply.as_mut().filter(|r| r.editable()) else {
            return;
        };
        if k < r.files.len() {
            let file = r.files.remove(k);
            self.cancel_assets(file.uploaded_id().into_iter().collect());
        }
    }

    /// Sends the reply dialog's `text` and files (or `gif` alone) to its
    /// row's conversation, as Linux's inline reply: a thread reply stays in
    /// the thread, others quote the original. An uncertain failure retries
    /// with the same message id.
    pub fn send_activity_reply(
        &mut self,
        text: String,
        gif: Option<(caper_client::klipy::Gif, caper_client::klipy::Share)>,
    ) {
        let Some(token) = self.token.clone() else {
            return;
        };
        let writable = self
            .activity_reply
            .as_ref()
            .is_some_and(|r| self.activity_writable(&r.item));
        let Some(r) = self.activity_reply.as_mut() else {
            return;
        };
        let uncertain = r.retry_id.is_some();
        if r.sending
            || !writable
            || gif.is_none() && text.trim().is_empty() && r.files.is_empty() && !uncertain
            || gif.is_some() && uncertain
        {
            return;
        }
        if gif.is_none() && text.chars().count() > 4_000 {
            r.error = Some("Messages can be at most 4,000 characters.".into());
            return;
        }
        r.sending = true;
        r.error = None;
        r.status = Some("Sending\u{2026}".into());
        let retrying = uncertain;
        let (gif, share) = gif.unzip();
        r.share = share;
        let files = if gif.is_some() {
            Vec::new()
        } else {
            r.files.clone()
        };
        let client_id = r
            .retry_id
            .clone()
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        r.active_client_id = Some(client_id.clone());
        self.worker.send(Command::SendActivity {
            epoch: self.account_epoch,
            item: r.item.clone(),
            token,
            send: Box::new(caper_client::profile_dm::Send {
                person: r.item.draft_key(),
                username: r.item.actor_name.clone(),
                name: self.account_name.clone(),
                client_id,
                text: if gif.is_some() { String::new() } else { text },
                files,
                settings: self.uploads.clone(),
                cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                retrying,
                open_only: false,
                voice_only: false,
                gif: None,
                direct: None,
            }),
            gif,
        });
    }

    /// Reacts to the reply dialog's row with `emoji`.
    pub fn react_activity_reply(&mut self, emoji: String) {
        let Some(token) = self.token.clone() else {
            return;
        };
        let Some(r) = self.activity_reply.as_mut() else {
            return;
        };
        if r.reacting {
            return;
        }
        r.reacting = true;
        r.error = None;
        r.status = None;
        self.activity.reaction_request += 1;
        self.worker.send(Command::ReactActivity {
            epoch: self.account_epoch,
            request: self.activity.reaction_request,
            item: r.item.clone(),
            token,
            name: self.account_name.clone(),
            emoji,
        });
    }

    /// Manage space's icon: uploads `picture` (its file, the editor's crop
    /// and markup, and the scratch copy it lives in), or removes the icon
    /// (`None`).
    pub fn change_space_icon(
        &self,
        space: String,
        picture: Option<crate::space_icon::Picked>,
    ) -> bool {
        let Some(token) = self.token.clone() else {
            return false;
        };
        let (path, edit, scratch) = match picture {
            Some(p) => (Some(p.path), p.edit, p.scratch),
            None => (None, None, None),
        };
        self.worker.send(Command::Picture {
            epoch: self.account_epoch,
            token,
            target: caper_client::pictures::Target::SpaceIcon(space),
            path,
            // An animated icon's frames show at once, as avatars play.
            animate: crate::files::motion(),
            edit,
            scratch,
        });
        true
    }

    /// A space's icon changed: the open space and the rail show it.
    fn space_icon_applied(&mut self, space: &core::Space, out: &mut Vec<Update>) {
        if let Some(d) = self.detail.as_mut().filter(|d| d.space.id == space.id) {
            d.space.icon_asset.clone_from(&space.icon_asset);
            d.space.icon_url.clone_from(&space.icon_url);
        }
        let Some(spaces) = self.spaces.as_mut() else {
            return;
        };
        let Some(s) = spaces.spaces.iter_mut().find(|s| s.id == space.id) else {
            return;
        };
        s.icon_asset.clone_from(&space.icon_asset);
        s.icon_url.clone_from(&space.icon_url);
        let ui_spaces = spaces
            .spaces
            .iter()
            .map(|s| model::Space {
                name: s.name.clone(),
                icon: crate::avatars::Avatar::icon(s),
                official: s.official,
            })
            .collect();
        let ids = spaces.spaces.iter().map(|s| s.id.clone()).collect();
        out.push(Update::Spaces(Box::new((ui_spaces, ids))));
    }

    /// egui's `open_activity_item`: the inbox closes over the notification's
    /// conversation, at its message; an invitation's dialog opens.
    fn open_activity_item(&mut self, item: caper_client::activity::Item, out: &mut Vec<Update>) {
        self.activity.shown = false;
        if item.kind == "space.invitation" || item.kind == "channel.invitation" {
            match item.space_id {
                Some(space) => self.open_invitation(space, item.channel_id),
                None => out.push(Update::Warning(
                    "This invitation is no longer available.".into(),
                )),
            }
            return;
        }
        let Some(channel) = item.channel().map(str::to_owned) else {
            out.push(Update::Warning(
                "This notification is no longer available.".into(),
            ));
            return;
        };
        let target = item.message_id.map(|m| (m, item.thread_root_id));
        if self.channel.as_ref() == Some(&channel) {
            if let Some((message, thread)) = target {
                self.focus_target(&message, thread.as_deref(), out);
            }
            return;
        }
        self.navigate(item.space_id, Some(channel));
        self.focus = target.map(|(message, thread)| (self.navigation, message, thread));
    }

    /// Shows message `id` of the open channel: its thread for a reply in
    /// one, else the row (or the history around it).
    fn focus_target(&mut self, id: &str, thread: Option<&str>, out: &mut Vec<Update>) {
        self.view_original(id, thread);
        out.append(&mut self.queued);
    }

    /// Who is in voice in channel `id` (egui's `voice_people`): your call's
    /// own roster there, else the gateway's.
    pub fn voice_names(&self, id: &str) -> Vec<&str> {
        if self.own_call(id) {
            return self
                .voice
                .participants
                .iter()
                .map(|p| p.name.as_str())
                .collect();
        }
        self.rosters.get(id).map_or_else(Vec::new, |(people, _)| {
            people.iter().map(|p| p.name.as_str()).collect()
        })
    }

    /// Whether anyone is in voice in channel `id`, as `voice_people` would
    /// list them, without copying the roster.
    pub fn has_voice_people(&self, id: &str) -> bool {
        if self.own_call(id) {
            return !self.voice.participants.is_empty();
        }
        self.rosters
            .get(id)
            .is_some_and(|(people, _)| !people.is_empty())
    }

    /// Faces in a channel: your media roster when in it, otherwise the
    /// gateway's spectator-safe identities. Only your call has levels.
    pub fn voice_people(&self, id: &str) -> Vec<core::VoiceOccupant> {
        if !self.own_call(id) {
            return self
                .rosters
                .get(id)
                .map_or_else(Vec::new, |(p, _)| p.clone());
        }
        self.voice
            .participants
            .iter()
            .map(|p| {
                let own = p.id == self.voice.self_id;
                core::VoiceOccupant {
                    id: p.id.clone(),
                    avatar_id: p.avatar_id,
                    avatar_asset: p.avatar_asset.clone(),
                    avatar_url: p.avatar_url.clone(),
                    name: if own {
                        self.account_name.clone()
                    } else {
                        p.name.clone()
                    },
                    muted: if own {
                        self.voice.state.audio.muted
                    } else {
                        p.muted
                    },
                    deafened: if own {
                        self.voice.state.audio.deafened
                    } else {
                        p.deafened
                    },
                    sharing: if own {
                        self.voice
                            .share
                            .as_ref()
                            .is_some_and(|share| share.published.is_some())
                    } else {
                        p.sharing()
                    },
                    own: false,
                }
            })
            .collect()
    }

    /// When channel `id`'s voice session started (ms since the epoch), for
    /// its card's shared timer: your call's clock once it is connected, else
    /// the gateway's for anyone else's room. None while you are joining.
    pub fn voice_started(&self, id: &str) -> Option<u64> {
        if self.own_call(id) {
            return self
                .voice
                .session_started_at
                .filter(|_| matches!(self.voice.state.phase, Phase::Connected(_)));
        }
        self.rosters
            .get(id)
            .and_then(|(people, started)| started.filter(|_| !people.is_empty()))
    }

    pub fn voice_speaking(&self, channel: &str, p: &core::VoiceOccupant) -> bool {
        self.own_call(channel) && self.voice.speaking(&p.id, p.muted, Instant::now())
    }

    /// None: quiet, false: active elsewhere, true: connected here. Joining
    /// or reconnecting alone must not claim a working connection.
    pub fn voice_badge(&self, space: &str) -> Option<bool> {
        let connected = self.voice.active_space.as_deref() == Some(space)
            && matches!(self.voice.state.phase, Phase::Connected(_));
        (connected || self.voice_spaces.contains(space)).then_some(connected)
    }

    /// A local listening preference, never a remote microphone command.
    pub fn participant_playback(&mut self, id: &str, gain: u16, muted: bool) {
        self.voice.set_participant_playback(
            id,
            caper_client::voice_media::TrackPlayback {
                gain_percent: gain,
                muted,
            },
        );
        self.queued.push(Update::Voice);
    }

    fn poll_voice_activity(&mut self, out: &mut Vec<Update>) {
        // The rail stops showing voice in a space you just left at once, not at
        // the next poll; a read once your leave has landed restores it if others
        // remain.
        let in_voice = self.voice.active_space.clone().filter(|_| {
            !self.voice.direct && !matches!(self.voice.state.phase, Phase::Idle | Phase::Failed(_))
        });
        if let Some(left) = std::mem::replace(&mut self.voice_space_was, in_voice.clone())
            .filter(|left| in_voice.as_ref() != Some(left))
        {
            if self.voice_spaces.remove(&left) {
                out.push(Update::Voice);
            }
            self.voice_activity_at =
                Instant::now().checked_sub(MEMBERSHIP_EVERY - Duration::from_secs(2));
        }
        if self.background {
            // Undrawn GIF frames still go on time, without the 15 s polls
            // that used to wake for it.
            if let Some(release) = self.media.next_release() {
                self.host.wake_after(release + Duration::from_millis(50));
            }
            return;
        }
        let Some(token) = self.token.clone() else {
            return;
        };
        let elapsed = self.voice_activity_at.map(|at| at.elapsed());
        if !self.voice_activity_pending && elapsed.is_none_or(|e| e >= MEMBERSHIP_EVERY) {
            self.voice_activity_at = Some(Instant::now());
            self.voice_activity_pending = true;
            self.worker.send(Command::LoadVoiceActivity {
                epoch: self.account_epoch,
                token,
            });
        }
        let delay = MEMBERSHIP_EVERY
            .saturating_sub(
                self.voice_activity_at
                    .map_or(Duration::ZERO, |at| at.elapsed()),
            )
            .max(Duration::from_secs(1));
        self.host.wake_after(delay);
    }

    /// Whether your call (not a failed one) is in channel `id`.
    fn own_call(&self, id: &str) -> bool {
        self.voice.state.active_channel() == Some(id)
            && !matches!(self.voice.state.phase, Phase::Failed(_))
    }

    /// The open channel when you haven't joined it (a preview from Browse).
    fn open_preview(&self) -> Option<&core::Channel> {
        if self.direct.is_some() {
            return None;
        }
        let channel = self.channel.as_ref()?;
        self.detail
            .as_ref()?
            .channels
            .iter()
            .find(|c| c.id == *channel && !c.joined)
    }

    /// Browse channels for the open space: every channel, joined or
    /// not, with the unread dot of one with something new.
    pub fn browse(&self) -> Option<crate::browse::Browse> {
        let detail = self.detail.as_ref()?;
        let unread = |id: &str| {
            self.unread_spaces
                .iter()
                .any(|s| s.channels.iter().any(|c| c.id == id))
        };
        Some(crate::browse::Browse {
            owner: self.can(permissions::CHANNEL_SETTINGS),
            space: detail.space.id.clone(),
            space_name: detail.space.name.clone(),
            rows: detail
                .channels
                .iter()
                .map(|c| crate::browse::Row {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    private: c.private,
                    joined: c.joined,
                    unread: unread(&c.id),
                    detail: String::new(),
                    alternates: Vec::new(),
                    target: crate::browse::Target::Channel(detail.space.id.clone()),
                    search: None,
                })
                .collect(),
            switcher: false,
            help: false,
            search_state: None,
        })
    }

    fn channel_unread(&self, space: &str, channel: &str) -> bool {
        self.unread_spaces
            .iter()
            .any(|s| s.id == space && s.channels.iter().any(|c| c.id == channel))
    }

    fn direct_unread(&self, d: &core::DirectConversation) -> bool {
        d.status != core::DirectStatus::Incoming
            && !d.blocked
            && !d.peer_id().is_some_and(|id| self.is_blocked(id))
            && d.has_unread()
    }

    /// The quick switcher (Ctrl+K): every channel of the open space, DMs,
    /// spaces and people you have no DM with, ranked as web's.
    pub fn switcher(&self) -> crate::browse::Browse {
        use crate::browse::{Row, Target};
        let me = self.account_id.as_deref();
        let mut rows = Vec::new();
        let open = self.detail.as_ref().filter(|d| !d.space.id.is_empty());
        let mut seen = std::collections::HashSet::new();
        // The open space's channels, then other spaces' (as on web).
        for detail in open.into_iter().chain(
            self.switcher_spaces
                .iter()
                .filter(|other| open.is_none_or(|open| open.space.id != other.space.id)),
        ) {
            for c in detail
                .channels
                .iter()
                .filter(|c| c.joined && seen.insert(c.id.clone()))
            {
                rows.push(Row {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    private: c.private,
                    joined: true,
                    unread: self.channel_unread(&detail.space.id, &c.id),
                    detail: detail.space.name.clone(),
                    alternates: Vec::new(),
                    target: Target::Channel(detail.space.id.clone()),
                    search: None,
                });
            }
        }
        for d in &self.directs {
            // As web: a group by its title, found by its members' usernames.
            if let Some(group) = &d.group {
                rows.push(Row {
                    id: d.id.clone(),
                    name: group.title.clone(),
                    private: false,
                    joined: true,
                    unread: self.direct_unread(d),
                    detail: "Group".into(),
                    alternates: group.members.iter().map(|m| m.username.clone()).collect(),
                    target: Target::Direct,
                    search: None,
                });
                continue;
            }
            let Some(peer) = &d.peer else { continue };
            let own = Some(peer.id.as_str()) == me;
            rows.push(Row {
                id: d.id.clone(),
                name: if own {
                    format!("{} (you)", peer.display_name)
                } else {
                    peer.display_name.clone()
                },
                private: false,
                joined: true,
                unread: d.status == core::DirectStatus::Incoming || self.direct_unread(d),
                detail: format!("@{}", peer.username),
                alternates: vec![peer.username.clone()],
                target: Target::Direct,
                search: None,
            });
        }
        for space in self
            .spaces
            .iter()
            .flat_map(|s| &s.spaces)
            .filter(|s| !s.demo)
        {
            rows.push(Row {
                id: space.id.clone(),
                name: space.name.clone(),
                private: false,
                joined: true,
                unread: self.unread_spaces.iter().any(|s| s.id == space.id),
                detail: "Space".into(),
                alternates: Vec::new(),
                target: Target::Space,
                search: None,
            });
        }
        for p in &self.people {
            if Some(p.id.as_str()) == me
                || self.is_blocked(&p.id)
                || self.directs.iter().any(|d| d.is_with(&p.id))
            {
                continue;
            }
            rows.push(Row {
                id: p.id.clone(),
                name: p.display_name.clone(),
                private: false,
                joined: true,
                unread: false,
                detail: format!("@{}", p.username),
                alternates: vec![p.username.clone()],
                target: Target::Person(p.username.clone()),
                search: None,
            });
        }
        crate::browse::Browse {
            owner: false,
            space: self.space.clone().unwrap_or_default(),
            space_name: String::new(),
            rows,
            switcher: true,
            help: false,
            search_state: None,
        }
    }

    #[allow(clippy::type_complexity)]
    pub fn search_context_full(
        &self,
    ) -> (
        String,
        String,
        Option<String>,
        Option<caper_client::search::SearchSuggestionDirect>,
        Vec<caper_client::search::SearchSuggestionMember>,
        Vec<caper_client::search::SearchSuggestionChannel>,
        Vec<caper_client::search::SearchSuggestionDirect>,
        Vec<caper_client::search::SearchHistoryItem>,
    ) {
        let space_id = if self.direct.is_some() {
            String::new()
        } else {
            self.space.clone().unwrap_or_default()
        };
        let space_name = if self.direct.is_some() {
            String::new()
        } else {
            self.detail
                .as_ref()
                .map(|d| d.space.name.clone())
                .unwrap_or_default()
        };
        let channel_name = if self.direct.is_some() {
            None
        } else {
            self.channel.as_deref().and_then(|cid| {
                self.detail
                    .as_ref()?
                    .channels
                    .iter()
                    .find(|c| c.id == cid)
                    .map(|c| c.name.clone())
            })
        };
        let to_direct =
            |d: &core::DirectConversation| -> Option<caper_client::search::SearchSuggestionDirect> {
                if let Some(group) = &d.group {
                    Some(caper_client::search::SearchSuggestionDirect {
                        id: d.id.clone(),
                        label: group.title.clone(),
                        username: None,
                        is_group: true,
                    })
                } else {
                    d.peer
                        .as_ref()
                        .map(|p| caper_client::search::SearchSuggestionDirect {
                            id: d.id.clone(),
                            label: p.display_name.clone(),
                            username: Some(p.username.clone()),
                            is_group: false,
                        })
                }
            };
        let current_direct = self
            .direct
            .as_deref()
            .and_then(|did| self.directs.iter().find(|d| d.id == did))
            .and_then(to_direct);
        let members = self
            .detail
            .as_ref()
            .map(|d| {
                d.members
                    .iter()
                    .map(|m| caper_client::search::SearchSuggestionMember {
                        username: m.username.clone(),
                        display_name: m.display_name.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let channels = self
            .detail
            .as_ref()
            .map(|d| {
                d.channels
                    .iter()
                    .map(|c| caper_client::search::SearchSuggestionChannel {
                        name: c.name.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let directs = self.directs.iter().filter_map(to_direct).collect();
        (
            space_id,
            space_name,
            channel_name,
            current_direct,
            members,
            channels,
            directs,
            self.search_history.clone(),
        )
    }

    pub fn clear_search(&mut self) {
        self.search_hits.clear();
        self.search_has_more = false;
        self.search_next_offset = None;
        self.search_error = None;
    }

    pub fn search_has_more(&self) -> bool {
        self.search_has_more
    }

    pub fn search_error(&self) -> Option<String> {
        self.search_error.clone()
    }

    pub fn search_history(&self) -> Vec<caper_client::search::SearchHistoryItem> {
        self.search_history.clone()
    }

    pub fn load_search_history(&mut self, scope: caper_client::search::SearchScope) {
        let Some(token) = self.token.clone() else {
            return;
        };
        let space_id = if scope == caper_client::search::SearchScope::Space && self.direct.is_none()
        {
            self.space.clone()
        } else {
            None
        };
        self.worker.send(Command::LoadSearchHistory {
            epoch: self.account_epoch,
            token,
            scope,
            space_id,
        });
    }

    pub fn record_search_history(
        &mut self,
        scope: caper_client::search::SearchScope,
        query: &str,
        filters: &caper_client::search::SearchFilters,
        sort: caper_client::search::SearchSort,
    ) {
        let Some(token) = self.token.clone() else {
            return;
        };
        let space_id = if scope == caper_client::search::SearchScope::Space && self.direct.is_none()
        {
            self.space.clone()
        } else {
            None
        };
        self.worker.send(Command::RecordSearchHistory {
            epoch: self.account_epoch,
            token,
            scope,
            space_id,
            query: query.to_owned(),
            filters: Box::new(filters.clone()),
            sort,
        });
    }

    pub fn delete_search_history(&mut self, id: &str) {
        self.search_history.retain(|item| item.id != id);
        let Some(token) = self.token.clone() else {
            return;
        };
        self.worker.send(Command::DeleteSearchHistory {
            epoch: self.account_epoch,
            token,
            id: id.to_owned(),
        });
    }

    pub fn clear_search_history(&mut self, scope: caper_client::search::SearchScope) {
        self.search_history.clear();
        let Some(token) = self.token.clone() else {
            return;
        };
        let space_id = if scope == caper_client::search::SearchScope::Space && self.direct.is_none()
        {
            self.space.clone()
        } else {
            None
        };
        self.worker.send(Command::ClearSearchHistory {
            epoch: self.account_epoch,
            token,
            space_id,
        });
    }

    pub fn run_search(
        &mut self,
        query: &str,
        scope: caper_client::search::SearchScope,
        sort: caper_client::search::SearchSort,
        sort_touched: bool,
        filters: &caper_client::search::SearchFilters,
        append: bool,
    ) {
        let trimmed = query.trim();
        if trimmed.is_empty() && filters.is_empty() {
            self.clear_search();
            return;
        }
        let Some(token) = self.token.clone() else {
            return;
        };
        let offset = if append {
            match self.search_next_offset {
                Some(off) => off,
                None => return,
            }
        } else {
            0
        };
        let effective_sort = if sort_touched {
            sort
        } else if trimmed.is_empty() {
            caper_client::search::SearchSort::Newest
        } else {
            caper_client::search::SearchSort::Relevant
        };
        let current_space = if self.direct.is_some() {
            None
        } else {
            self.space.clone()
        };
        let current_channel = self.direct.clone().or_else(|| self.channel.clone());
        self.search_request = self.search_request.wrapping_add(1);
        self.search_error = None;
        let mut req = caper_client::search::SearchQuery {
            q: trimmed.to_owned(),
            scope: Some(scope),
            space_id: if scope == caper_client::search::SearchScope::Space {
                current_space.clone()
            } else {
                None
            },
            prefer_space_id: if scope == caper_client::search::SearchScope::All {
                current_space
            } else {
                None
            },
            prefer_channel_id: if scope == caper_client::search::SearchScope::All {
                current_channel
            } else {
                None
            },
            sort: Some(effective_sort),
            limit: Some(25),
            offset: Some(offset),
            ..Default::default()
        };
        filters.apply_to(&mut req);
        self.worker.send(Command::Search {
            epoch: self.account_epoch,
            request: self.search_request,
            token,
            query: Box::new(req),
            append,
        });
    }

    pub fn search_rows(&self, hide_current_space: bool) -> Vec<crate::browse::Row> {
        let current_space_id = if hide_current_space && self.direct.is_none() {
            self.space.as_deref()
        } else {
            None
        };
        self.search_hits
            .iter()
            .map(|hit| {
                let (main_snippet, filename) = hit.display_snippet();
                let loc = hit.location_label_for(current_space_id);
                let badge = hit.match_badge();
                let thumb = hit.thumbnail();
                let date = caper_client::search::format_hit_date(&hit.message.created_at);
                let files: Vec<(bool, String)> = hit
                    .message
                    .content
                    .attachments
                    .iter()
                    .filter(|a| {
                        matches!(
                            a.kind,
                            core::AttachmentKind::File | core::AttachmentKind::Audio
                        )
                    })
                    .take(3)
                    .map(|a| {
                        (
                            a.voice,
                            if a.voice {
                                "Voice message".to_owned()
                            } else {
                                a.name.clone()
                            },
                        )
                    })
                    .collect();
                let detail = match badge.as_deref() {
                    Some(b) => format!("{} in {loc} · {b}", hit.message.author.name),
                    None => format!("{} in {loc}", hit.message.author.name),
                };
                let accessible_name = if !main_snippet.is_empty() {
                    main_snippet.chars().take(120).collect()
                } else if let Some(ref f) = filename {
                    f.clone()
                } else {
                    badge.clone().unwrap_or_else(|| "Attachment".into())
                };
                crate::browse::Row {
                    id: hit.message.id.clone(),
                    name: accessible_name,
                    private: false,
                    joined: true,
                    unread: false,
                    detail,
                    alternates: Vec::new(),
                    target: crate::browse::Target::Message(hit.channel_id.clone()),
                    search: Some(crate::browse::SearchMeta {
                        author: hit.message.author.name.clone(),
                        location: loc,
                        date,
                        badge,
                        snippet: main_snippet,
                        filename,
                        thumb,
                        files,
                    }),
                }
            })
            .collect()
    }

    /// Loads other spaces' channels for the quick switcher that just opened.
    pub fn load_switcher_spaces(&mut self) {
        self.switcher_spaces.clear();
        let Some(token) = self.token.clone() else {
            return;
        };
        let open = self.detail.as_ref().map(|d| d.space.id.as_str());
        let spaces: Vec<String> = self
            .spaces
            .iter()
            .flat_map(|s| &s.spaces)
            .filter(|s| !s.demo && Some(s.id.as_str()) != open)
            .map(|s| s.id.clone())
            .collect();
        if !spaces.is_empty() {
            self.worker.send(Command::LoadSwitcherSpaces {
                epoch: self.account_epoch,
                token,
                spaces,
            });
        }
    }

    /// Opens a quick switcher row.
    pub fn switch_to(&mut self, row: &crate::browse::Row) {
        use crate::browse::Target;
        match &row.target {
            Target::Channel(space) => {
                if self.direct.is_some() || self.channel.as_deref() != Some(row.id.as_str()) {
                    self.navigate(Some(space.clone()), Some(row.id.clone()));
                }
            }
            Target::Direct => self.open_direct(row.id.clone()),
            Target::Space => {
                if self.direct.is_some() || self.space.as_deref() != Some(row.id.as_str()) {
                    self.navigate(Some(row.id.clone()), None);
                }
            }
            Target::Person(username) => self.create_direct(username.clone()),
            // The shortcuts sheet's rows only describe keys.
            Target::Shortcut => {}
            Target::Message(channel) => self.open_message_link(channel, &row.id),
        }
    }

    /// Alt+Up/Down: the previous or next conversation in the sidebar's
    /// order (the space's joined channels, then your notes and DMs); with
    /// `unread_only` (Alt+Shift), the previous or next unread one.
    pub fn step_conversation(&mut self, forward: bool, unread_only: bool) {
        let me = self.account_id.as_deref();
        let mut order: Vec<(Option<String>, String, bool)> = Vec::new();
        if let Some(detail) = &self.detail {
            for c in detail.channels.iter().filter(|c| c.joined) {
                let unread = self.channel_unread(&detail.space.id, &c.id);
                order.push((Some(detail.space.id.clone()), c.id.clone(), unread));
            }
        }
        let own = self
            .directs
            .iter()
            .filter(|d| me.is_some_and(|me| d.is_with(me)));
        let others = self
            .directs
            .iter()
            .filter(|d| !me.is_some_and(|me| d.is_with(me)));
        for d in own
            .chain(others)
            .filter(|d| d.status != core::DirectStatus::Incoming)
        {
            order.push((None, d.id.clone(), self.direct_unread(d)));
        }
        let current = order.iter().position(|(space, id, _)| match space {
            Some(_) => self.direct.is_none() && self.channel.as_deref() == Some(id.as_str()),
            None => self.direct.as_deref() == Some(id.as_str()),
        });
        let unread: Vec<bool> = order.iter().map(|(_, _, unread)| *unread).collect();
        if let Some(next) = caper_client::switcher::adjacent(&unread, current, forward, unread_only)
        {
            let (space, id, _) = order.swap_remove(next);
            match space {
                Some(space) => self.navigate(Some(space), Some(id)),
                None => self.open_direct(id),
            }
        }
    }

    /// The unread banner's snapshot while the visit's unread messages may
    /// still be in older history: its read sequence and unread count. Not in
    /// a View original window, which has no divider.
    pub fn unread_snapshot(&self) -> Option<(u64, u64)> {
        let marked_here = self
            .marked
            .as_ref()
            .is_some_and(|(c, root, _)| root.is_none() && self.channel.as_ref() == Some(c));
        if self.window.is_some() || self.unread_pending || marked_here {
            return None;
        }
        let oldest_seq = self
            .timeline
            .messages()
            .next()
            .and_then(|m| m.seq.parse::<u64>().ok());
        self.unread
            .filter(|(read, _, _)| oldest_seq.is_none_or(|oldest| oldest > read.saturating_add(1)))
            .map(|(read, _, count)| (read, count))
    }

    /// The unread banner's Mark as read: the visit's divider goes (a
    /// conversation marked unread acknowledges reads again) and the
    /// conversation is read through its newest message.
    pub fn mark_banner_read(&mut self) {
        self.unread = None;
        if self
            .marked
            .as_ref()
            .is_some_and(|(c, root, _)| root.is_none() && self.channel.as_ref() == Some(c))
        {
            self.marked = None;
        }
        if !self.mark_open_read() {
            self.mark_read();
        }
    }

    /// Escape in a conversation: marks it read through its newest message,
    /// even while reading further back. Whether there was anything to read.
    pub fn mark_open_read(&mut self) -> bool {
        if self.feedback_visit.is_some() {
            return false;
        }
        let (Some(channel), Some(token)) = (self.channel.clone(), self.token.clone()) else {
            return false;
        };
        if self
            .marked
            .as_ref()
            .is_some_and(|(c, root, _)| c == &channel && root.is_none())
        {
            let shown = self.marked.take().and_then(|(_, _, id)| {
                self.timeline
                    .messages()
                    .find(|m| m.id == id && self.in_channel(m))
                    .map(|m| self.shown(m))
            });
            if let Some(shown) = shown {
                self.queued.push(Update::Message(Box::new(shown)));
            }
        }
        if self.direct.as_ref() == Some(&channel) {
            let blocked =
                |d: &core::DirectConversation| d.peer_id().is_some_and(|id| self.is_blocked(id));
            let Some(index) = self.directs.iter().position(|d| {
                d.id == channel
                    && d.status != core::DirectStatus::Incoming
                    && d.has_unread()
                    && !blocked(d)
            }) else {
                return false;
            };
            let d = &mut self.directs[index];
            d.read_seq.clone_from(&d.last_seq);
            d.unread_count = Some(0);
            let seq = d.last_seq.clone();
            self.queued.push(Update::Badges);
            self.worker.send(Command::ReadDirect {
                token,
                id: channel,
                seq,
            });
            return true;
        }
        let Some(space) = self.space.clone() else {
            return false;
        };
        let Some(seq) = self
            .unread_spaces
            .iter()
            .filter(|s| s.id == space)
            .flat_map(|s| &s.channels)
            .find(|c| c.id == channel)
            .map(|c| c.last_seq.clone())
        else {
            return false;
        };
        for s in &mut self.unread_spaces {
            s.channels.retain(|c| c.id != channel);
        }
        self.unread_spaces.retain(|s| !s.channels.is_empty());
        self.reads.insert(channel.clone(), seq.clone());
        self.queued.push(Update::Badges);
        self.worker.send(Command::ReadChannel {
            epoch: 0,
            token,
            space,
            channel,
            seq,
        });
        true
    }

    /// Connected to a voice channel, where Ctrl+Shift+M and +D apply.
    pub fn in_call(&self) -> bool {
        matches!(self.voice.state.phase, Phase::Connected(_))
    }

    /// Joins the previewed channel; it opens joined once the server
    /// answers.
    pub fn join_channel(&mut self) {
        let (Some(token), Some(space), Some(channel)) = (
            self.token.clone(),
            self.space.clone(),
            self.open_preview().map(|c| c.id.clone()),
        ) else {
            return;
        };
        self.joining = true;
        self.join_error = None;
        self.worker.send(Command::Admin {
            generation: self.account_epoch,
            token,
            operation: AdminOperation::JoinChannel { space, channel },
        });
    }

    /// Invite people for the open space (Create invites), from its menu
    /// or a public channel's (whose link then opens in that channel).
    pub fn invite_people(
        &self,
        channel: Option<String>,
    ) -> Option<crate::invite_people::InvitePeople> {
        if !self.can(permissions::CREATE_INVITES) {
            return None;
        }
        self.space_dialog(channel)
    }

    /// Space settings for the open space, with any bit that opens them.
    pub fn space_settings(&self) -> Option<crate::invite_people::InvitePeople> {
        if !self.can(permissions::SETTINGS) {
            return None;
        }
        self.space_dialog(None)
    }

    /// The open space's dialog with your bits, rank and ownership, which
    /// decide its sections.
    fn space_dialog(&self, channel: Option<String>) -> Option<crate::invite_people::InvitePeople> {
        let d = self.detail.as_ref().filter(|d| !d.space.demo)?;
        let prefix = caper_client::invites::invite_url(self.media.api()?.base(), "");
        let public: Vec<_> = d
            .channels
            .iter()
            .filter(|c| !c.private)
            .map(|c| (c.id.clone(), c.name.clone()))
            .collect();
        let channel = channel.filter(|id| public.iter().any(|(p, _)| p == id));
        let mut ip = crate::invite_people::InvitePeople::new(
            d.space.id.clone(),
            d.space.name.clone(),
            channel,
            public,
            prefix,
            d.members.clone(),
        );
        ip.join_channel.clone_from(&d.join_channel_id);
        let me = self.account_id.as_deref();
        ip.bits = d.space.bits(me);
        ip.owner = d.space.is_owner(me);
        ip.rank = self.rank();
        ip.me = self.account_id.clone().unwrap_or_default();
        ip.detail = Some(Box::new(d.clone()));
        Some(ip)
    }

    /// Group settings for group DM `id` (its name and members), or its
    /// Leave group confirmation alone (`leave`).
    pub fn group_settings(
        &self,
        id: &str,
        leave: bool,
    ) -> Option<crate::invite_people::InvitePeople> {
        let d = self.directs.iter().find(|d| d.id == id)?;
        let group = d.group.as_ref()?;
        let me = self.account_id.clone()?;
        let members = group
            .members
            .iter()
            .map(|m| core::Member {
                admin: m.admin,
                id: m.id.clone(),
                username: m.username.clone(),
                display_name: m.display_name.clone(),
                avatar_id: m.avatar_id,
                avatar_asset: m.avatar_asset.clone(),
                avatar_url: m.avatar_url.clone(),
                owner: m.id == group.owner_id,
                role_ids: Vec::new(),
            })
            .collect();
        let ip = crate::invite_people::InvitePeople::new(
            d.id.clone(),
            group.title.clone(),
            None,
            Vec::new(),
            String::new(),
            members,
        );
        Some(ip.group_settings(
            crate::space_settings::GroupSettings {
                owner: group.owner_id == me,
                me,
                leave_only: leave,
            },
            group.name.as_deref().unwrap_or_default(),
        ))
    }

    /// Renames group `id`, adds people or removes someone (you: leave).
    pub fn group_change(&self, id: &str, change: caper_client::worker::GroupChange) {
        self.account(AccountOperation::Group {
            id: id.to_owned(),
            change,
        });
    }

    /// Whether a menu offers Invite people: the open space, or one of its
    /// public channels (egui's), with Create invites.
    pub fn can_invite(&self, scope: &Scope) -> bool {
        let Some(d) = self
            .detail
            .as_ref()
            .filter(|_| self.can(permissions::CREATE_INVITES))
        else {
            return false;
        };
        match scope {
            Scope::Space(space) => *space == d.space.id,
            Scope::Channel { space, channel } => {
                *space == d.space.id && d.channels.iter().any(|c| c.id == *channel && !c.private)
            }
            _ => false,
        }
    }

    /// The open space's custom icon link, for its menu's Copy space icon link.
    pub fn space_icon_url(&self, scope: &Scope) -> Option<String> {
        let Scope::Space(space) = scope else {
            return None;
        };
        if let Some(d) = self.detail.as_ref().filter(|d| d.space.id == *space) {
            return d.space.icon()?.url.map(str::to_owned);
        }
        self.spaces
            .as_ref()?
            .spaces
            .iter()
            .find(|s| s.id == *space)
            .and_then(|s| s.icon())
            .and_then(|i| i.url.map(str::to_owned))
    }

    /// Space `id`'s icon as Manage space shows it: the avatar, whether it
    /// is an uploaded icon, and the initial shown without one.
    pub fn space_icon_view(&self, id: &str) -> Option<(crate::avatars::Avatar, bool, String)> {
        let space = self
            .detail
            .as_ref()
            .map(|d| &d.space)
            .filter(|s| s.id == id)
            .or_else(|| self.spaces.as_ref()?.spaces.iter().find(|s| s.id == id))?;
        let initial = space
            .name
            .chars()
            .next()
            .map(|c| c.to_uppercase().collect())
            .unwrap_or_default();
        Some((
            crate::avatars::Avatar::icon(space),
            space.icon_asset.is_some(),
            initial,
        ))
    }

    /// Whether a menu offers Space settings or Channel settings: the open
    /// space, or any of its channels, with a bit that opens them.
    pub fn can_manage(&self, scope: &Scope) -> bool {
        let Some(d) = self.detail.as_ref() else {
            return false;
        };
        match scope {
            Scope::Space(space) => *space == d.space.id && self.can(permissions::SETTINGS),
            Scope::Channel { space, channel } => {
                *space == d.space.id
                    && self.can(permissions::CHANNEL_SETTINGS)
                    && d.channels.iter().any(|c| c.id == *channel)
            }
            _ => false,
        }
    }

    /// Channel settings for one of the open space's channels, with a bit
    /// that opens them.
    pub fn channel_settings(&self, id: &str) -> Option<crate::invite_people::InvitePeople> {
        if !self.can(permissions::CHANNEL_SETTINGS) {
            return None;
        }
        let c = self.detail.as_ref()?.channels.iter().find(|c| c.id == id)?;
        let owner = self.account_id.clone()?;
        Some(
            self.space_dialog(None)?
                .channel_settings(c.id.clone(), &c.name, c.private, owner),
        )
    }

    /// Sends an owner's space or member change.
    pub fn admin(&self, operation: AdminOperation) {
        if let Some(token) = self.token.clone() {
            self.worker.send(Command::Admin {
                generation: self.account_epoch,
                token,
                operation,
            });
        }
    }

    /// Whether listed space `id`'s rail tile can be moved: signed in, and
    /// not the demo.
    pub fn can_order_space(&self, id: &str) -> bool {
        self.token.is_some()
            && self
                .spaces
                .iter()
                .flat_map(|s| &s.spaces)
                .any(|s| s.id == id && !s.demo)
    }

    /// The rail's new order (space ids, top to bottom): the list takes it
    /// at once, then every listed space's id is saved in that order. Its
    /// answer is told apart by `ORDER_SPACES`; a failure says so.
    pub fn order_spaces(&mut self, ids: &[String]) {
        let (Some(token), Some(spaces)) = (self.token.clone(), &mut self.spaces) else {
            return;
        };
        // Stable: a space the rail didn't show yet keeps its place after them.
        spaces
            .spaces
            .sort_by_key(|s| ids.iter().position(|id| *id == s.id).unwrap_or(usize::MAX));
        self.order_revision += 1;
        let spaces = spaces.spaces.iter().map(|s| s.id.clone()).collect();
        self.worker.send(Command::Admin {
            generation: self.account_epoch | ORDER_SPACES,
            token,
            operation: AdminOperation::OrderSpaces { spaces },
        });
    }

    /// Whether you hold any of `flags` in listed space `id` (the open
    /// space's own bits while it is open); None for the demo or an
    /// unlisted one.
    pub fn listed_can(&self, id: &str, flags: u64) -> Option<bool> {
        let space = self
            .spaces
            .iter()
            .flat_map(|s| &s.spaces)
            .find(|s| s.id == id && !s.demo)?;
        let me = self.account_id.as_deref();
        Some(match self.detail.as_ref().filter(|d| d.space.id == id) {
            Some(d) => d.can(me, flags),
            None => space.can(me, flags),
        })
    }

    /// Whether you own listed space `id` (its owner can't leave it).
    pub fn owns_listed_space(&self, id: &str) -> bool {
        self.spaces
            .iter()
            .flat_map(|s| &s.spaces)
            .any(|s| s.id == id && s.is_owner(self.account_id.as_deref()))
    }

    /// The open space as last read.
    pub fn space_detail(&self) -> Option<&core::SpaceDetail> {
        self.detail.as_ref()
    }

    /// You hold any of the space bits `flags` in the open space.
    pub fn can(&self, flags: u64) -> bool {
        self.detail
            .as_ref()
            .is_some_and(|d| d.can(self.account_id.as_deref(), flags))
    }

    /// Your bits in the open conversation: every bit in a DM, none in the
    /// demo.
    pub fn here_bits(&self) -> u64 {
        match (&self.detail, &self.channel) {
            (Some(d), Some(channel)) if self.direct.is_none() => {
                if d.space.demo {
                    0
                } else {
                    d.channel_bits(channel, self.account_id.as_deref())
                }
            }
            _ => permissions::ALL,
        }
    }

    /// You hold any of the channel bits `flags` in the open conversation.
    pub fn can_here(&self, flags: u64) -> bool {
        self.here_bits() & flags != 0
    }

    /// Your rank in the open space (`SpaceDetail::rank`).
    pub fn rank(&self) -> i64 {
        self.detail
            .as_ref()
            .map_or(0, |d| d.rank(self.account_id.as_deref(), &d.members))
    }

    /// A roles card opened: answers for an earlier one are passed over.
    pub fn roles_opened(&mut self) {
        self.roles_request += 1;
    }

    /// Sends a roles change or load for the open space; its answer comes
    /// back as `Update::Roles` while the same card is open.
    pub fn roles(&mut self, operation: caper_client::worker::RolesOperation) -> u64 {
        if let (Some(token), Some(space)) = (
            self.token.clone(),
            self.detail.as_ref().map(|d| d.space.id.clone()),
        ) {
            self.worker.send(Command::Roles {
                epoch: self.account_epoch,
                request: self.roles_request,
                token,
                space,
                operation,
            });
        }
        self.roles_request
    }

    /// `space.permissions`: the spaces list and the open space load again
    /// for fresh bits; an older refresh's answer is passed over.
    fn permissions_changed(&mut self) {
        self.permissions_fresh = true;
        self.detail_checked = None;
        self.membership_pending = false;
        self.refresh_membership();
    }

    /// A finished roles request: the space it reloaded becomes the open
    /// one, then what it brought goes to the window.
    fn roles_answered(
        &mut self,
        request: u64,
        space: &str,
        result: Result<caper_client::worker::RolesResult, String>,
        out: &mut Vec<Update>,
    ) {
        use caper_client::worker::RolesResult;
        if self.detail.as_ref().is_none_or(|d| d.space.id != space) {
            return;
        }
        let (update, detail) = match result {
            Err(error) => (RolesUpdate::Failed(error), None),
            Ok(RolesResult::Saved { role, detail }) => (RolesUpdate::Saved(role), Some(detail)),
            Ok(RolesResult::MemberRoles {
                member,
                role_ids,
                detail,
            }) => (RolesUpdate::MemberRoles { member, role_ids }, Some(detail)),
            Ok(RolesResult::Overwrites {
                channel,
                overwrites,
            }) => (
                RolesUpdate::Overwrites {
                    channel,
                    overwrites,
                },
                None,
            ),
            Ok(RolesResult::Audit { before, page }) => (RolesUpdate::Audit { before, page }, None),
        };
        if let Some(detail) = detail {
            let mut detail = *detail;
            if let Some(open) = &self.detail {
                detail.keep_permissions(open);
            }
            self.detail = Some(detail);
            out.push(Update::Categories(self.sidebar()));
            out.push(Update::Permissions);
        }
        out.push(Update::Roles(request, Box::new(update)));
    }

    pub fn space_name(&self) -> String {
        self.detail
            .as_ref()
            .map_or_else(String::new, |d| d.space.name.clone())
    }

    /// Whether a space (`space`) or a channel in the open space can be
    /// created within the account's limits (egui's `can_create_space`
    /// and `can_create_channel`).
    pub fn can_create(&self, space: bool) -> bool {
        let Some(limits) = &self.limits else {
            return false;
        };
        if !space {
            return self
                .detail
                .as_ref()
                .is_some_and(|d| d.channels.len() < limits.channels_per_space);
        }
        let listed: Vec<&core::Space> = self
            .spaces
            .iter()
            .flat_map(|s| &s.spaces)
            .filter(|s| !s.demo)
            .collect();
        let owned = listed
            .iter()
            .filter(|s| self.account_id.as_deref() == Some(s.owner_id.as_str()))
            .count();
        owned < limits.owned_spaces && listed.len() < limits.total_spaces
    }

    /// Create space's or Create channel's name: web's title, or the
    /// limit that stops it.
    pub fn create_label(&self, space: bool) -> String {
        let limits = self.limits.as_ref();
        match (space, self.can_create(space)) {
            (true, true) => "Create space".into(),
            (false, true) => "Create channel".into(),
            (true, false) => {
                let (owned, total) = limits.map_or((20, 100), |l| (l.owned_spaces, l.total_spaces));
                format!("Space limit reached ({owned} owned, {total} total)")
            }
            (false, false) => format!(
                "Channel limit reached ({})",
                limits.map_or(100, |l| l.channels_per_space)
            ),
        }
    }

    /// Creates a space (Create a space) or a channel in the open space
    /// (Create a channel); `Update::Left` answers, and it opens.
    /// A channel's `Some((private, category))`.
    pub fn create(&mut self, name: String, channel: Option<(bool, Option<String>)>) {
        let Some(token) = self.token.clone() else {
            return;
        };
        let operation = match (channel, self.space.clone()) {
            (None, _) => AdminOperation::CreateSpace { name },
            (Some((private, category)), Some(space)) => AdminOperation::CreateChannel {
                space,
                name,
                private,
                category,
            },
            (Some(_), None) => return,
        };
        self.worker.send(Command::Admin {
            generation: self.account_epoch,
            token,
            operation,
        });
    }

    /// The open space's sidebar as `conversation` builds it, without
    /// messages: its channels in order, categories and channel ids.
    pub fn sidebar(&self) -> Box<(Conversation, Ids)> {
        let spaces = self.spaces.clone().unwrap_or_else(|| core::Spaces {
            spaces: Vec::new(),
            invitations: Vec::new(),
            limits: None,
        });
        Box::new(conversation(
            &spaces,
            self.detail.as_ref(),
            self.channel.as_deref(),
            &[],
            self.me.as_deref(),
            false,
            None,
            self.direct_head(),
            &[],
            &self.hidden_channels(self.detail.as_ref()),
        ))
    }

    /// The open space's categories as (id, title), in sidebar order.
    pub fn categories(&self) -> Vec<(String, String)> {
        self.detail.as_ref().map_or_else(Vec::new, |d| {
            d.categories
                .iter()
                .map(|c| (c.id.clone(), c.title()))
                .collect()
        })
    }

    /// The open space's category `id`: its name and emoji.
    pub fn category(&self, id: &str) -> Option<(String, Option<String>)> {
        let c = self
            .detail
            .as_ref()?
            .categories
            .iter()
            .find(|c| c.id == id)?;
        Some((c.name.clone(), c.emoji.clone()))
    }

    /// Joined channel `id`'s category, when it names one that still exists.
    pub fn channel_category(&self, id: &str) -> Option<String> {
        let d = self.detail.as_ref()?;
        d.channels
            .iter()
            .find(|c| c.id == id)?
            .category_id
            .clone()
            .filter(|k| d.categories.iter().any(|c| c.id == *k))
    }

    /// Creates (`category` None) or edits a category in the open space;
    /// `Update::Categories` answers with the space as it now reads.
    pub fn save_category(&self, category: Option<String>, name: String, emoji: Option<String>) {
        if let Some(space) = self.space.clone() {
            self.admin(AdminOperation::SaveCategory {
                space,
                category,
                name,
                emoji,
            });
        }
    }

    /// Deletes a category; its channels stay, listed without one.
    pub fn delete_category(&self, category: String) {
        if let Some(space) = self.space.clone() {
            self.admin(AdminOperation::DeleteCategory { space, category });
        }
    }

    /// Whether category `id`'s heading is collapsed on this device.
    pub fn category_collapsed(&self, id: &str) -> bool {
        self.collapsed_categories.iter().any(|c| c == id)
    }

    /// Collapses or expands category `id`'s heading, remembered across
    /// spaces and restarts as web keeps it in local storage.
    pub fn set_category_collapsed(&mut self, id: &str, collapsed: bool) {
        self.collapsed_categories.retain(|c| c != id);
        if collapsed {
            self.collapsed_categories.push(id.to_owned());
        }
        let value = serde_json::to_string(&self.collapsed_categories).unwrap_or_default();
        self.preferences.set(COLLAPSED_CATEGORIES, value);
    }

    /// The open space's private channels you're invited to.
    pub fn channel_invitations(&self) -> &[core::ChannelInvitation] {
        self.detail
            .as_ref()
            .map_or(&[], |d| d.channel_invitations.as_slice())
    }

    /// Whether `invitation` is still offered (one answered elsewhere or
    /// withdrawn closes its dialog).
    pub fn offered(&self, invitation: &Invitation) -> bool {
        match invitation {
            Invitation::Space(s) => self.invitations.iter().any(|i| i.id == s.id),
            Invitation::Channel(c) => self
                .channel_invitations()
                .iter()
                .any(|i| i.channel.id == c.channel.id),
        }
    }

    /// Accepts or declines `invitation`; `Update::Left` answers.
    pub fn answer_invitation(&mut self, invitation: &Invitation, accept: bool) {
        let Some(token) = self.token.clone() else {
            return;
        };
        let operation = match (invitation, accept) {
            (Invitation::Space(s), true) => AdminOperation::AcceptInvitation {
                space: s.id.clone(),
            },
            (Invitation::Space(s), false) => AdminOperation::DeclineInvitation {
                space: s.id.clone(),
            },
            (Invitation::Channel(c), true) => AdminOperation::AcceptChannelInvitation {
                space: c.channel.space_id.clone(),
                channel: c.channel.id.clone(),
            },
            (Invitation::Channel(c), false) => AdminOperation::DeclineChannelInvitation {
                space: c.channel.space_id.clone(),
                channel: c.channel.id.clone(),
            },
        };
        self.worker.send(Command::Admin {
            generation: self.account_epoch,
            token,
            operation,
        });
    }

    /// Join with invite link: the pasted link's preview, then joining
    /// it. Returns the request, which `Update::InviteLink` answers.
    pub fn preview_invite(&mut self, code: String) -> u64 {
        self.invite_request += 1;
        let request = self.invite_request;
        self.account(AccountOperation::PreviewInvite { request, code });
        request
    }

    pub fn join_invite(&mut self, code: String) -> u64 {
        self.invite_request += 1;
        let request = self.invite_request;
        self.account(AccountOperation::JoinInvite { request, code });
        request
    }

    /// Web's invite join: the space joins the list (a member just opens
    /// it), then opens at the link's channel or its first joined one.
    fn joined_invite(
        &mut self,
        joined: caper_client::invites::JoinedInvite,
        out: &mut Vec<Update>,
    ) {
        let space = joined.space;
        self.invitations.retain(|s| s.id != space.id);
        if let Some(s) = &mut self.spaces {
            match s.spaces.iter_mut().find(|s| s.id == space.id) {
                Some(existing) => *existing = space.clone(),
                None => s.spaces.push(space.clone()),
            }
        }
        self.navigate(Some(space.id), joined.channel_id);
        out.push(Update::Invitations);
    }

    /// Web's membership reconcile, every 15 seconds and when the window
    /// regains focus: invitations made meanwhile appear.
    fn refresh_membership(&mut self) {
        let Some(token) = self.token.clone() else {
            return;
        };
        self.membership_at = Some(Instant::now());
        self.host.wake_after(MEMBERSHIP_EVERY);
        if self.membership_pending {
            return;
        }
        self.membership_pending = true;
        self.membership_request += 1;
        let space = self.space.clone().filter(|space| {
            self.direct.is_none()
                && !(self.feed_live && self.detail_checked.as_ref() == Some(space))
        });
        if self.feed_live && space.is_some() {
            self.detail_checked.clone_from(&space);
        }
        self.worker.send(Command::RefreshMembership {
            epoch: self.account_epoch,
            request: self.membership_request,
            revision: self.order_revision,
            navigation: self.navigation,
            token,
            space,
        });
    }

    /// A notification's invitation (egui's `OpenInvitation`): the
    /// account's spaces are read again first, so a withdrawn one says so.
    fn open_invitation(&mut self, space: String, channel: Option<String>) {
        let Some(token) = self.token.clone() else {
            return;
        };
        self.navigation += 1;
        self.worker.send(Command::OpenInvitation {
            epoch: self.account_epoch,
            navigation: self.navigation,
            token,
            space,
            channel,
        });
    }

    /// The notification's invitation, still offered: a space's dialog
    /// shows; a channel's once its space is open.
    fn invitation_loaded(
        &mut self,
        space: String,
        channel: Option<String>,
        result: Result<(core::Spaces, Option<core::SpaceDetail>), String>,
        out: &mut Vec<Update>,
    ) {
        let gone = || Update::Warning("This invitation is no longer available.".into());
        let (spaces, detail) = match result {
            Ok(loaded) => loaded,
            Err(e) => return out.push(Update::Warning(e)),
        };
        self.invitations = spaces.invitations;
        out.push(Update::Invitations);
        let Some(channel) = channel else {
            match self.invitations.iter().find(|s| s.id == space) {
                Some(s) => out.push(Update::Invitation(Invitation::Space(s.clone()))),
                None => out.push(gone()),
            }
            return;
        };
        let Some(detail) = detail else {
            return out.push(gone());
        };
        let Some(invite) = detail
            .channel_invitations
            .iter()
            .find(|i| i.channel.id == channel)
            .cloned()
        else {
            return out.push(gone());
        };
        if self.direct.is_none() && self.space.as_deref() == Some(detail.space.id.as_str()) {
            self.detail = Some(detail);
            out.push(Update::Invitation(Invitation::Channel(invite)));
        } else {
            self.navigate(Some(space), None);
            self.invite_focus = Some((self.navigation, channel));
        }
    }

    /// Whether you can leave the open space: it is someone else's (an
    /// owner manages or deletes theirs), as in egui.
    pub fn can_leave_space(&self) -> bool {
        self.detail.as_ref().is_some_and(|d| {
            !d.space.demo && self.account_id.as_deref() != Some(d.space.owner_id.as_str())
        })
    }

    /// What leaving a menu's space or channel leaves, named for its
    /// dialog.
    pub fn leave_target(&self, scope: &Scope) -> Option<crate::overlay::Leave> {
        let detail = self.detail.as_ref()?;
        // Administrators keep access to private channels after leaving.
        let admin = detail.can(self.account_id.as_deref(), permissions::ADMINISTRATOR);
        match scope {
            Scope::Space(space) if *space == detail.space.id => Some(crate::overlay::Leave {
                space: space.clone(),
                channel: None,
                name: detail.space.name.clone(),
                private: false,
            }),
            Scope::Channel { space, channel } if *space == detail.space.id => {
                let c = detail.channels.iter().find(|c| c.id == *channel)?;
                Some(crate::overlay::Leave {
                    space: space.clone(),
                    channel: Some(channel.clone()),
                    name: c.name.clone(),
                    private: c.private && !admin,
                })
            }
            _ => None,
        }
    }

    /// Leaves a space or channel; `Update::Left` answers.
    pub fn leave(&mut self, leave: &crate::overlay::Leave) {
        let (Some(token), Some(member)) = (self.token.clone(), self.account_id.clone()) else {
            return;
        };
        let operation = match &leave.channel {
            Some(channel) => AdminOperation::LeaveChannel {
                space: leave.space.clone(),
                channel: channel.clone(),
            },
            None => AdminOperation::LeaveSpace {
                space: leave.space.clone(),
                member,
            },
        };
        self.worker.send(Command::Admin {
            generation: self.account_epoch,
            token,
            operation,
        });
    }

    /// Another space or channel opens after one was left: the next
    /// account space, else a DM (egui's `forget_open_space`).
    fn left(&mut self, result: AdminResult, out: &mut Vec<Update>) {
        match result {
            AdminResult::SpaceLeft(id) => {
                self.voice.revoke_space(&id);
                self.last_channel.remove(&id);
                if let Some(s) = &mut self.spaces {
                    s.spaces.retain(|s| s.id != id);
                }
                // Fence late history/gateway responses and discard the departed
                // conversation even when there is nothing else to navigate to.
                self.discard_voice_sends();
                self.release_parked();
                self.generation += 1;
                self.navigation += 1;
                self.media_watched = None;
                self.media_epoch += 1;
                self.rosters.clear();
                self.worker.send(Command::StopGateway);
                self.detail = None;
                self.pending_space = None;
                self.space = None;
                self.channel = None;
                self.direct = None;
                self.chat_token = None;
                *self.timeline_mut() = core::Timeline::default();
                self.thread = None;
                self.thread_cache.clear();
                self.thread_unread.clear();
                self.thread_unread_busy = false;
                self.thread_unread_dirty = false;
                self.thread_prefetch.clear();
                self.thread_subscriptions.clear();
                self.thread_subscription_prefetch.clear();
                self.thread_only.clear();
                self.window = None;
                self.context_loading = false;
                self.prefetch = None;
                self.focus = None;
                self.invite_focus = None;
                self.has_more = false;
                self.loading_older = false;
                self.older_error = None;
                self.rosters.clear();
                if let Some(spaces) = &self.spaces {
                    out.push(Update::Loaded(Box::new(conversation(
                        spaces,
                        None,
                        None,
                        &[],
                        self.me.as_deref(),
                        false,
                        None,
                        None,
                        &[],
                        &HashSet::new(),
                    ))));
                }
                let next = self
                    .spaces
                    .as_ref()
                    .and_then(|s| s.spaces.iter().find(|s| !s.demo))
                    .map(|s| s.id.clone());
                let direct = self.directs.first().map(|d| d.id.clone());
                match (next, direct) {
                    (Some(space), _) => self.navigate(Some(space), None),
                    (None, Some(direct)) => self.navigate(None, Some(direct)),
                    (None, None) => {}
                }
            }
            AdminResult::ChannelLeft(channel) => {
                self.voice.revoke_channel(&channel);
                self.last_channel.retain(|_, ch| ch != &channel);
                // The space reloads without it; another channel opens
                // only when it was the open one.
                let open = self.channel.clone().filter(|c| *c != channel);
                self.navigate(self.space.clone(), open);
            }
            AdminResult::ChannelMembership {
                detail,
                channel,
                joined: true,
            } => {
                // It opens, now in the sidebar with its composer (joined
                // from a preview or an accepted invitation).
                self.joining = false;
                self.navigate(Some(detail.space.id.clone()), Some(channel));
            }
            AdminResult::SpaceCreated(space) => {
                if let Some(s) = &mut self.spaces {
                    s.spaces.push(space.clone());
                }
                self.navigate(Some(space.id), None);
            }
            AdminResult::ChannelCreated(channel) => {
                if let Some(d) = &mut self.detail {
                    d.channels.push(channel.clone());
                }
                // A new private channel's settings open, to add its people
                // (web's).
                let settings = channel.private.then(|| channel.id.clone());
                self.navigate(Some(channel.space_id), Some(channel.id));
                out.push(Update::Left(None));
                out.extend(settings.map(Update::ChannelSettings));
                return;
            }
            AdminResult::Categories(detail) => {
                // The space as it now reads, with the category change.
                if self
                    .detail
                    .as_ref()
                    .is_some_and(|d| d.space.id == detail.space.id)
                {
                    self.detail = Some(*detail);
                    out.push(Update::Categories(self.sidebar()));
                }
                return;
            }
            AdminResult::SpaceDeleted(id) => {
                // The dialog closes, and the space goes as a left one does.
                out.push(invite_answer(crate::invite_people::Answer::Deleted));
                return self.left(AdminResult::SpaceLeft(id), out);
            }
            AdminResult::ChannelDeleted(channel) => {
                if let Some(d) = &mut self.detail {
                    d.channels.retain(|c| c.id != channel);
                }
                out.push(invite_answer(crate::invite_people::Answer::Deleted));
                return self.left(AdminResult::ChannelLeft(channel), out);
            }
            AdminResult::SpaceUpdated(space) => {
                if let Some(d) = self.detail.as_mut().filter(|d| d.space.id == space.id) {
                    d.space.name = space.name.clone();
                }
                if let Some(s) = self
                    .spaces
                    .as_mut()
                    .and_then(|s| s.spaces.iter_mut().find(|s| s.id == space.id))
                {
                    s.name = space.name.clone();
                }
                out.push(invite_answer(crate::invite_people::Answer::SpaceSaved(
                    space,
                )));
                return;
            }
            AdminResult::ChannelUpdated(channel) => {
                if let Some(c) = self
                    .detail
                    .as_mut()
                    .and_then(|d| d.channels.iter_mut().find(|c| c.id == channel.id))
                {
                    c.name = channel.name.clone();
                    c.private = channel.private;
                }
                out.push(invite_answer(crate::invite_people::Answer::ChannelSaved(
                    channel,
                )));
                return;
            }
            AdminResult::Members {
                channel: Some(channel),
                members,
                invitations,
            } => {
                out.push(invite_answer(crate::invite_people::Answer::Members {
                    channel,
                    members,
                    invitations,
                }));
                return;
            }
            AdminResult::MemberAdded {
                channel: Some(channel),
                member,
            } => {
                out.push(invite_answer(
                    crate::invite_people::Answer::ChannelInvited { channel, member },
                ));
                return;
            }
            AdminResult::MemberRemoved {
                channel: None,
                member,
            } => {
                if let Some(d) = &mut self.detail {
                    d.members.retain(|m| m.id != member);
                }
                out.push(invite_answer(crate::invite_people::Answer::SpaceRemoved(
                    member,
                )));
                return;
            }
            AdminResult::MemberRemoved {
                channel: Some(channel),
                member,
            } => {
                out.push(invite_answer(
                    crate::invite_people::Answer::ChannelRemoved { channel, member },
                ));
                return;
            }
            AdminResult::InvitationAccepted(space) => {
                self.invitations.retain(|s| s.id != space.id);
                if let Some(s) = &mut self.spaces
                    && !s.spaces.iter().any(|s| s.id == space.id)
                {
                    s.spaces.push(space.clone());
                }
                self.navigate(Some(space.id), None);
                out.push(Update::Invitations);
            }
            AdminResult::InvitationDeclined(space) => {
                self.invitations.retain(|s| s.id != space);
                out.push(Update::Invitations);
            }
            AdminResult::Invitations(members) => {
                out.push(invite_answer(crate::invite_people::Answer::Invitations(
                    members,
                )));
                return;
            }
            AdminResult::InvitationCreated(member) => {
                out.push(invite_answer(crate::invite_people::Answer::Invited(member)));
                return;
            }
            AdminResult::InvitationCancelled(user) => {
                out.push(invite_answer(crate::invite_people::Answer::Cancelled(user)));
                return;
            }
            AdminResult::ChannelInvitationDeclined(channel) => {
                if let Some(d) = &mut self.detail {
                    d.channel_invitations.retain(|i| i.channel.id != channel);
                }
                out.push(Update::Invitations);
            }
            _ => return,
        }
        out.push(Update::Left(None));
    }

    /// Whether a call is under way anywhere.
    pub fn in_voice(&self) -> bool {
        !matches!(self.voice.state.phase, Phase::Idle | Phase::Failed(_))
    }

    /// Why channel `id`'s voice can't be joined now (egui's
    /// `join_unavailable`).
    pub fn join_unavailable(&self, id: &str) -> Option<&'static str> {
        if self.detail.as_ref().is_some_and(|d| {
            d.channels.iter().any(|c| c.id == id)
                && !d.can_in(id, self.account_id.as_deref(), permissions::CONNECT)
        }) {
            return Some(permissions::CONNECT_DENIED);
        }
        match self.availability.get(id) {
            Some(true) => None,
            Some(false) => Some("Joining is not available at this time."),
            None => Some("Checking voice availability\u{2026}"),
        }
    }

    /// Where a join of channel `id` goes: a joined channel of the open
    /// space, signed in and available.
    fn voice_target(&self, id: &str) -> Option<(CallContext, String)> {
        let detail = self.detail.as_ref()?;
        let target = detail.channels.iter().find(|c| c.id == id && c.joined)?;
        if self.token.is_none() || detail.space.demo || self.join_unavailable(id).is_some() {
            return None;
        }
        Some((
            CallContext {
                channel_id: target.id.clone(),
                channel_name: target.name.clone(),
                space_name: detail.space.name.clone(),
            },
            detail.space.id.clone(),
        ))
    }

    /// egui's `voice_action`: what voice offers in channel `id` now.
    pub fn voice_action(&self, id: &str) -> VoiceAction {
        let own = self.own_call(id);
        let authorizing = self.pending_join.as_ref().map(|(c, ..)| c.as_str());
        let connecting = matches!(
            self.voice.state.phase,
            Phase::Joining(_) | Phase::Reconnecting(_)
        );
        if own && matches!(self.voice.state.phase, Phase::Connected(_)) {
            VoiceAction::Leave
        } else if authorizing == Some(id) || own && connecting {
            VoiceAction::Joining
        } else {
            VoiceAction::Join {
                switching: self.in_voice(),
                enabled: authorizing.is_none()
                    && !connecting
                    && (self.voice_target(id).is_some() || self.direct_target(id).is_some()),
            }
        }
    }

    /// Web prepares a join as the pointer nears Join; the API keeps it 8 s,
    /// so it is asked again at most every 4 s.
    pub fn prepare_voice(&mut self, id: &str) {
        let (Some(token), Some(_)) = (self.token.clone(), self.voice_target(id)) else {
            return;
        };
        if self.own_call(id)
            || self
                .prepared
                .get(id)
                .is_some_and(|at| at.elapsed() < Duration::from_secs(4))
        {
            return;
        }
        self.prepared.insert(id.to_owned(), Instant::now());
        self.worker.send(Command::PrepareVoice {
            token,
            channel: id.to_owned(),
        });
    }

    /// Join or Switch (egui's `join_voice_channel`): the space membership
    /// is checked, then the call joins.
    pub fn join_voice(&mut self, id: &str) {
        if self
            .pending_join
            .as_ref()
            .is_some_and(|(_, generation, _)| *generation == self.voice.state.generation)
            || matches!(
                self.voice.state.phase,
                Phase::Joining(_) | Phase::Reconnecting(_)
            )
            || self.own_call(id)
        {
            return;
        }
        let clicked = chrono::Utc::now().timestamp_millis().max(0) as u64;
        // A DM's call joins at once: the server checks who is in it.
        if let (Some(token), Some(context)) = (self.token.clone(), self.direct_target(id)) {
            let started = self.rosters.get(id).and_then(|(_, s)| *s);
            let name = Some(self.account_name.clone())
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| "Guest".into());
            self.voice
                .join_direct(context, token, name, clicked, started);
            self.queued.push(Update::Voice);
            return;
        }
        let (Some(token), Some((_, space))) = (self.token.clone(), self.voice_target(id)) else {
            return;
        };
        self.join_request += 1;
        self.pending_join = Some((id.to_owned(), self.voice.state.generation, clicked));
        self.worker.send(Command::CheckVoice {
            request: self.join_request,
            voice_generation: self.voice.state.generation,
            token,
            space,
            channel: id.to_owned(),
        });
        self.queued.push(Update::Voice);
    }

    fn accept_join(
        &mut self,
        request: u64,
        voice_generation: u64,
        space: &str,
        channel: &str,
        result: Result<(), caper_client::worker::LoadError>,
    ) {
        if request != self.join_request {
            return;
        }
        let Some((_, _, clicked)) = self.pending_join.take() else {
            return;
        };
        if voice_generation != self.voice.state.generation {
            return;
        }
        let Some((context, target)) = self.voice_target(channel) else {
            return;
        };
        if target != space {
            return;
        }
        match result {
            Ok(()) => {
                let started = self.rosters.get(channel).and_then(|(_, s)| *s);
                let name = Some(self.account_name.clone())
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| "Guest".into());
                self.voice.join(
                    context,
                    Some(target),
                    self.token.clone(),
                    name,
                    clicked,
                    started,
                );
            }
            Err(e) => {
                if e.access_denied {
                    self.availability.insert(channel.to_owned(), false);
                    self.rosters.remove(channel);
                }
                self.voice.error = Some(e.message);
            }
        }
    }

    fn landings(&self) -> caper_client::navigation::SpaceLandings {
        caper_client::navigation::SpaceLandings::restore(
            self.preferences
                .get(caper_client::navigation::SpaceLandings::STORAGE_KEY)
                .unwrap_or_default(),
        )
    }

    /// The next launch, such as after a restart to update, opens here.
    fn save_landing(&mut self, space: &str, channel: &str) {
        let Some(account) = self.account_id.clone() else {
            return;
        };
        let mut landings = self.landings();
        landings.set(
            &account,
            caper_client::navigation::SpaceLanding {
                space: space.to_owned(),
                channel: Some(channel.to_owned()),
            },
        );
        if let Some(json) = landings.to_json() {
            self.preferences
                .set(caper_client::navigation::SpaceLandings::STORAGE_KEY, json);
        }
    }

    /// Restart to update: the reopened Caper joins this call again.
    pub fn save_rejoin(&mut self) {
        if let Some(rejoin) = self.voice.rejoin() {
            self.preferences.set(REJOIN, rejoin.to_json());
        }
    }

    /// After a restart to update, joins the call it left once its channel
    /// can be joined, opening the call's space first when another is open.
    fn rejoin_call(&mut self) {
        let Some((rejoin, opened)) = self.rejoin.clone() else {
            return;
        };
        if rejoin.expired() || !matches!(self.voice.state.phase, Phase::Idle) {
            self.rejoin = None;
            return;
        }
        if self.token.is_none() {
            return;
        }
        let channel = rejoin.channel;
        let joinable = match rejoin.space {
            None => self.direct_target(&channel).is_some(),
            Some(space) => match &self.detail {
                Some(detail) if detail.space.id != space => {
                    if !opened {
                        self.rejoin = self.rejoin.take().map(|(rejoin, _)| (rejoin, true));
                        self.navigate(Some(space), Some(channel.clone()));
                    }
                    false
                }
                Some(_) => self.voice_target(&channel).is_some(),
                None => false,
            },
        };
        if joinable {
            self.rejoin = None;
            self.join_voice(&channel);
        }
    }

    /// Disconnect, while in voice or still joining.
    pub fn leave_voice(&mut self) {
        self.pending_join = None;
        self.voice.leave();
        if let Some(sound) = self.voice.take_sound() {
            sound.play(self.voice.preferences.master_percent);
        }
        self.queued.push(Update::Voice);
    }

    /// Whether the call's channel (in the open space) denies you Speak.
    pub fn speech_denied(&self) -> bool {
        self.call_denied(permissions::SPEAK)
    }

    /// Whether the call's channel (in the open space) lacks the channel bit
    /// `flag` for you; a DM's call has every bit.
    fn call_denied(&self, flag: u64) -> bool {
        let Some(channel) = self.voice.state.active_channel() else {
            return false;
        };
        self.detail.as_ref().is_some_and(|d| {
            !d.space.demo
                && d.channels.iter().any(|c| c.id == channel)
                && !d.can_in(channel, self.account_id.as_deref(), flag)
        })
    }

    /// Share screen is offered: the call can share and its channel grants
    /// Share screen (STREAM), which the API checks at start and at every
    /// "Still sharing?".
    pub fn can_share_screen(&self) -> bool {
        self.voice.can_share() && !self.call_denied(permissions::STREAM)
    }

    /// Without Speak the microphone stays muted; true when it was muted.
    fn enforce_speak(&mut self) -> bool {
        if self.speech_denied()
            && !self.voice.state.audio.muted
            && matches!(self.voice.state.phase, Phase::Connected(_))
        {
            self.voice.command(VoiceOperation::Mute(true));
            return true;
        }
        false
    }

    pub fn toggle_mute(&mut self) {
        let muted = self.voice.state.audio.muted;
        if muted && self.speech_denied() {
            self.queued
                .push(Update::Warning(permissions::SPEAK_DENIED.into()));
            return;
        }
        self.voice.command(VoiceOperation::Mute(!muted));
        if let Some(sound) = self.voice.take_sound() {
            sound.play(self.voice.preferences.master_percent);
        }
        // An unmute that found no microphone says why; the call's card has
        // room only for its status.
        if muted && self.voice.state.audio.muted && self.voice.microphone_lost {
            self.queued.push(Update::Warning(
                caper_client::voice::MICROPHONE_DISCONNECTED_DETAIL.into(),
            ));
        }
        self.queued.push(Update::Voice);
    }

    pub fn toggle_deafen(&mut self) {
        let deafened = self.voice.state.audio.deafened;
        self.voice.command(VoiceOperation::Deafen(!deafened));
        if let Some(sound) = self.voice.take_sound() {
            sound.play(self.voice.preferences.master_percent);
        }
        self.queued.push(Update::Voice);
    }

    pub fn dismiss_voice_error(&mut self) {
        self.voice.error = None;
        self.queued.push(Update::Voice);
    }

    /// Your call as its card shows it, while one is under way.
    pub fn call_view(&self) -> Option<CallView> {
        let (Phase::Joining(call) | Phase::Connected(call) | Phase::Reconnecting(call)) =
            &self.voice.state.phase
        else {
            return None;
        };
        let names: Vec<&str> = self
            .voice
            .participants
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        let now = chrono::Utc::now().timestamp_millis().max(0) as u64;
        Some(CallView {
            status: match self.voice.state.phase {
                // Connected, but muted because its input went away.
                Phase::Connected(_) if self.voice.microphone_lost => {
                    Some(caper_client::voice::MICROPHONE_DISCONNECTED)
                }
                Phase::Connected(_) => None,
                Phase::Joining(_) => Some("Connecting\u{2026}"),
                _ => Some("Reconnecting\u{2026}"),
            },
            ring: self.voice.ring_status(std::time::Instant::now()),
            channel: caper_client::voice::Voice::call_title(call, self.voice.direct),
            space: call.space_name.clone(),
            names: caper_client::voice::room_names(&names),
            count: names.len(),
            timer: self
                .voice
                .session_started_at
                .filter(|_| matches!(self.voice.state.phase, Phase::Connected(_)))
                .map(|started| caper_client::voice::session_duration(started, now)),
            muted: self.voice.state.audio.muted,
            deafened: self.voice.state.audio.deafened,
            // A share already running keeps its Stop.
            share: (self.can_share_screen()
                || (self.voice.can_share() && self.voice.share.is_some()))
            .then_some(self.voice.share.is_some()),
            shares_full: self.voice.shares_full(),
            share_tooltip: self.voice.share_tooltip(),
            sharers: self
                .voice
                .sharers()
                .iter()
                .map(|p| {
                    (
                        p.id.clone(),
                        p.name.clone(),
                        p.id == self.voice.self_id,
                        self.voice.watching.contains(&p.id),
                    )
                })
                .collect(),
            share_notice: self.voice.share_notice.clone(),
            own_share: self
                .voice
                .share
                .as_ref()
                .map(|share| (share.title.clone(), share.audio)),
            share_check: self
                .voice
                .share
                .as_ref()
                .and_then(|share| share.check_deadline)
                .map(|deadline| {
                    deadline
                        .saturating_duration_since(std::time::Instant::now())
                        .as_secs_f64()
                        .ceil() as u64
                }),
        })
    }

    /// Reads the call's reports (egui's `receive`). Returns `(voice_changed, speaking_changed)`.
    fn receive_voice(&mut self) -> (bool, bool) {
        let input = self.voice.preferences.input.clone();
        let prev_speaking_rev = self.voice.speaking_revision();
        self.voice.receive();
        let speaking_changed = self.voice.speaking_revision() != prev_speaking_rev;
        if let Some(sound) = self.voice.take_sound() {
            sound.play(self.voice.preferences.master_percent);
        }
        // A choice forgotten because its device is gone stays forgotten.
        if self.voice.preferences.input != input {
            crate::settings::audio::save_preferences(&self.voice.preferences);
        }
        if self
            .pending_join
            .as_ref()
            .is_some_and(|(_, generation, _)| *generation != self.voice.state.generation)
        {
            self.pending_join = None;
        }
        // And what the Audio test shows.
        let seen = Some(VoiceSeen::of(self));
        if seen == self.voice_seen {
            return (false, speaking_changed);
        }
        self.voice_seen = seen;
        (true, speaking_changed)
    }

    /// What the inbox card shows (egui's `activity_dialog` rows).
    pub fn inbox_snapshot(&self) -> crate::settings::InboxSnap {
        let a = &self.activity;
        let now = chrono::Utc::now();
        crate::settings::InboxSnap {
            filter: caper_client::activity::Filter::ALL
                .iter()
                .position(|f| *f == a.filter)
                .unwrap_or(0),
            unread_only: a.unread_only,
            unread_count: a.unread_count,
            // One row per group of neighbouring notifications, shown as
            // its newest.
            rows: a
                .visible_groups()
                .iter()
                .map(|group| (group, group.newest()))
                .map(|(group, item)| crate::settings::InboxRow {
                    actor: group.names(),
                    mark: group.mark_label(),
                    unread: item.unread,
                    time: caper_client::feedback::relative_time(&item.created_at, now),
                    description: group.summary(),
                    body: item.body.clone(),
                    place: item.place(),
                    answerable: self.activity_writable(item),
                })
                .collect(),
            loading: a.loading,
            placeholder: a.placeholder(),
            empty_detail: a.empty_detail(),
            stale: a.stale,
            error: a.error.clone(),
            more: a.cursor.is_some(),
            retry: !a.loading && a.reads.is_empty(),
        }
    }

    /// Reads the unread state, as the snapshot of `visit` when given.
    fn load_unread(&mut self, visit: Option<u64>) {
        self.unread_due = None;
        self.unread_skipped = false;
        self.check_klipy();
        self.load_directs();
        let Some(token) = self.token.clone() else {
            return;
        };
        self.unread_revision += 1;
        self.worker.send(Command::LoadUnread {
            epoch: 0,
            revision: self.unread_revision,
            visit,
            token,
        });
    }

    /// The shown message the "New messages" divider goes above: the first
    /// unread one from someone else, once the history reaches back to the
    /// boundary, and not in a View original window.
    fn unread_row(&self) -> Option<String> {
        if let Some((channel, None, id)) = &self.marked
            && self.channel.as_ref() == Some(channel)
        {
            return Some(id.clone());
        }
        let (read, last, _) = self.unread?;
        if self.window.is_some() {
            return None;
        }
        let first = self.timeline.messages().next()?;
        if self.has_more && !core::sequence(&first.seq).is_ok_and(|s| s <= read.saturating_add(1)) {
            return None;
        }
        self.timeline
            .messages()
            .find(|m| {
                self.in_channel(m)
                    && core::sequence(&m.seq).is_ok_and(|s| s > read && s <= last)
                    && self.me.as_deref() != Some(m.author.id.as_str())
                    && !caper_client::joins::is_join(m)
            })
            .map(|m| m.id.clone())
    }

    /// Marks the open channel read up to its newest message while you see
    /// it: not before the visit's unread range loaded, nor in the past.
    fn mark_read(&mut self) {
        if !self.foreground
            || self.unread_pending
            || self.window.is_some()
            || self.feedback_visit.is_some()
            || self
                .marked
                .as_ref()
                .is_some_and(|(c, root, _)| root.is_none() && self.channel.as_ref() == Some(c))
        {
            return;
        }
        let (Some(channel), Some(token)) = (self.channel.clone(), self.token.clone()) else {
            return;
        };
        let seq = self.timeline.cursor();
        if self.direct.as_ref() == Some(&channel) {
            // A DM's cursor: never backwards, and a request is not read by
            // looking at it.
            let Some(d) = self.directs.iter_mut().find(|d| d.id == channel) else {
                return;
            };
            if d.status == core::DirectStatus::Incoming
                || core::sequence(&d.read_seq).unwrap_or(0) >= core::sequence(&seq).unwrap_or(0)
            {
                return;
            }
            d.read_seq.clone_from(&seq);
            self.queued.push(Update::Badges);
            self.worker.send(Command::ReadDirect {
                token,
                id: channel,
                seq,
            });
            return;
        }
        let Some(space) = self.space.clone() else {
            return;
        };
        let read = self
            .reads
            .get(&channel)
            .and_then(|r| core::sequence(r).ok());
        if core::sequence(&seq).unwrap_or(0) <= read.unwrap_or(0) {
            return;
        }
        self.worker.send(Command::ReadChannel {
            epoch: 0,
            token,
            space,
            channel,
            seq,
        });
    }

    /// Handles the worker's pending events; returns what the UI must show.
    pub fn drain(&mut self) -> Vec<Update> {
        if let Ok(mut r) = self.host.requests.lock() {
            r.draining = true;
        }
        // A notification's unread change, once its second has passed (the
        // window's timer rounds to whole milliseconds).
        if self
            .unread_due
            .is_some_and(|due| due <= Instant::now() + Duration::from_millis(15))
        {
            self.refresh_unread();
        }
        if !self.background
            && self
                .membership_at
                .is_some_and(|at| at.elapsed() + Duration::from_millis(50) >= MEMBERSHIP_EVERY)
        {
            self.refresh_membership();
        }
        let (voice, voice_speaking) = self.receive_voice();
        let events: Vec<Event> = self.worker.events.try_iter().collect();
        let mut out = std::mem::take(&mut self.queued);
        if voice {
            out.push(Update::Voice);
        } else if voice_speaking {
            out.push(Update::VoiceSpeaking);
        }
        for event in events {
            self.handle(event, &mut out);
        }
        if self.enforce_speak() {
            out.push(Update::Voice);
        }
        self.poll_voice_activity(&mut out);
        self.request_link_cards();
        self.retry_due_unconfirmed();
        self.check_ring(&mut out);
        self.rejoin_call();
        if let Ok(mut r) = self.host.requests.lock() {
            r.draining = false;
        }
        out
    }

    /// DM `id`'s call, when it can hold one (`calls::callable`).
    fn direct_target(&self, id: &str) -> Option<CallContext> {
        self.token.as_ref()?;
        let direct = self.directs.iter().find(|d| d.id == id)?;
        caper_client::calls::callable(direct, self.account_id.as_deref(), |peer| {
            self.is_blocked(peer)
        })
        .then(|| caper_client::calls::context(direct))
    }

    /// The open DM's Call: what it offers, how many others are in its
    /// call, and who it calls; None where the DM can't hold a call.
    pub fn direct_call(&self) -> Option<(VoiceAction, usize, String)> {
        let id = self.direct.as_deref()?;
        let context = self.direct_target(id)?;
        let others = self.rosters.get(id).map_or(0, |(people, _)| people.len());
        Some((self.voice_action(id), others, context.channel_name))
    }

    /// The open DM's Call clicked: join its call.
    pub fn call_direct(&mut self) {
        if let Some(id) = self.direct.clone() {
            self.join_voice(&id);
        }
    }

    /// Accept on an incoming call: open its DM and join its call (once
    /// the DM list has it).
    pub fn accept_call(&mut self) {
        let Some(ring) = self.ring.take() else {
            return;
        };
        caper_client::voice::VoiceSound::stop_ringtone();
        self.open_direct(ring.conversation.clone());
        self.call_answer = Some(ring.conversation);
        self.load_directs();
        self.queued.push(Update::Notified);
        self.queued.push(Update::Voice);
    }

    /// Decline: the call card goes; nothing is sent.
    pub fn decline_call(&mut self) {
        if self.ring.take().is_some() {
            caper_client::voice::VoiceSound::stop_ringtone();
            self.queued.push(Update::Voice);
        }
    }

    /// Joins an accepted call once its DM is known, plays outgoing/incoming DM
    /// ring cues on schedule, and stops the ring after `calls::RING_FOR`, once
    /// you are in that call, or when the DM's call is seen empty.
    fn check_ring(&mut self, out: &mut Vec<Update>) {
        if let Some(id) = self
            .call_answer
            .clone()
            .filter(|id| self.direct_target(id).is_some())
        {
            self.call_answer = None;
            self.join_voice(&id);
            out.push(Update::Voice);
        }
        let now = Instant::now();
        if let Some(sound) = self.voice.poll_ring_sound(now) {
            let volume = if sound == caper_client::voice::VoiceSound::Ring {
                self.voice.preferences.master_percent * 3 / 4
            } else {
                self.voice.preferences.master_percent
            };
            sound.play(volume);
            if sound == caper_client::voice::VoiceSound::NoAnswer {
                out.push(Update::Voice);
            }
        }
        if let Some(wait) = self.voice.until_next_ring_sound(now) {
            self.host.wake_after(wait);
        }
        let active = self.voice.state.active_channel().map(str::to_owned);
        let Some(ring) = self.ring.as_mut() else {
            return;
        };
        let ended = self
            .rosters
            .get(&ring.conversation)
            .is_some_and(|(people, _)| people.is_empty());
        match ring.remaining(now) {
            Some(left) if self.token.is_some() && ring.wanted(active.as_deref()) && !ended => {
                if ring.take_ring_sound(now) {
                    caper_client::voice::VoiceSound::Ringtone
                        .play(self.voice.preferences.master_percent);
                }
                let wake = ring
                    .until_next_sound(now)
                    .map_or(left, |wait| left.min(wait));
                self.host.wake_after(wake);
            }
            _ => {
                self.ring = None;
                caper_client::voice::VoiceSound::stop_ringtone();
                out.push(Update::Voice);
            }
        }
    }

    fn handle(&mut self, event: Event, out: &mut Vec<Update>) {
        let lands = matches!(&event, Event::NavigationPrepared { generation, navigation, .. }
            if *generation == self.generation && *navigation == self.navigation);
        self.handle_event(event, out);
        // The card that opened this DM leaves as the DM arrives (or fails to).
        if lands
            && let Some((person, clear)) = self.profile_handoff.take()
            && self.card.as_ref().is_some_and(|c| c.person == person)
        {
            self.card = None;
            out.push(Update::Profile(Some((person, clear))));
        }
    }

    fn handle_event(&mut self, event: Event, out: &mut Vec<Update>) {
        let current = self.generation;
        match event {
            Event::WhatsNew(result) => {
                self.highlights.finish(&result);
                self.whats_new.finish(result);
                self.save_highlights_read();
                out.push(Update::Settings);
            }
            Event::Restored { generation, result } if generation == current => match result {
                Ok(Some((token, account, spaces))) => self.open(token, account, spaces, out),
                Ok(None) => out.push(Update::SignedOut(None)),
                Err(e) => out.push(Update::SignedOut(Some(e))),
            },
            Event::CodeRequested { generation, result } if generation == current => {
                out.push(Update::CodeRequested(result));
            }
            Event::Verified {
                generation,
                result,
                attempts_remaining,
            } if generation == current => match result {
                Ok((token, account, spaces)) => {
                    out.push(Update::SignedIn);
                    self.worker.send(Command::PersistCredential {
                        generation: current,
                        token: token.clone(),
                    });
                    self.open(token, account, spaces, out);
                }
                Err(e) => out.push(Update::VerifyFailed(e, attempts_remaining)),
            },
            Event::Credential {
                generation,
                result: Err(e),
            } if generation == current => {
                out.push(Update::Failed(format!(
                    "Couldn\u{2019}t keep you signed in: {e}"
                )));
            }
            Event::NavigationPrepared {
                generation,
                navigation,
                result,
            } if generation == current && navigation == self.navigation => match result {
                Ok(prepared) => {
                    self.pending_space = None;
                    // A DM has no space of its own: the open space's
                    // channels stay beside it, as in egui.
                    let direct = prepared.detail.is_none();
                    let detail = prepared.detail.or_else(|| self.detail.clone());
                    let Some((history, session)) = prepared.conversation else {
                        let Some(detail) = detail.filter(|_| !direct) else {
                            out.push(Update::Failed("No joined channel in this space.".into()));
                            return;
                        };
                        // A space with no joined channels still opens, so the
                        // member can browse channels or accept an invitation.
                        self.discard_voice_sends();
                        self.release_parked();
                        self.generation += 1;
                        self.media_watched = None;
                        self.media_epoch += 1;
                        self.rosters.clear();
                        self.worker.send(Command::StopGateway);
                        self.feedback_visit = None;
                        self.reactions.clear();
                        self.mutations = core::MessageMutations::default();
                        self.pending_pins.clear();
                        self.has_more = false;
                        self.loading_older = false;
                        self.older_error = None;
                        self.thread = None;
                        self.thread_request += 1;
                        self.thread_cache.clear();
                        self.thread_prefetch.clear();
                        self.thread_subscriptions.clear();
                        self.thread_subscription_prefetch.clear();
                        self.thread_only.clear();
                        self.window = None;
                        self.context_loading = false;
                        self.reactors.clear();
                        self.typing.clear();
                        out.push(Update::Typing);
                        self.chat_token = None;
                        *self.timeline_mut() = core::Timeline::default();
                        self.rosters.clear();
                        self.visit_channel = None;
                        self.unread = None;
                        self.unread_pending = false;
                        self.prefetch = None;
                        self.detail = Some(detail.clone());
                        self.space = Some(detail.space.id.clone());
                        self.channel = None;
                        self.direct = None;
                        self.direct_name.clear();
                        let spaces = self.spaces.as_ref().map_or_else(
                            || core::Spaces {
                                spaces: Vec::new(),
                                invitations: Vec::new(),
                                limits: None,
                            },
                            Clone::clone,
                        );
                        let (conversation, ids) = conversation(
                            &spaces,
                            Some(&detail),
                            None,
                            &[],
                            self.me.as_deref(),
                            false,
                            None,
                            None,
                            &self.extra_members(),
                            &self.hidden_channels(Some(&detail)),
                        );
                        out.push(Update::Loaded(Box::new((conversation, ids))));
                        if let Some((_, channel)) =
                            self.invite_focus.take().filter(|(n, _)| *n == navigation)
                        {
                            match detail
                                .channel_invitations
                                .iter()
                                .find(|i| i.channel.id == channel)
                            {
                                Some(i) => {
                                    out.push(Update::Invitation(Invitation::Channel(i.clone())))
                                }
                                None => out.push(Update::Warning(
                                    "This invitation is no longer available.".into(),
                                )),
                            }
                        }
                        return;
                    };
                    // Events still in flight for the previous conversation
                    // (its gateway, sends) carry the old generation and drop.
                    self.discard_voice_sends();
                    self.release_parked();
                    self.generation += 1;
                    let current = self.generation;
                    self.feedback_visit = self
                        .report_target
                        .take()
                        .filter(|(n, target)| {
                            *n == navigation && target.channel == history.channel.id
                        })
                        .map(|(_, target)| {
                            caper_client::feedback::Visit::new(
                                caper_client::feedback::VisitRequest {
                                    target,
                                    origin: caper_client::feedback::Origin::Inbox,
                                },
                                &history,
                            )
                        });
                    self.reactions.clear();
                    self.mutations = core::MessageMutations::default();
                    self.pending_pins.clear();
                    self.has_more = history.has_more;
                    self.loading_older = false;
                    self.older_error = None;
                    self.thread = None;
                    self.thread_request += 1;
                    self.thread_cache.clear();
                    self.thread_unread.clear();
                    self.thread_unread_busy = false;
                    self.thread_unread_dirty = !direct;
                    self.thread_prefetch.clear();
                    self.thread_subscriptions.clear();
                    self.thread_subscription_prefetch.clear();
                    self.thread_only.clear();
                    self.window = None;
                    self.context_loading = false;
                    self.reactors.clear();
                    self.typing.clear();
                    out.push(Update::Typing);
                    self.detail = detail.clone();
                    let mut timeline = core::Timeline::default();
                    // The history's pinned messages seed Pins, as in egui.
                    if timeline
                        .reset(history.messages, &history.cursor)
                        .and_then(|()| timeline.reset_pins(history.pinned_messages))
                        .is_err()
                    {
                        out.push(Update::Failed(
                            "Couldn\u{2019}t load messages. Try again.".into(),
                        ));
                        return;
                    }
                    match session {
                        Ok(s) => {
                            self.chat_token = Some(s.token);
                            self.me = Some(s.author.id.clone());
                            self.author = Some(s.author);
                        }
                        Err(e) => {
                            self.chat_token = None;
                            self.me = None;
                            self.author = None;
                            out.push(Update::Failed(e));
                        }
                    }
                    let channel = history.channel.id.clone();
                    self.channel = Some(channel.clone());
                    self.space = detail.as_ref().map(|d| d.space.id.clone());
                    if !direct
                        && let Some(d) = &detail
                        && d.channels
                            .iter()
                            .find(|c| c.id == channel)
                            .is_none_or(|c| c.joined)
                    {
                        self.last_channel
                            .insert(d.space.id.clone(), channel.clone());
                        self.save_landing(&d.space.id, &channel);
                    }
                    self.direct = direct.then(|| channel.clone());
                    self.direct_name.clone_from(&history.channel.name);
                    let messages: Vec<core::Message> = timeline.messages().cloned().collect();
                    let cursor = timeline.cursor();
                    *self.timeline_mut() = timeline;
                    if self.visit_channel.as_ref() != self.channel.as_ref() {
                        self.begin_visit();
                    }
                    let unread = self.unread_row();
                    let spaces = self.spaces.as_ref().map_or_else(
                        || core::Spaces {
                            spaces: Vec::new(),
                            invitations: Vec::new(),
                            limits: None,
                        },
                        Clone::clone,
                    );
                    let (mut conversation, ids) = conversation(
                        &spaces,
                        detail.as_ref(),
                        Some(&channel),
                        &messages,
                        self.me.as_deref(),
                        false,
                        unread.as_deref(),
                        self.direct_head(),
                        &self.extra_members(),
                        &self.hidden_channels(detail.as_ref()),
                    );
                    self.decorate_conversation(&mut conversation);
                    self.sync_thread_unread();
                    // Whether each joined channel's voice can be joined,
                    // once per account (egui's `refresh_media_status`).
                    if !direct && let (Some(token), Some(detail)) = (self.token.clone(), &detail) {
                        for c in detail.channels.iter().filter(|c| c.joined) {
                            if self.status_asked.insert(c.id.clone()) {
                                self.worker.send(Command::MediaStatus {
                                    generation: self.account_epoch,
                                    root: c.id.clone(),
                                    token: Some(token.clone()),
                                    channel: Some(c.id.clone()),
                                });
                            }
                        }
                    }
                    // The space's joined channels' voice rosters, as egui
                    // watches them; none in a request or a blocked DM.
                    let quiet = direct
                        && self.directs.iter().any(|d| {
                            d.id == channel
                                && (d.status == core::DirectStatus::Incoming
                                    || d.blocked
                                    || d.peer_id().is_some_and(|id| self.is_blocked(id)))
                        });
                    // The open DM's call first, when it can hold one.
                    let call = (direct && self.direct_target(&channel).is_some()).then(|| {
                        gateway::MediaChannel {
                            id: channel.clone(),
                            demo: false,
                        }
                    });
                    let channels: Vec<gateway::MediaChannel> = call
                        .into_iter()
                        .chain(
                            detail
                                .iter()
                                .flat_map(|d| d.channels.iter().map(move |c| (d, c)))
                                .filter(|(_, c)| c.joined && !quiet)
                                .map(|(d, c)| gateway::MediaChannel {
                                    id: c.id.clone(),
                                    demo: d.space.demo,
                                }),
                        )
                        .take(gateway::MAX_MEDIA_CHANNELS)
                        .collect();
                    // Keep the media epoch and rosters intact across same-space
                    // channel switches so `worker.rs` reuses the open WebSocket
                    // via `switch_channel` instead of reconnecting from scratch.
                    if self.media_watched.as_ref() != Some(&channels) {
                        self.media_epoch += 1;
                        self.rosters.clear();
                        self.media_watched = Some(channels.clone());
                    }
                    let media = gateway::MediaWatch {
                        epoch: self.media_epoch,
                        channels,
                    };
                    out.push(Update::Loaded(Box::new((conversation, ids))));
                    if let Some((_, channel)) =
                        self.invite_focus.take().filter(|(n, _)| *n == navigation)
                    {
                        match detail
                            .iter()
                            .flat_map(|d| &d.channel_invitations)
                            .find(|i| i.channel.id == channel)
                        {
                            Some(i) => out.push(Update::Invitation(Invitation::Channel(i.clone()))),
                            None => out.push(Update::Warning(
                                "This invitation is no longer available.".into(),
                            )),
                        }
                    }
                    if let Some((_, message, thread)) =
                        self.focus.take().filter(|(n, ..)| *n == navigation)
                    {
                        self.focus_target(&message, thread.as_deref(), out);
                    }
                    self.mark_read();
                    self.worker.send(Command::Connect {
                        generation: current,
                        token: self.token.clone(),
                        channel,
                        cursor,
                        presence: detail.filter(|_| !direct).map(|d| (d.space.id, Vec::new())),
                        media,
                    });
                }
                Err(e) => {
                    self.pending_space = None;
                    out.push(Update::Failed(e.message));
                }
            },
            Event::OlderLoaded {
                generation,
                request,
                channel,
                result,
            } if generation == current
                && request == self.navigation
                && self.channel.as_deref() == Some(channel.as_str()) =>
            {
                self.loading_older = false;
                match result {
                    Ok(page) => {
                        self.has_more = page.has_more;
                        for m in &page.messages {
                            self.thread_only.remove(&m.id);
                        }
                        // The window reaches back over the new page.
                        if let (Some((start, _)), Some(first)) =
                            (&mut self.window, page.messages.first())
                        {
                            *start = core::sequence(&first.seq).unwrap_or(*start).min(*start);
                        }
                        if self.timeline_mut().prepend(page.messages).is_err() {
                            return self.reload();
                        }
                        match self.rebuilt() {
                            Some(rebuilt) => out.push(Update::Older(Box::new(rebuilt))),
                            None => out.push(Update::OlderState),
                        }
                    }
                    Err(e) if e.access_denied => self.reload(),
                    Err(e) => {
                        self.older_error = Some(e.message);
                        out.push(Update::OlderState);
                    }
                }
            }
            Event::ContextLoaded {
                generation,
                request,
                channel,
                root: None,
                anchor,
                newer,
                result,
            } if generation == current
                && request == self.navigation
                && self.channel.as_deref() == Some(channel.as_str()) =>
            {
                self.context_loading = false;
                let page = match result {
                    Ok(page)
                        if page
                            .messages
                            .iter()
                            .all(|m| m.channel_id == channel && m.is_channel_message())
                            && (newer || page.messages.iter().any(|m| m.id == anchor)) =>
                    {
                        page
                    }
                    Ok(_) => {
                        out.push(Update::Failed(
                            "Couldn\u{2019}t load messages. Try again.".into(),
                        ));
                        out.push(Update::OlderState);
                        return;
                    }
                    Err(e) if e.access_denied => return self.reload(),
                    Err(e) => {
                        out.push(Update::Failed(e.message));
                        out.push(Update::OlderState);
                        return;
                    }
                };
                let seq = |m: Option<&core::Message>| m.and_then(|m| core::sequence(&m.seq).ok());
                let end = seq(page.messages.last()).filter(|_| page.has_newer);
                let start = seq(page.messages.first());
                for m in &page.messages {
                    self.thread_only.remove(&m.id);
                }
                if self.timeline_mut().prepend(page.messages).is_err() {
                    return self.reload();
                }
                if newer {
                    if let Some((_, e)) = &mut self.window {
                        *e = end;
                    }
                } else {
                    self.window = Some((start.unwrap_or(0), end));
                    self.has_more = page.has_more;
                    self.older_error = None;
                }
                match self.rebuilt() {
                    Some(rebuilt) if newer => out.push(Update::Newer(Box::new(rebuilt))),
                    Some(rebuilt) => out.push(Update::Context(Box::new(rebuilt), anchor)),
                    None => out.push(Update::OlderState),
                }
            }
            Event::ThreadLoaded {
                generation,
                request,
                channel,
                root,
                result,
            } if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                let was_prefetch = self
                    .thread_prefetch
                    .get(&root)
                    .is_some_and(|&pending| pending == request);
                if was_prefetch {
                    self.thread_prefetch.remove(&root);
                }
                let is_open = self
                    .thread
                    .as_ref()
                    .is_some_and(|t| t.request == request && t.root == root);
                if is_open || was_prefetch {
                    match result {
                        Ok(page)
                            if page.root.id == root
                                && page.root.channel_id == channel
                                && page.root.thread_root_id.is_none()
                                && page.messages.iter().all(|m| {
                                    m.channel_id == channel
                                        && m.thread_root_id.as_deref() == Some(root.as_str())
                                }) =>
                        {
                            let before = page.messages.first().map(|m| m.seq.clone());
                            let rows: Vec<core::Message> =
                                std::iter::once(page.root).chain(page.messages).collect();
                            let loaded: HashSet<String> =
                                self.timeline.messages().map(|m| m.id.clone()).collect();
                            self.thread_only.extend(
                                rows.iter()
                                    .filter(|m| m.is_channel_message() && !loaded.contains(&m.id))
                                    .map(|m| m.id.clone()),
                            );
                            let merged = self.timeline_mut().prepend(rows);
                            if merged.is_ok() {
                                let cached_before = before.clone().or_else(|| {
                                    self.thread_cache
                                        .get(&root)
                                        .and_then(|(_, old)| old.clone())
                                });
                                if self.thread_cache.len() >= 24
                                    && !self.thread_cache.contains_key(&root)
                                {
                                    self.thread_cache.clear();
                                }
                                self.thread_cache
                                    .insert(root.clone(), (page.has_more, cached_before));
                            }
                            if is_open && let Some(t) = &mut self.thread {
                                t.loading = false;
                                t.has_more = page.has_more;
                                if t.focus.is_some()
                                    && t.retry_older
                                    && t.has_more
                                    && before.as_ref().is_none_or(|next| {
                                        t.before.as_ref().is_none_or(|old| {
                                            core::sequence(next).unwrap_or(0)
                                                >= core::sequence(old).unwrap_or(0)
                                        })
                                    })
                                {
                                    t.error = Some(
                                        "This thread could not load earlier replies. Try again."
                                            .into(),
                                    );
                                }
                                t.before = before.or(t.before.take());
                                if let Err(e) = merged {
                                    t.error = Some(e);
                                }
                            }
                            if is_open {
                                self.sync_thread_unread();
                            }
                        }
                        Ok(_) if is_open => {
                            if let Some(t) = &mut self.thread {
                                t.loading = false;
                                t.error = Some("This thread could not be loaded.".into());
                            }
                        }
                        Err(e) if is_open && e.access_denied => {
                            self.thread = None;
                            out.push(Update::Failed(e.message));
                        }
                        Err(e) if is_open => {
                            if let Some(t) = &mut self.thread {
                                t.loading = false;
                                t.error = Some(e.message);
                            }
                        }
                        Ok(_) | Err(_) => {}
                    }
                    if is_open {
                        self.advance_thread_focus();
                        out.append(&mut self.queued);
                        out.push(Update::Thread);
                    }
                }
            }
            Event::Sent {
                generation,
                client_id,
                result,
                ..
            } if generation == current => {
                if let Some(index) = self.drafts.iter().position(|d| {
                    d.auto_send
                        .as_ref()
                        .is_some_and(|s| s.client_id == client_id)
                }) {
                    match &result {
                        Ok(_) => {
                            self.drafts.remove(index);
                        }
                        Err(failure) => {
                            let d = &mut self.drafts[index];
                            d.auto_send.as_mut().unwrap().sending = false;
                            if failure.status == Some(409)
                                && failure.code.as_deref() == Some("attachment_unavailable")
                            {
                                // A definitive reservation rejection: Retry may upload
                                // again, unlike an uncertain transport failure.
                                d.upload.upload_expired = true;
                                d.auto_send.as_mut().unwrap().attempted = false;
                            }
                            d.upload.error = Some(failure.message.clone());
                        }
                    }
                    out.push(Update::Drafts);
                }
                let unknown = result.as_ref().is_err_and(|f| !f.rejected());
                let shown = !unknown && self.sending.borrow_mut().remove(&client_id);
                let removed = {
                    let mut outgoing = self.outgoing.borrow_mut();
                    match outgoing.get_mut(&client_id) {
                        Some(entry) if unknown => {
                            entry.unconfirmed = true;
                            if let Some(&delay_ms) =
                                caper_client::edits::SEND_RETRY_DELAYS_MS.get(entry.retry_attempts)
                            {
                                let delay = Duration::from_millis(delay_ms);
                                entry.retry_at = Some(Instant::now() + delay);
                                self.host.wake_after(delay);
                            } else {
                                entry.retry_at = None;
                            }
                            None
                        }
                        _ => outgoing.remove(&client_id),
                    }
                };
                match result {
                    Err(f) if unknown && self.outgoing.borrow().contains_key(&client_id) => {
                        out.push(Update::Failed(format!("{} {RESEND_NOTE}", f.message)));
                    }
                    Ok(m) => {
                        out.push(Update::SendConfirmed);
                        // Best effort, once KLIPY's GIF is really sent.
                        if let Some(share) = self.shares.remove(&client_id) {
                            share.send();
                        }
                        if self.timeline_mut().merge_sent(m.clone()).is_err() {
                            self.reload();
                        }
                        let thread = m
                            .thread_root_id
                            .as_deref()
                            .is_some_and(|r| self.in_thread(r));
                        if m.is_channel_message() && self.has_newer() {
                            // As in egui: your message shows at the latest history.
                            self.reload();
                        } else if self.in_channel(&m) {
                            out.push(Update::Message(Box::new(m)));
                        }
                        if thread {
                            out.push(Update::Thread);
                        }
                    }
                    Err(f) => {
                        self.shares.remove(&client_id);
                        if shown && let Some(history) = self.rebuilt() {
                            out.push(Update::Unsent(Box::new(history)));
                        }
                        if let Some(entry) = removed
                            && !entry.outgoing.text.is_empty()
                            && self.channel.as_deref() == Some(entry.outgoing.channel.as_str())
                        {
                            out.push(Update::RestoreDraft {
                                text: entry.outgoing.text,
                                thread: entry.outgoing.thread_root_id,
                            });
                        }
                        out.push(Update::Failed(f.message));
                    }
                }
            }
            Event::Gateway(gateway::GatewayEvent::Message {
                generation,
                channel,
                message,
            }) if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                let id = message.id.clone();
                if self
                    .author
                    .as_ref()
                    .is_some_and(|me| me.id == message.author.id)
                    && self
                        .outgoing
                        .borrow_mut()
                        .remove(&message.client_message_id)
                        .is_some()
                {
                    self.sending.borrow_mut().remove(&message.client_message_id);
                    if let Some(share) = self.shares.remove(&message.client_message_id) {
                        share.send();
                    }
                    out.push(Update::SendConfirmed);
                }
                if self.typing.sent_message(&message.author.id) {
                    out.push(Update::Typing);
                }
                let old = self.seq();
                let is_thread_reply = message.thread_root_id.is_some();
                let applied = self.timeline_mut().apply(*message);
                self.publish(old, applied, &id, out);
                self.mark_read();
                if is_thread_reply {
                    self.thread_unread_dirty = true;
                    self.sync_thread_unread();
                }
            }
            Event::Gateway(gateway::GatewayEvent::Typing {
                generation,
                channel,
                author,
                typing,
                revision,
                status,
            }) if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                // Yours never shows, nor anyone's you blocked, as on web.
                if self.me.as_deref() != Some(author.id.as_str())
                    && !self.is_blocked(&author.id)
                    && self.typing.update(
                        &author.id,
                        &author.name,
                        typing,
                        core::sequence(&revision).unwrap_or(0),
                        status,
                        Instant::now(),
                    )
                {
                    out.push(Update::Typing);
                }
            }
            Event::UnreadLoaded {
                epoch,
                revision,
                visit,
                result,
            } if epoch == self.account_epoch => {
                // The visit's snapshot, taken as the channel opened, so the
                // divider marks what was new then even as reads move on. A
                // prefetched one waits for its history.
                let ranges = || -> HashMap<String, (u64, u64, u64)> {
                    let Ok(unread) = &result else {
                        return HashMap::new();
                    };
                    unread
                        .spaces
                        .iter()
                        .flat_map(|space| &space.channels)
                        .filter_map(|c| {
                            let read = core::sequence(c.read_seq.as_deref()?).ok()?;
                            let last = core::sequence(&c.last_seq).ok()?;
                            let count = c.unread_count.unwrap_or(0);
                            (read < last).then(|| (c.id.clone(), (read, last, count)))
                        })
                        .collect()
                };
                if let Some((_, id, stored @ None)) = &mut self.prefetch
                    && visit == Some(*id)
                {
                    *stored = Some(ranges());
                } else if visit.is_some_and(|v| v == self.visit) && self.unread_pending {
                    self.apply_visit(&ranges());
                    if let Some(id) = self.unread_row() {
                        out.push(Update::Unread(id));
                    }
                    self.mark_read();
                }
                // Any snapshot a later read has not made stale feeds the
                // rail and sidebar badges.
                if revision == self.unread_revision
                    && let Ok(unread) = result
                {
                    // Most 15 s answers repeat what is shown: nothing redraws.
                    let changed = unread.feedback_waiting != self.feedback_waiting
                        || unread.spaces != self.unread_spaces
                        || unread
                            .badge_count
                            .is_some_and(|count| count != self.activity.unread_count());
                    self.feedback_waiting = unread.feedback_waiting;
                    self.unread_spaces = unread.spaces;
                    // A closed inbox loads ahead when its count changes, so
                    // it opens on these notifications.
                    if let Some(count) = unread.badge_count
                        && self.activity.count_changed(count)
                    {
                        self.load_activity(false, true);
                    }
                    if changed {
                        out.extend([Update::Badges, Update::Inbox]);
                    }
                }
            }
            Event::Reactors {
                generation,
                channel,
                message,
                revision,
                result,
            } if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                if let Some(cached) = self.reactors.get_mut(&message) {
                    cached.loaded(&message, &revision, result);
                }
                out.push(Update::Reactors);
            }
            Event::MarkedUnread {
                epoch,
                target,
                result,
            } if epoch == self.account_epoch => match result {
                Ok(()) => {
                    // Unread counts, the inbox and the badge follow the server.
                    match &target {
                        caper_client::api::UnreadTarget::Channel { channel, .. } => {
                            self.reads.remove(channel);
                        }
                        caper_client::api::UnreadTarget::Direct { conversation } => {
                            // Clear our cached read position before `refresh_membership()`
                            // returns so `set_directs` does not clamp the server's newly
                            // lowered `read_seq` back up to the old value.
                            if let Some(d) = self.directs.iter_mut().find(|d| d.id == *conversation)
                            {
                                d.read_seq = "0".into();
                            }
                        }
                        caper_client::api::UnreadTarget::Thread { .. } => {}
                    }
                    self.refresh_unread();
                    if matches!(target, caper_client::api::UnreadTarget::Direct { .. }) {
                        self.refresh_membership();
                    }
                    out.push(Update::Badges);
                }
                Err(_) => {
                    self.marked = None;
                    out.push(Update::Warning(
                        "Couldn\u{2019}t mark unread. Try again.".into(),
                    ));
                }
            },
            Event::MessageLinkResolved {
                epoch,
                message,
                open: false,
                result,
                ..
            } if epoch == self.account_epoch => {
                let changed = LINK_CARDS.with(|cards| {
                    cards
                        .borrow_mut()
                        .resolved(&message, result.map(|source| source.map(|source| *source)))
                });
                // Rows quoting it rebuild with their card.
                if changed {
                    let mut thread = false;
                    for m in self
                        .timeline
                        .messages()
                        .filter(|m| !m.is_deleted() && m.content.text.contains(message.as_str()))
                    {
                        thread |= self.in_thread(&m.id);
                        if self.in_channel(m) {
                            out.push(Update::Message(Box::new(self.shown(m))));
                        }
                    }
                    if thread {
                        out.push(Update::Thread);
                    }
                }
            }
            Event::MessageLinkResolved { epoch, result, .. } if epoch == self.account_epoch => {
                match result {
                    Ok(Some(source)) if source.message.is_deleted() => {
                        out.push(Update::Warning("That message was deleted.".into()));
                    }
                    Ok(Some(source)) => {
                        let source = *source;
                        let id = source.message.id.clone();
                        let thread = source.message.thread_root_id.clone();
                        if self.channel.as_deref() == Some(source.message.channel_id.as_str()) {
                            self.focus_target(&id, thread.as_deref(), out);
                        } else {
                            self.navigate(source.space_id, Some(source.message.channel_id));
                            self.focus = Some((self.navigation, id, thread));
                        }
                    }
                    Ok(None) => out.push(Update::Warning(
                        "You can\u{2019}t view that message.".into(),
                    )),
                    Err(_) => out.push(Update::Warning(
                        "Couldn\u{2019}t open that message. Try again.".into(),
                    )),
                }
            }
            Event::ChannelRead {
                space,
                channel,
                seq,
                result: Ok(()),
                ..
            } => {
                // As in egui: a refresh already in flight predates the read.
                self.unread_revision += 1;
                let n = core::sequence(&seq).unwrap_or(0);
                for entry in &mut self.unread_spaces {
                    if entry.id == space {
                        entry.channels.retain(|c| {
                            c.id != channel || core::sequence(&c.last_seq).unwrap_or(0) > n
                        });
                    }
                }
                self.unread_spaces
                    .retain(|entry| !entry.channels.is_empty());
                out.push(Update::Badges);
                let read = self.reads.entry(channel).or_insert_with(|| "0".into());
                if n > core::sequence(read).unwrap_or(0) {
                    *read = seq;
                }
            }
            Event::SpaceRead {
                epoch,
                space,
                result: Ok(channels),
            } if epoch == self.account_epoch => {
                self.unread_revision += 1;
                self.unread_spaces.retain(|entry| entry.id != space);
                for (channel, seq) in channels {
                    let n = core::sequence(&seq).unwrap_or(0);
                    let read = self.reads.entry(channel).or_insert_with(|| "0".into());
                    if n > core::sequence(read).unwrap_or(0) {
                        *read = seq;
                    }
                }
                out.push(Update::Badges);
            }
            Event::ThreadSubscription {
                generation,
                channel,
                root,
                result,
            } if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                self.thread_subscription_prefetch.remove(&root);
                if let Ok(sub) = &result {
                    if self.thread_subscriptions.len() >= 64
                        && !self.thread_subscriptions.contains_key(&root)
                    {
                        self.thread_subscriptions.clear();
                    }
                    self.thread_subscriptions.insert(root.clone(), sub.clone());
                }
                if let Some(t) = self.thread.as_mut().filter(|t| t.root == root) {
                    t.subscription_saving = false;
                    if let Ok(sub) = result {
                        t.subscription = Some(sub);
                    }
                    out.push(Update::Thread);
                }
            }
            Event::Reacted {
                generation,
                channel,
                message,
                emoji,
                active,
                result,
            } if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                match self
                    .reactions
                    .reacted(&channel, &message, &emoji, active, result)
                {
                    Reacted::Acknowledged(update) => {
                        if self.timeline_mut().merge_reaction_ack(update).is_err() {
                            self.reload();
                        }
                        self.send_next_reaction(&message);
                    }
                    Reacted::Reload => self.reload(),
                    Reacted::ClearChannel(error) => {
                        out.push(Update::Failed(error));
                        self.reload();
                    }
                    Reacted::Failed => self.send_next_reaction(&message),
                }
                self.republish(&message);
                out.append(&mut self.queued);
            }
            Event::EditSnapshot {
                generation,
                request,
                channel,
                message,
                reloaded,
                result,
            } if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                self.mutations.edits.remove(&message);
                if let Ok(snapshot) = &result
                    && self
                        .timeline_mut()
                        .merge_edit_ack((**snapshot).clone())
                        .is_err()
                {
                    self.reload();
                }
                self.republish(&message);
                out.append(&mut self.queued);
                out.push(Update::Edited {
                    request,
                    reloaded,
                    result,
                });
            }
            Event::Deleted {
                generation,
                request,
                channel,
                message,
                result,
            } if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                if let Ok(tombstone) = &result
                    && self
                        .timeline_mut()
                        .merge_edit_ack((**tombstone).clone())
                        .is_err()
                {
                    self.reload();
                }
                self.republish(&message);
                out.append(&mut self.queued);
                out.push(Update::Deleted(request, result.err()));
            }
            Event::MessageVersions {
                generation,
                request,
                channel,
                message,
                result,
            } if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                out.push(Update::Versions {
                    request,
                    message,
                    result,
                });
            }
            Event::Pinned {
                generation,
                channel,
                message,
                result,
                ..
            } if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                self.pending_pins.remove(&message);
                self.mutations.pins.remove(&message);
                match result {
                    Ok(update) if update.channel_id == channel && update.message.id == message => {
                        if self.timeline_mut().merge_pin_ack(update).is_err() {
                            self.reload();
                        }
                    }
                    Ok(_) => self.reload(),
                    Err(error) => {
                        out.push(Update::Failed(error.message));
                        if matches!(error.status, Some(401 | 403 | 404))
                            && !caper_client::worker::dm_refusal(error.code.as_deref())
                        {
                            self.reload();
                        }
                    }
                }
                self.republish(&message);
                out.append(&mut self.queued);
            }
            Event::Gateway(gateway::GatewayEvent::Reactions {
                generation,
                channel,
                update,
            }) if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                let id = update.message_id.clone();
                let old = self.seq();
                let applied = self.timeline_mut().apply_reactions(update);
                self.publish(old, applied, &id, out);
            }
            // Link cards arrive after the send, unsequenced; a file's
            // processing finishing is sequenced. Either rebuilds its row.
            Event::Gateway(gateway::GatewayEvent::Embeds {
                generation,
                channel,
                update,
            }) if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                let id = update.message_id.clone();
                if self.timeline_mut().apply_embeds(*update) {
                    let old = self.seq();
                    self.publish(old, Ok(core::Apply::Applied), &id, out);
                }
            }
            Event::Gateway(gateway::GatewayEvent::Attachments {
                generation,
                channel,
                update,
            }) if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                let id = update.message_id.clone();
                let old = self.seq();
                let applied = self.timeline_mut().apply_attachments(update);
                self.publish(old, applied, &id, out);
            }
            Event::Gateway(gateway::GatewayEvent::AttachmentProgress {
                generation,
                channel,
                attachment,
                percent,
            }) if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                if let Some(id) = self
                    .timeline_mut()
                    .apply_attachment_progress(&attachment, percent)
                {
                    let old = self.seq();
                    self.publish(old, Ok(core::Apply::Applied), &id, out);
                }
            }
            Event::Gateway(gateway::GatewayEvent::Call {
                generation,
                channel,
                update,
            }) if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                let id = update.message_id.clone();
                let old = self.seq();
                let applied = self.timeline_mut().apply_call(update);
                self.publish(old, applied, &id, out);
            }
            Event::Gateway(gateway::GatewayEvent::Pin {
                generation,
                channel,
                update,
            }) if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                let id = update.message.id.clone();
                let old = self.seq();
                let applied = self.timeline_mut().apply_pin(*update);
                self.publish(old, applied, &id, out);
            }
            Event::Gateway(gateway::GatewayEvent::Edit {
                generation,
                channel,
                update,
            }) if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                let id = update.message.id.clone();
                let old = self.seq();
                let applied = self.timeline_mut().apply_edit(*update);
                self.publish(old, applied, &id, out);
            }
            Event::Gateway(gateway::GatewayEvent::Forward {
                generation,
                channel,
                update,
            }) if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                let id = update.message.id.clone();
                let old = self.seq();
                let applied = self.timeline_mut().apply_forward(*update);
                self.publish(old, applied, &id, out);
            }
            Event::Gateway(gateway::GatewayEvent::Resync {
                generation,
                channel,
            }) if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                self.reload();
                out.append(&mut self.queued);
            }
            Event::Gateway(gateway::GatewayEvent::AccessDenied {
                generation,
                channel,
                detail,
            }) if generation == current && self.channel.as_deref() == Some(channel.as_str()) => {
                self.chat_token = None;
                self.gateway_online = false;
                self.typing.clear();
                out.push(Update::Typing);
                out.push(Update::Connection(Some(detail)));
            }
            Event::Gateway(gateway::GatewayEvent::VoiceRoster {
                generation,
                channel,
                participants,
                session_started_at,
            }) if generation == self.media_epoch => {
                let started = session_started_at.filter(|_| !participants.is_empty());
                let changed =
                    self.rosters
                        .get(&channel)
                        .is_none_or(|(existing, existing_started)| {
                            existing != &participants || *existing_started != started
                        });
                if changed {
                    self.rosters.insert(channel, (participants, started));
                    out.push(Update::Voice);
                }
            }
            // A channel whose voice you lost access to; a call in it ends.
            Event::Gateway(gateway::GatewayEvent::VoiceUnavailable {
                generation,
                channel,
                revoked,
            }) if generation == self.media_epoch => {
                self.rosters.remove(&channel);
                if revoked {
                    self.voice.revoke_channel(&channel);
                }
                out.push(Update::Voice);
            }
            Event::Gateway(gateway::GatewayEvent::VoiceReset { generation })
                if generation == self.media_epoch =>
            {
                self.rosters.clear();
                out.push(Update::Voice);
            }
            Event::VoiceActivityLoaded { epoch, result }
                if epoch == self.account_epoch && self.token.is_some() =>
            {
                self.voice_activity_pending = false;
                let spaces: HashSet<String> = result.unwrap_or_default().into_iter().collect();
                // Unchanged 15 s answers leave voice's surfaces alone.
                if spaces != self.voice_spaces {
                    self.voice_spaces = spaces;
                    out.push(Update::Voice);
                }
            }
            Event::MediaStatus {
                generation,
                root,
                enabled,
            } if generation == self.account_epoch => {
                // An unchanged answer redraws nothing.
                if self.availability.insert(root, enabled) != Some(enabled) {
                    out.push(Update::Voice);
                }
            }
            Event::VoiceChecked {
                request,
                voice_generation,
                space,
                channel,
                result,
            } => {
                self.accept_join(request, voice_generation, &space, &channel, result);
                out.push(Update::Voice);
            }
            Event::ThreadUnread {
                scope,
                revision,
                read,
                result,
            } if scope
                == (
                    self.account_epoch,
                    self.navigation,
                    self.channel.clone().unwrap_or_default(),
                )
                && revision == self.thread_unread_revision =>
            {
                self.thread_unread_busy = false;
                let before = self.thread_unread.clone();
                match result {
                    Ok(threads) => {
                        if let Some((root, seq)) = read {
                            if self.thread_unread.get(&root).is_some_and(|unread| {
                                unread.parse::<u64>().unwrap_or(0)
                                    <= seq.parse::<u64>().unwrap_or(0)
                            }) {
                                self.thread_unread.remove(&root);
                            }
                            self.thread_unread_dirty = true;
                            self.sync_thread_unread();
                        } else {
                            self.thread_unread = threads;
                        }
                    }
                    Err(_) => self.thread_unread_dirty = true,
                }
                if self.thread_unread != before {
                    let changed: Vec<String> = before
                        .keys()
                        .chain(self.thread_unread.keys())
                        .filter(|id| {
                            before.contains_key(*id) != self.thread_unread.contains_key(*id)
                        })
                        .cloned()
                        .collect();
                    for id in changed {
                        if let Some(m) = self.timeline.get(&id)
                            && self.in_channel(m)
                        {
                            out.push(Update::Message(Box::new(self.shown(m))));
                        }
                    }
                }
            }
            Event::Gateway(gateway::GatewayEvent::Presence {
                generation,
                members,
                ..
            }) if generation == current => {
                let next_space = self.detail.as_ref().map(|d| d.space.id.clone());
                let next_first: HashMap<String, model::Presence> = members
                    .into_iter()
                    .map(|p| (p.user_id, model::Presence::from_status(&p.status)))
                    .collect();
                if self.presence_space != next_space || self.presence_first != next_first {
                    self.presence_space = next_space;
                    self.presence_first = next_first;
                    out.push(Update::Presence(self.presence()));
                }
            }
            Event::Gateway(gateway::GatewayEvent::ExtraPresence {
                generation,
                space,
                members,
            }) if generation == current => {
                if let Some(pages) = self.member_pages.as_mut().filter(|p| p.space == space) {
                    pages.presence(members);
                    out.push(Update::Presence(self.presence()));
                }
            }
            Event::Gateway(gateway::GatewayEvent::Status {
                generation,
                online,
                detail,
                ..
            }) if generation == current => {
                self.gateway_online = online;
                if !online {
                    self.typing.clear();
                    out.push(Update::Typing);
                } else {
                    self.resend_unconfirmed();
                }
                out.push(Update::Connection(
                    (!online && !detail.is_empty()).then_some(detail),
                ));
            }
            Event::DirectsLoaded {
                result: Ok(directs),
                ..
            } if self.token.is_some() => self.set_directs(directs, out),
            // Fetched with the account at sign-in; a failure waits for the
            // next unread refresh, as the list is not needed to sign in.
            Event::SignedInDirects {
                token,
                result: Ok(directs),
            } if self.token.as_ref() == Some(&token) => self.set_directs(directs, out),
            Event::DirectCreated {
                navigation, result, ..
            } => match result {
                Ok(direct) => {
                    self.directs.retain(|d| d.id != direct.id);
                    let id = direct.id.clone();
                    self.directs.push(direct);
                    out.push(Update::Badges);
                    if navigation == self.navigation {
                        self.open_direct(id);
                        out.push(Update::DirectCreated(None));
                    }
                }
                Err(e) if navigation == self.navigation => out.push(Update::DirectCreated(Some(e))),
                Err(_) => {}
            },
            Event::LoggedOut {
                generation,
                result: Err(e),
            } if generation == current => out.push(Update::SignedOut(Some(format!(
                "Logged out, but couldn\u{2019}t reach Caper to finish: {e}"
            )))),
            Event::ProfileStatus {
                epoch,
                person,
                status,
            } if epoch == self.account_epoch => {
                if let Some(card) = self.card.as_mut().filter(|c| c.person == person) {
                    card.status = Some(status);
                    out.push(Update::Profile(None));
                }
            }
            Event::ProfileSent {
                epoch,
                person,
                mut send,
                result,
            } if epoch == self.account_epoch => {
                self.profile_cancel = None;
                if let Some(direct) = result.as_ref().ok().or(send.direct.as_ref()) {
                    self.directs.retain(|d| d.id != direct.id);
                    self.directs.push(direct.clone());
                    out.push(Update::Badges);
                }
                if let Some(card) = self.card.as_mut().filter(|c| c.person == person) {
                    card.sending = false;
                    card.status = None;
                    let draft = self.profile_drafts.entry(person.clone()).or_default();
                    // Voice messages and GIFs go on their own, keeping the draft.
                    let alone = send.voice_only || send.gif.is_some();
                    match result {
                        Ok(direct) => {
                            if let Some(share) = self.shares.remove(&send.client_id) {
                                share.send();
                            }
                            if !alone && !send.open_only {
                                draft.files.clear();
                            }
                            if !send.open_only {
                                draft.retry = None;
                                draft.error = None;
                            }
                            if send.voice_only {
                                out.push(Update::Profile(None));
                            } else {
                                // Explicit Open and a GIF preserve the unsent draft.
                                let clear = !send.open_only && !alone;
                                if self.direct.as_deref() == Some(direct.id.as_str()) {
                                    self.card = None;
                                    out.push(Update::Profile(Some((person, clear))));
                                } else {
                                    // It closes as the DM arrives, in `handle`.
                                    if let Some(card) = self.card.as_mut() {
                                        card.sending = true;
                                    }
                                    self.profile_handoff = Some((person, clear));
                                    self.open_direct(direct.id);
                                }
                            }
                        }
                        Err(error) => {
                            if !send.open_only {
                                if !alone {
                                    draft.files = send.files.clone();
                                }
                                send.retrying = error.uncertain;
                                if error.uncertain || send.voice_only {
                                    draft.retry = Some(send);
                                } else {
                                    self.shares.remove(&send.client_id);
                                }
                            }
                            draft.error = Some(error.message);
                            out.push(Update::Profile(None));
                        }
                    }
                }
            }
            Event::PeopleLoaded {
                generation,
                result: Ok(people),
            } if generation == current => self.people = people,
            Event::Account {
                result: AccountResult::Accepted { id, result },
                ..
            } => {
                self.answer = None;
                match result {
                    Ok(direct) => {
                        self.answer_error = None;
                        match self.directs.iter_mut().find(|d| d.id == id) {
                            Some(d) => *d = direct,
                            None => self.directs.push(direct),
                        }
                        if !self
                            .directs
                            .iter()
                            .any(|d| d.status == core::DirectStatus::Incoming)
                        {
                            self.requests_open = false;
                        }
                        // Accepted, it is read like any DM you are looking at.
                        self.mark_read();
                    }
                    Err(e) => self.answer_error = Some(e),
                }
                out.extend([Update::Badges, Update::DirectHead]);
            }
            Event::Account {
                result: AccountResult::Declined { id, result },
                ..
            } => {
                self.answer = None;
                match result {
                    Ok(()) => {
                        self.answer_error = None;
                        self.leave_request(&id);
                    }
                    Err(e) => self.answer_error = Some(e),
                }
                out.extend([Update::Badges, Update::DirectHead]);
            }
            Event::Account { result, .. } => self.account_settings(result, out),
            Event::DirectLookedUp {
                generation,
                request,
                result,
                ..
            } if generation == current && request == self.lookup => {
                out.push(Update::DirectFound { request, result });
            }
            Event::Dictated { key, result } if key == self.dictations => {
                out.push(Update::Dictated { key, result });
            }
            // The rail order was kept already; only a failure shows.
            Event::Admin { generation, result }
                if generation == self.account_epoch | ORDER_SPACES =>
            {
                if result.is_err() {
                    out.push(Update::Warning(ORDER_FAILED.into()));
                }
            }
            Event::Admin { generation, result } if generation == self.account_epoch => match result
            {
                Ok(result) => self.left(result, out),
                Err(e) if self.joining => {
                    self.joining = false;
                    self.join_error = Some(e);
                    out.push(Update::Joining);
                }
                Err(e) => out.push(Update::Left(Some(e))),
            },
            Event::MembershipRefreshed {
                epoch,
                request,
                revision,
                navigation,
                result,
            } if epoch == self.account_epoch && request == self.membership_request => {
                self.membership_pending = false;
                let fresh_bits = std::mem::take(&mut self.permissions_fresh);
                if let Ok((mut spaces, detail)) = result {
                    // Reconcile the spaces rail (joined on another device,
                    // removed, renamed, or reordered), keeping previous bits
                    // when omitted and preserving a newer local drag order.
                    let previous_spaces = self
                        .spaces
                        .as_ref()
                        .map(|s| s.spaces.clone())
                        .unwrap_or_default();
                    for s in &mut spaces.spaces {
                        if s.permissions.is_none()
                            && let Some(bits) = previous_spaces
                                .iter()
                                .find(|p| p.id == s.id)
                                .and_then(|p| p.permissions)
                        {
                            s.permissions = Some(bits);
                        }
                    }
                    if revision != self.order_revision {
                        spaces.spaces.sort_by_key(|s| {
                            previous_spaces
                                .iter()
                                .position(|p| p.id == s.id)
                                .unwrap_or(usize::MAX)
                        });
                    }
                    let available: HashSet<String> =
                        spaces.spaces.iter().map(|s| s.id.clone()).collect();
                    let spaces_changed = previous_spaces != spaces.spaces;
                    self.spaces = Some(spaces.clone());
                    if spaces_changed {
                        let ui_spaces = spaces
                            .spaces
                            .iter()
                            .map(|s| model::Space {
                                name: s.name.clone(),
                                icon: crate::avatars::Avatar::icon(s),
                                official: s.official,
                            })
                            .collect();
                        let ids = spaces.spaces.iter().map(|s| s.id.clone()).collect();
                        out.push(Update::Spaces(Box::new((ui_spaces, ids))));
                    }
                    let mut changed = spaces.invitations != self.invitations;
                    self.invitations = spaces.invitations;
                    if spaces.limits.is_some() {
                        changed |= spaces.limits != self.limits;
                        self.limits = spaces.limits;
                    }
                    if let Some(open) = self.space.clone().filter(|id| !available.contains(id)) {
                        self.left(AdminResult::SpaceLeft(open), out);
                        out.push(Update::Failed("This space is no longer available.".into()));
                        if changed {
                            out.push(Update::Invitations);
                        }
                        return;
                    }
                    // `space.permissions` or channel changes in the open space.
                    if let Some(mut fresh) = detail
                        && navigation == self.navigation
                        && self
                            .detail
                            .as_ref()
                            .is_some_and(|open| open.space.id == fresh.space.id)
                    {
                        if let Some(open) = &self.detail {
                            fresh.keep_permissions(open);
                        }
                        let sidebar_changed = self.detail.as_ref().is_some_and(|open| {
                            open.channels != fresh.channels || open.categories != fresh.categories
                        });
                        changed |= self.detail.as_ref().is_some_and(|open| {
                            open.channel_invitations != fresh.channel_invitations
                        });
                        let first_joined = (self.channel.is_none() && self.direct.is_none())
                            .then(|| {
                                fresh
                                    .channels
                                    .iter()
                                    .find(|c| c.joined)
                                    .map(|c| c.id.clone())
                            })
                            .flatten();
                        let space_id = fresh.space.id.clone();
                        self.detail = Some(fresh);
                        if fresh_bits || sidebar_changed {
                            out.push(Update::Categories(self.sidebar()));
                        }
                        if fresh_bits {
                            out.push(Update::Permissions);
                        }
                        if let Some(channel) = first_joined {
                            self.navigate(Some(space_id), Some(channel));
                        }
                    }
                    // Unchanged 15 s answers redraw nothing.
                    if changed {
                        out.push(Update::Invitations);
                    }
                }
            }
            Event::InvitationLoaded {
                epoch,
                navigation,
                space,
                channel,
                result,
            } if epoch == self.account_epoch && navigation == self.navigation => {
                self.invitation_loaded(space, channel, result, out);
            }
            Event::Klipy { token, config } if self.token.as_ref() == Some(&token) => {
                self.klipy = config;
                out.push(Update::Drafts);
            }
            // Toolbars pick these up when the shown one moves or hides.
            Event::QuickReactions { token, quick } if self.token.as_ref() == Some(&token) => {
                crate::actions::set_quick(quick);
            }
            Event::AssetUsage { token, settings } if self.token.as_ref() == Some(&token) => {
                self.uploads = settings;
                self.uploads_checked = true;
                out.push(Update::Drafts);
            }
            Event::Upload { key, token, update } => {
                // Keys restart with a new account. An old session's reply
                // must never overwrite a new session's draft or edit.
                if self.token.as_ref() != Some(&token) {
                    if let caper_client::worker::UploadUpdate::Finished(Ok(file)) = update {
                        self.worker.send(Command::CancelAssets {
                            token,
                            ids: vec![file.id],
                        });
                    }
                    return;
                }
                if self
                    .edit_upload
                    .as_ref()
                    .is_some_and(|(_, d)| d.upload.key == key)
                {
                    let terminal =
                        matches!(&update, caper_client::worker::UploadUpdate::Finished(_));
                    let (_, d) = self.edit_upload.as_mut().unwrap();
                    if let Some(image) = d.upload.apply(update) {
                        d.set_thumbnail(image);
                    }
                    if terminal {
                        let (old_key, mut replacement) = self.edit_upload.take().unwrap();
                        let error = replacement.upload.error.clone();
                        if error.is_none() {
                            if let Some(i) =
                                self.drafts.iter().position(|d| d.upload.key == old_key)
                            {
                                // Spoiler may have changed while the request was in flight.
                                replacement.upload.spoiler = self.drafts[i].upload.spoiler;
                                let old = std::mem::replace(&mut self.drafts[i], replacement);
                                old.upload.abandon();
                                // Another device's original is never cancelled.
                                if let Some(file) =
                                    old.upload.attachment.filter(|_| !old.upload.synced)
                                {
                                    self.cancel_assets(vec![file.id]);
                                }
                                let d = &self.drafts[i];
                                if let (Some(file), Some(image)) = (&d.upload.attachment, &d.thumb)
                                {
                                    self.local.push((file.id.clone(), image.clone()));
                                }
                            } else if let Some(file) = replacement.upload.attachment {
                                self.worker.send(Command::CancelAssets {
                                    token,
                                    ids: vec![file.id],
                                });
                            }
                        }
                        out.push(Update::AttachmentEdited(old_key, error));
                        out.push(Update::Drafts);
                    }
                    return;
                }
                let Some(d) = self
                    .drafts
                    .iter_mut()
                    .chain(self.parked.items_mut())
                    .find(|d| d.upload.key == key)
                else {
                    // Removed while it uploaded: give up the server's copy.
                    if let caper_client::worker::UploadUpdate::Finished(Ok(file)) = update {
                        self.worker.send(Command::CancelAssets {
                            token,
                            ids: vec![file.id],
                        });
                    }
                    return;
                };
                let finished =
                    matches!(update, caper_client::worker::UploadUpdate::Finished(Ok(_)));
                if let Some(image) = d.upload.apply(update) {
                    d.set_thumbnail(image);
                }
                // The sender sees its own copy without a download.
                if (finished || d.thumb_changed)
                    && let (Some(file), Some(image)) = (&d.upload.attachment, &d.thumb)
                {
                    self.local.push((file.id.clone(), image.clone()));
                }
                d.thumb_changed = false;
                if finished {
                    self.send_voice(key);
                }
                out.push(Update::Drafts);
            }
            Event::AttachmentUrls {
                ids,
                result: Ok(urls),
                ..
            } => {
                if let Some(url) = self.media.refreshed(&ids, urls) {
                    out.push(Update::Open(url));
                }
                out.push(Update::Media);
            }
            Event::FeedbackLoaded {
                epoch,
                request,
                result,
            } if epoch == self.account_epoch => {
                self.feedback.finish(request, result);
                out.push(Update::Settings);
            }
            Event::FeedbackArchived { epoch, result } if epoch == self.account_epoch => {
                if let Err(error) = result {
                    self.feedback.action_error = Some(error);
                    self.load_feedback(false);
                }
                self.refresh_unread();
                out.push(Update::Settings);
            }
            // A clicked toast opens its conversation, as in egui.
            Event::OpenNotification { epoch, alert }
                if epoch == self.account_epoch && self.token.is_some() =>
            {
                use caper_client::os_notifications::Route;
                match alert.route(false, true) {
                    Some(Route::Direct(id)) => {
                        // A new DM may arrive before the DM list.
                        self.open_direct(id);
                        self.load_directs();
                    }
                    Some(Route::Channel { space, channel }) => {
                        self.navigate(Some(space), Some(channel));
                    }
                    Some(Route::Invitation { space, channel }) => {
                        self.open_invitation(space, channel);
                    }
                    Some(Route::Visit(_)) | None => {}
                }
                out.push(Update::Notified);
            }
            // Someone called you in a DM: it rings unless you're in it.
            Event::IncomingCall { epoch, alert }
                if epoch == self.account_epoch && self.token.is_some() =>
            {
                if let Some(ring) = caper_client::calls::Ring::from_alert(&alert, Instant::now())
                    && ring.wanted(self.voice.state.active_channel())
                {
                    self.ring = Some(ring);
                    out.push(Update::Voice);
                }
            }
            // Unread state changed: the badges are read again a second
            // later, once for a burst.
            Event::NotificationActivity { epoch } if epoch == self.account_epoch => {
                // An open inbox loads again at its next tick, as in egui.
                self.activity.refreshed = None;
                if self.unread_due.is_none() {
                    let wait = Duration::from_secs(1);
                    self.unread_due = Some(Instant::now() + wait);
                    self.host.wake_after(wait);
                }
            }
            Event::NotificationError { epoch, error } if epoch == self.account_epoch => {
                out.push(Update::Warning(error));
            }
            Event::SwitcherSpace { epoch, detail } if epoch == self.account_epoch => {
                self.switcher_spaces
                    .retain(|other| other.space.id != detail.space.id);
                self.switcher_spaces.push(*detail);
                out.push(Update::Switcher);
            }
            Event::SearchCompleted {
                epoch,
                request,
                append,
                result,
            } if epoch == self.account_epoch && request == self.search_request => match result {
                Ok(page) => {
                    if append {
                        self.search_hits.extend(page.results);
                    } else {
                        self.search_hits = page.results;
                    }
                    self.search_has_more = page.has_more;
                    self.search_next_offset = page.next_offset;
                    self.search_error = None;
                    out.push(Update::Search);
                }
                Err(error) => {
                    self.clear_search();
                    self.search_error = Some(error);
                    out.push(Update::Search);
                }
            },
            Event::SearchHistoryLoaded {
                epoch,
                result: Ok(page),
            } if epoch == self.account_epoch => {
                self.search_history = page.items;
                out.push(Update::SearchHistory);
            }
            Event::SearchHistoryRecorded {
                epoch,
                result: Ok(saved),
            } if epoch == self.account_epoch => {
                self.search_history.retain(|item| item.id != saved.id);
                self.search_history.insert(0, saved);
                self.search_history.truncate(12);
                out.push(Update::SearchHistory);
            }
            Event::ActivityLoaded {
                epoch,
                request,
                more,
                result,
            } if epoch == self.account_epoch => {
                self.activity.finish(request, more, result);
                out.push(Update::Inbox);
            }
            // A failed read puts the rows back unread.
            Event::ActivityRead {
                epoch,
                items,
                result,
            } if epoch == self.account_epoch => {
                if self.activity.read_finished(&items, result) {
                    self.refresh_unread();
                }
                out.push(Update::Inbox);
            }
            // Another device (or this one) changed the account's
            // notification settings, Do Not Disturb included.
            Event::Profiles {
                epoch,
                event: gateway::ProfileEvent::NotificationSettings(settings),
            } if epoch == self.account_epoch => {
                self.notifications.apply_account(settings);
                out.push(Update::Settings);
            }
            Event::Profiles {
                epoch,
                event: gateway::ProfileEvent::Permissions(space),
            } if epoch == self.account_epoch => {
                // Only listed spaces carry bits; the list reloads for any.
                let _ = space;
                self.permissions_changed();
            }
            Event::Profiles {
                epoch,
                event: gateway::ProfileEvent::DirectUpdated(_),
            } if epoch == self.account_epoch => {
                self.load_directs();
            }
            Event::Profiles {
                epoch,
                event: gateway::ProfileEvent::ReadUpdated { channel_id, .. },
            } if epoch == self.account_epoch => {
                self.reads.remove(&channel_id);
                if let Some(d) = self.directs.iter_mut().find(|d| d.id == channel_id) {
                    d.read_seq.clear();
                }
                self.load_unread(None);
                self.load_directs();
            }
            Event::Roles {
                epoch,
                request,
                space,
                result,
            } if epoch == self.account_epoch && request == self.roles_request => {
                self.roles_answered(request, &space, result, out);
            }
            Event::Profiles {
                epoch,
                event: gateway::ProfileEvent::Ready,
            } if epoch == self.account_epoch => {
                // Nothing is replayed: the open space is read again too.
                self.feed_live = true;
                self.detail_checked = None;
                // Scheduled messages reload with the drafts.
                self.scheduled_ready();
                out.push(Update::DraftsReady);
            }
            Event::Profiles {
                epoch,
                event: gateway::ProfileEvent::Lost,
            } if epoch == self.account_epoch => {
                self.feed_live = false;
                self.detail_checked = None;
            }
            Event::Profiles {
                epoch,
                event: gateway::ProfileEvent::Scheduled(item),
            } if epoch == self.account_epoch => {
                if self.scheduled.apply(item) {
                    out.push(Update::Scheduled);
                }
            }
            Event::ScheduledLoaded {
                epoch,
                result: Ok(items),
            } if epoch == self.account_epoch => {
                self.scheduled.loaded(items);
                out.push(Update::Scheduled);
            }
            Event::SignedInScheduled {
                token,
                result: Ok(items),
            } if self.token.as_ref() == Some(&token) => {
                self.scheduled.loaded(items);
                out.push(Update::Scheduled);
            }
            Event::TimeZonesLoaded {
                epoch,
                channel,
                result: Ok(zones),
            } if epoch == self.account_epoch => {
                self.scheduled.set_zones(channel, zones);
                out.push(Update::Scheduled);
            }
            Event::TimeZoneReported {
                epoch,
                zone,
                ok: false,
            } if epoch == self.account_epoch => self.scheduled.report_failed(&zone),
            Event::Scheduled {
                epoch,
                channel,
                request,
                result,
            } if epoch == self.account_epoch
                && self.schedule_pending.as_deref() == Some(request.client_id.as_str()) =>
            {
                self.schedule_pending = None;
                match result {
                    Ok(item) => {
                        self.scheduled.apply(item);
                        // The scheduled message owns its files now: they
                        // leave the composer without being cancelled.
                        self.drafts.retain(|d| {
                            d.upload
                                .attachment
                                .as_ref()
                                .is_none_or(|a| !request.attachment_ids.contains(&a.id))
                        });
                        out.push(Update::Drafts);
                        out.push(Update::Scheduled);
                        out.push(Update::ScheduledDone {
                            channel,
                            text: request.text,
                            reply: request.reply_to,
                        });
                    }
                    Err(error) => out.push(Update::ScheduleFailed(error)),
                }
            }
            Event::ScheduledChanged {
                epoch,
                id,
                change,
                result,
            } if epoch == self.account_epoch => match result {
                Ok(item) => {
                    self.scheduled.apply(item);
                    out.push(Update::Scheduled);
                    out.push(Update::ScheduledSettled {
                        id,
                        saved: matches!(change, caper_client::scheduled::Change::Text(_)),
                    });
                }
                Err(error) => {
                    out.push(Update::ScheduledSettled { id, saved: false });
                    out.push(Update::ScheduleFailed(error));
                }
            },
            Event::Profiles {
                epoch,
                event: gateway::ProfileEvent::Draft(draft),
            } if epoch == self.account_epoch => out.push(Update::Draft(draft)),
            Event::DraftsLoaded {
                epoch,
                result: Ok(drafts),
            } if epoch == self.account_epoch => out.push(Update::ServerDrafts(drafts)),
            Event::SignedInDrafts {
                token,
                result: Ok(drafts),
            } if self.token.as_ref() == Some(&token) => out.push(Update::ServerDrafts(drafts)),
            Event::DraftSaved {
                epoch,
                save,
                result,
            } if epoch == self.account_epoch => out.push(Update::DraftSaved(save, result)),
            Event::DraftFileDownloaded { epoch, key, result } if epoch == self.account_epoch => {
                if let Some(d) = self.drafts.iter_mut().find(|d| d.upload.key == key) {
                    match result {
                        Ok(scratch) => {
                            d.upload.local_path = Some(scratch.path().to_owned());
                            d.upload.source_scratch = Some(scratch);
                            out.push(Update::SyncedFileReady(key));
                        }
                        Err(()) => d.upload.error = Some("Failed to download.".into()),
                    }
                    out.push(Update::Drafts);
                }
            }
            // The reply dialog's send: a sent text clears its field; a
            // failure keeps it, and an uncertain one retries with the same id.
            Event::ActivitySent {
                epoch,
                send,
                result,
            } if epoch == self.account_epoch => {
                let Some(r) = self.activity_reply.as_mut().filter(|r| {
                    r.sending
                        && r.item.draft_key() == send.person
                        && r.active_client_id.as_deref() == Some(send.client_id.as_str())
                }) else {
                    return;
                };
                r.sending = false;
                r.active_client_id = None;
                r.status = None;
                let share = r.share.take();
                let gif = share.is_some();
                let clear = result.is_ok() && !gif;
                match result {
                    Ok(()) => {
                        r.retry_id = None;
                        r.error = None;
                        r.status = Some("Reply sent".into());
                        if let Some(share) = share {
                            share.send();
                        }
                        if !gif {
                            r.files.clear();
                        }
                    }
                    Err(error) => {
                        // The files keep what uploaded, for the retry.
                        if !gif {
                            r.files = send.files.clone();
                        }
                        r.error = Some(error.message);
                        r.retry_id = (!gif && error.uncertain).then(|| send.client_id.clone());
                    }
                }
                out.push(Update::InboxReply(clear));
            }
            Event::ActivityReacted {
                epoch,
                request,
                result,
            } if epoch == self.account_epoch => {
                if request != self.activity.reaction_request {
                    return;
                }
                if let Some(r) = self.activity_reply.as_mut() {
                    r.reacting = false;
                    match result {
                        Ok(()) => r.status = Some("Reaction added".into()),
                        Err(error) => r.error = Some(error),
                    }
                    out.push(Update::InboxReply(false));
                }
            }
            Event::Picture {
                epoch,
                target: caper_client::pictures::Target::SpaceIcon(space),
                result,
            } if epoch == self.account_epoch => {
                let icon = &mut self.space_icon;
                if icon.space.as_deref() == Some(space.as_str()) {
                    icon.busy = None;
                }
                match result {
                    Ok(changed) => {
                        // The uploaded picture shows at once, every frame of
                        // an animated one, before any fetch.
                        if let Some((asset, frames)) = changed.local {
                            crate::avatars::seed_icon(&asset, frames);
                        }
                        if let caper_client::pictures::Applied::Space(s) = changed.applied {
                            self.space_icon_applied(&s, out);
                        }
                    }
                    Err(failure) => {
                        let icon = &mut self.space_icon;
                        icon.unavailable |= failure.unavailable;
                        if icon.space.as_deref() == Some(space.as_str()) {
                            icon.error = Some(failure.message);
                        }
                    }
                }
                out.push(Update::SpaceIcon);
            }
            Event::Emoji { epoch, outcome } if epoch == self.account_epoch => {
                if let caper_client::custom_emoji::Outcome::Catalog(Ok(spaces)) = &outcome {
                    caper_client::custom_emoji::set_catalog(spaces.clone());
                }
                out.push(Update::Emoji(outcome));
            }
            // Everything else (reactions, edits, threads, voice...) is not
            // shown by this client yet.
            _ => {}
        }
    }
}

impl Live {
    pub fn space_has_unread(&self, space: &str) -> bool {
        self.unread_spaces
            .iter()
            .any(|entry| entry.id == space && !entry.channels.is_empty())
    }

    pub fn mark_space_read(&mut self, space: &str) {
        let Some(token) = self.token.clone() else {
            return;
        };
        if space.is_empty() {
            return;
        }
        self.unread_revision += 1;
        self.unread_spaces.retain(|entry| entry.id != space);
        self.worker.send(core_worker::Command::ReadSpace {
            epoch: self.account_epoch,
            token,
            space: space.to_owned(),
        });
    }

    /// A fresh DM list; a read acknowledged here is never undone by an
    /// older list.
    fn set_directs(&mut self, mut directs: Vec<core::DirectConversation>, out: &mut Vec<Update>) {
        let reads: HashMap<&str, &str> = self
            .directs
            .iter()
            .map(|d| (d.id.as_str(), d.read_seq.as_str()))
            .collect();
        for d in &mut directs {
            if let Some(&read) = reads.get(d.id.as_str())
                && core::sequence(read).unwrap_or(0) > core::sequence(&d.read_seq).unwrap_or(0)
            {
                read.clone_into(&mut d.read_seq);
            }
        }
        // The 15 s refresh usually brings the same list: nothing redraws.
        if directs == self.directs {
            return;
        }
        self.directs = directs;
        out.push(Update::Badges);
        if self.direct.is_some() {
            // The header and empty note follow the list.
            out.push(Update::DirectHead);
        }
    }
}

fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .collect::<String>()
        .to_uppercase()
}

fn color_for(id: &str) -> u32 {
    let h = id
        .bytes()
        .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    model::AUTHOR_COLORS[h as usize % model::AUTHOR_COLORS.len()]
}

pub fn person(id: &str, name: &str, avatar: crate::avatars::Avatar) -> Person {
    Person {
        name: name.to_owned(),
        initials: initials(name),
        color: color_for(id),
        presence: model::Presence::Unknown,
        role_color: None,
        avatar,
    }
}

thread_local! {
    /// What each message link in loaded messages resolved to, for the rows'
    /// cards (`caper_client::link_cards`). The UI thread owns it.
    static LINK_CARDS: std::cell::RefCell<caper_client::link_cards::LinkCards> =
        std::cell::RefCell::default();
}

/// Cards for the message links in `m`'s text that have an answer.
fn link_cards(m: &core::Message) -> Vec<model::LinkCard> {
    if m.is_deleted() || !m.content.text.contains("/m/") {
        return Vec::new();
    }
    LINK_CARDS.with(|cards| {
        let cards = cards.borrow();
        caper_client::link_cards::links_in(&m.content.text)
            .into_iter()
            .filter_map(|(_, id)| {
                Some(match cards.card(&id)? {
                    None => model::LinkCard::Locked,
                    Some(source) => model::LinkCard::Original(Box::new(source.message.clone())),
                })
            })
            .collect()
    })
}

/// The displayed conversation for one channel's history. `extra` lists a
/// large space's members past its first page (`member_pages`) after it.
#[allow(clippy::too_many_arguments)]
pub fn conversation(
    spaces: &core::Spaces,
    detail: Option<&core::SpaceDetail>,
    channel: Option<&str>,
    messages: &[core::Message],
    me: Option<&str>,
    thread: bool,
    unread: Option<&str>,
    direct: Option<model::Direct>,
    extra: &[core::Member],
    hidden: &HashSet<String>,
) -> (Conversation, Ids) {
    // A DM lists no members: its authors are known from its messages.
    let mut order = if direct.is_some() {
        Vec::new()
    } else {
        detail.map_or_else(Vec::new, |d| d.member_order(channel))
    };
    if direct.is_none() && !extra.is_empty() {
        let mut listed: HashSet<&str> = order.iter().map(|&m| m.id.as_str()).collect();
        order.extend(extra.iter().filter(|m| listed.insert(m.id.as_str())));
    }
    let member_ids: Vec<String> = order.iter().map(|m| m.id.clone()).collect();
    let member_index: HashMap<String, usize> = member_ids
        .iter()
        .enumerate()
        .map(|(i, id)| (id.clone(), i))
        .collect();
    let mut ids = Ids {
        members: member_ids,
        member_index,
        spaces: spaces.spaces.iter().map(|s| s.id.clone()).collect(),
        ..Ids::default()
    };
    let role_colors = detail.map(|d| d.role_colors());
    let mut members: Vec<Person> = order
        .iter()
        .map(|m| {
            let mut p = person(&m.id, &m.display_name, m.avatar());
            p.role_color = role_colors.as_ref().and_then(|colors| colors.color(m));
            p
        })
        .collect();
    let listed = members.len();
    let mut out = Vec::with_capacity(messages.len());
    let now = chrono::Local::now();
    let order_dates = dates::current();
    // Thread-only replies live in their thread, not the channel. In the
    // thread pane the root and replies are shown without their thread links.
    for m in messages.iter().filter(|m| thread || m.is_channel_message()) {
        let Some((author, grouped, date, local)) = ids.place_parsed(m, order_dates) else {
            continue;
        };
        if author == members.len() {
            members.push(person(&m.author.id, &m.author.name, m.author.avatar()));
        }
        // The "New messages" divider ends the group above, as in egui.
        let new = unread == Some(m.id.as_str());
        let mut row = message_with_time(m, author, grouped && !new, me, local, now, order_dates);
        row.date = date;
        row.unread = new;
        if thread {
            row.thread_replies = None;
            row.thread_context = false;
        }
        if caper_client::joins::is_join(m) && !m.is_deleted() {
            set_join(
                &mut row,
                model::Join {
                    id: m.id.clone(),
                    name: m.author.name.clone(),
                    member: author,
                },
            );
        }
        out.push(row);
    }
    // The sidebar's order: channels outside any category, then each
    // category's. Empty categories are kept; only owners see them.
    // `hidden` (Hide muted channels) leaves channels out, never the open one.
    let mut joined: Vec<&core::Channel> = Vec::new();
    let mut categories = Vec::new();
    for (category, mut channels) in detail.map_or_else(Vec::new, |d| d.channel_groups(true)) {
        channels.retain(|c| Some(c.id.as_str()) == channel || !hidden.contains(&c.id));
        if let Some(category) = category {
            categories.push(model::Category {
                id: category.id.clone(),
                name: category.name.clone(),
                emoji: category.emoji.clone(),
                start: joined.len(),
                count: channels.len(),
            });
        }
        joined.extend(channels);
    }
    ids.channels = joined.iter().map(|c| c.id.clone()).collect();
    let channels = joined
        .iter()
        .map(|c| model::Channel {
            name: c.name.clone(),
            private: c.private,
        })
        .collect();
    ids.open = channel.map(str::to_owned);
    // A channel open from Browse that you haven't joined: no row is
    // selected and the header names it.
    let preview = detail
        .into_iter()
        .flat_map(|d| &d.channels)
        .find(|c| direct.is_none() && Some(c.id.as_str()) == channel && !c.joined)
        .map(|c| model::Channel {
            name: c.name.clone(),
            private: c.private,
        });
    let selected = if direct.is_some() || preview.is_some() {
        joined.len()
    } else {
        joined
            .iter()
            .position(|c| Some(c.id.as_str()) == channel)
            .unwrap_or(0)
    };
    let space = spaces
        .spaces
        .iter()
        .position(|s| Some(s.id.as_str()) == detail.map(|d| d.space.id.as_str()))
        .unwrap_or(0);
    let spaces = spaces
        .spaces
        .iter()
        .map(|s| model::Space {
            name: s.name.clone(),
            icon: crate::avatars::Avatar::icon(s),
            official: s.official,
        })
        .collect();
    let mut c = Conversation::live(spaces, space, channels, selected, members, out);
    c.categories = categories;
    c.listed_members = listed;
    c.channel_members = if direct.is_none() {
        detail.and_then(|d| {
            let cid = channel?;
            let readers = d.channel_members.get(cid)?;
            let name = d
                .channels
                .iter()
                .find(|ch| ch.id == cid)
                .map_or_else(String::new, |ch| ch.name.clone());
            Some((name, readers.iter().cloned().collect()))
        })
    } else {
        None
    };
    c.direct = direct;
    c.preview = preview;
    c.no_channels = detail.filter(|d| d.has_no_channels()).map(|d| {
        if d.can(me, caper_client::permissions::MANAGE_CHANNELS) {
            "Create a channel to start a conversation.".to_owned()
        } else {
            let owner = d.owner_other_than(me).map(|o| o.display_name.as_str());
            format!("Ask {} to create one.", owner.unwrap_or("the space owner"))
        }
    });
    (c, ids)
}

/// Message text as styled runs, as the egui client draws it: the shared
/// grammar (`shared/messages/formatting.rs`) removes its markers
/// first; then, in the text that remains, the mentions the server resolved
/// (`caper_client::mentions`) become pills and links
/// (`shared/messages/links.rs`) are found between them.
pub fn spans(text: &str, mentions: &[core::Mention]) -> Vec<Span> {
    let mut out = Vec::new();
    let blocks = caper_client::formatting::code::parse_blocks(text);
    for (idx, block) in blocks.into_iter().enumerate() {
        if idx > 0 {
            out.push(Span::Rich {
                text: "\n".into(),
                style: 0,
                mention: false,
                mention_color: None,
                href: None,
            });
        }
        match block {
            caper_client::formatting::code::MessageBlock::Code(blk) => {
                out.push(Span::CodeBlock {
                    text: format!("{}\n", blk.language.display_name()),
                    token: 255,
                });
                let tokens = caper_client::formatting::code::highlight(blk.code, blk.language);
                if tokens.is_empty() {
                    out.push(Span::CodeBlock {
                        text: blk.code.to_owned(),
                        token: 0,
                    });
                } else {
                    for tok in tokens {
                        out.push(Span::CodeBlock {
                            text: blk.code[tok.start..tok.end].to_owned(),
                            token: tok.kind as u8,
                        });
                    }
                }
            }
            caper_client::formatting::code::MessageBlock::Prose { text: chunk, .. } => {
                let mut visible = String::with_capacity(chunk.len());
                let mut styles = Vec::new();
                crate::formatting::visit_runs(chunk, |range, style| {
                    let start = visible.len();
                    visible.push_str(&chunk[range]);
                    styles.push((start..visible.len(), style));
                });
                let in_code = |pos: usize| {
                    styles.iter().any(|(r, st)| {
                        st & (crate::formatting::CODE | crate::formatting::CODE_BLOCK) != 0
                            && r.contains(&pos)
                    })
                };
                let pills: Vec<_> = caper_client::mentions::highlights(&visible, mentions)
                    .into_iter()
                    .filter(|(r, _)| !in_code(r.start))
                    .map(|(range, m)| {
                        let color = (m.kind == "role")
                            .then_some(m.color.filter(|&c| c > 0))
                            .flatten();
                        (range, color)
                    })
                    .collect();
                let mut links = Vec::new();
                let mut gap = 0;
                for (start, end) in pills
                    .iter()
                    .map(|(p, _)| (p.start, p.end))
                    .chain([(visible.len(), visible.len())])
                {
                    let mut offset = gap;
                    for segment in crate::links::segments(&visible[gap..start]) {
                        let next = offset + segment.text.len();
                        if let Some(href) = segment.href
                            && !in_code(offset)
                        {
                            links.push((offset..next, href));
                        }
                        offset = next;
                    }
                    gap = end;
                }
                let mut p_idx = 0usize;
                let mut l_idx = 0usize;
                for (range, style) in styles {
                    if style & (crate::formatting::CODE | crate::formatting::CODE_BLOCK) != 0 {
                        out.push(Span::Rich {
                            text: visible[range].to_owned(),
                            style,
                            mention: false,
                            mention_color: None,
                            href: None,
                        });
                        continue;
                    }
                    // Linear sweep over disjoint sorted `pills` and `links` (O(R + P + L)).
                    while p_idx < pills.len() && pills[p_idx].0.end <= range.start {
                        p_idx += 1;
                    }
                    while l_idx < links.len() && links[l_idx].0.end <= range.start {
                        l_idx += 1;
                    }
                    let mut pos = range.start;
                    let mut pi = p_idx;
                    let mut li = l_idx;
                    while pos < range.end {
                        while pi < pills.len() && pills[pi].0.end <= pos {
                            pi += 1;
                        }
                        while li < links.len() && links[li].0.end <= pos {
                            li += 1;
                        }
                        let in_pill = pi < pills.len() && pills[pi].0.start <= pos;
                        let in_link = li < links.len() && links[li].0.start <= pos;
                        let mut next = range.end;
                        if in_pill {
                            next = next.min(pills[pi].0.end);
                        } else if pi < pills.len() && pills[pi].0.start < next {
                            next = pills[pi].0.start;
                        }
                        if in_link {
                            next = next.min(links[li].0.end);
                        } else if li < links.len() && links[li].0.start < next {
                            next = links[li].0.start;
                        }
                        out.push(Span::Rich {
                            text: visible[pos..next].to_owned(),
                            style,
                            mention: in_pill,
                            mention_color: in_pill.then(|| pills[pi].1).flatten(),
                            href: in_link.then(|| links[li].1.clone()),
                        });
                        pos = next;
                    }
                    p_idx = pi;
                    l_idx = li;
                }
            }
        }
    }
    out
}

/// The newest of `messages` (oldest first) by `me` that is neither deleted
/// nor a forward: in thread `root`, its root or a reply; otherwise a channel
/// row (a top-level message or a reply also sent to the channel), as on web.
pub fn last_editable<'a>(
    messages: impl IntoIterator<Item = &'a core::Message>,
    me: &str,
    root: Option<&str>,
) -> Option<&'a core::Message> {
    caper_client::edits::last_editable(messages, me, root)
}

/// One displayed message. `me`
/// is the signed-in author, whose reactions are highlighted.
pub fn message(
    m: &core::Message,
    author: usize,
    grouped: bool,
    me: Option<&str>,
) -> model::Message {
    let local = chrono::DateTime::parse_from_rfc3339(&m.created_at)
        .ok()
        .map(|dt| dt.with_timezone(&chrono::Local));
    message_with_time(
        m,
        author,
        grouped,
        me,
        local,
        chrono::Local::now(),
        dates::current(),
    )
}

fn message_with_time(
    m: &core::Message,
    author: usize,
    grouped: bool,
    me: Option<&str>,
    local: Option<chrono::DateTime<chrono::Local>>,
    now: chrono::DateTime<chrono::Local>,
    order: DateOrder,
) -> model::Message {
    let deleted = m.is_deleted();
    let mut time = local
        .map(|dt| caper_client::grouping::header_time_parsed(dt, now, order))
        .unwrap_or_default();
    if let Some(call) = caper_client::calls::call_line(m, &m.author.name, me) {
        return call_row(m, author, call, time);
    }
    // As in the egui client: a deleted message keeps its place as a muted
    // notice without reactions; an edit marks the time, or follows the text
    // of a grouped row.
    let edited = m.revision > 1 && !deleted;
    if edited && !grouped {
        time.push_str(" (edited)");
    }
    let full_time = local
        .map(|dt| caper_client::grouping::full_time_parsed(dt, order))
        .unwrap_or_default();
    model::Message {
        id: m.id.clone(),
        author,
        time,
        full_time,
        grouped,
        spans: if deleted {
            vec![Span::Rich {
                text: "This message was deleted.".into(),
                style: crate::formatting::ITALIC,
                mention: false,
                mention_color: None,
                href: None,
            }]
        } else {
            spans(&m.content.text, &m.content.mentions)
        },
        picture: None,
        reactions: if deleted {
            Vec::new()
        } else {
            m.reactions
                .iter()
                .filter(|r| !r.author_ids.is_empty())
                .map(|r| Reaction {
                    emoji: r.emoji.clone(),
                    count: r.author_ids.len() as u32,
                    mine: me.is_some_and(|me| r.author_ids.iter().any(|id| id == me)),
                    custom: caper_client::custom_emoji::of(r),
                })
                .collect()
        },
        edited_inline: edited && grouped,
        unread: false,
        deleted,
        pending: false,
        reply: m.reply_to.as_ref().map(|r| model::Reply {
            id: r.id.clone(),
            thread_root: r.thread_root_id.clone(),
            author: person(&r.author.id, &r.author.name, r.author.avatar()),
            text: if r.deleted || (r.author.name == "Blocked message" && r.text.is_empty()) {
                String::new()
            } else {
                let text = r.full_text.as_deref().unwrap_or(&r.text);
                if !text.is_empty() {
                    text.to_owned()
                } else if r.has_attachments {
                    core::attachments_label(&r.attachments).to_owned()
                } else {
                    "Message".to_owned()
                }
            },
            deleted: r.deleted,
            mentions: r.mentions.clone(),
            attachments: if r.deleted {
                Vec::new()
            } else {
                r.attachments.clone()
            },
            gif: if r.deleted { None } else { r.gif.clone() },
            embeds: if r.deleted {
                Vec::new()
            } else {
                r.embeds.clone()
            },
        }),
        thread_replies: m
            .thread
            .as_ref()
            .map(|t| t.reply_count)
            .filter(|n| *n > 0 && m.thread_root_id.is_none()),
        thread_unread: false,
        thread_context: m.thread_root_id.is_some() && m.broadcast,
        mentioned: !deleted
            && caper_client::mentions::mentions_me(&m.content.mentions, &m.author.id, me),
        reply_to_me: !deleted
            && m.reply_to.as_ref().is_some_and(|r| {
                Some(r.author.id.as_str()) == me && Some(m.author.id.as_str()) != me
            }),
        team_notice: !deleted && caper_client::mentions::notifies_team(&m.content.mentions),
        reaction_error: None,
        date: None,
        pinned_by: m.pin.as_ref().filter(|_| !deleted).map(|p| {
            if me == Some(p.author.id.as_str()) {
                "you".to_owned()
            } else {
                p.author.name.clone()
            }
        }),
        // A GIF from the picker shows as its KLIPY image, like a file.
        attachments: if deleted {
            Vec::new()
        } else {
            m.content
                .attachments
                .iter()
                .cloned()
                .chain(m.content.gif.as_ref().map(caper_client::klipy::viewer_file))
                .collect()
        },
        revealed: Default::default(),
        embeds: if deleted || m.content.suppress_embeds {
            Vec::new()
        } else {
            m.content.embeds.clone()
        },
        forward: m.forward.clone().filter(|_| !deleted),
        forward_revealed: Default::default(),
        links: link_cards(m),
        join: None,
        call: None,
        admin: m.author.admin && !m.author.is_guest,
    }
}

/// A DM call record's row: its sentence (the caller's name bold) and then
/// its time, never grouped, with nothing to react to, reply to or open.
fn call_row(
    m: &core::Message,
    author: usize,
    call: caper_client::calls::CallLine,
    time: String,
) -> model::Message {
    model::Message {
        id: m.id.clone(),
        author,
        spans: vec![
            Span::Text(call.before.clone()),
            Span::Bold(call.name.clone()),
            Span::Text(call.after.clone()),
            Span::Text(format!("  {time}")),
        ],
        time,
        full_time: String::new(),
        grouped: false,
        picture: None,
        reactions: Vec::new(),
        edited_inline: false,
        unread: false,
        deleted: false,
        pending: false,
        reply: None,
        thread_replies: None,
        thread_unread: false,
        thread_context: false,
        mentioned: false,
        reply_to_me: false,
        team_notice: false,
        reaction_error: None,
        date: None,
        pinned_by: None,
        attachments: Vec::new(),
        revealed: Default::default(),
        embeds: Vec::new(),
        forward: None,
        forward_revealed: Default::default(),
        links: Vec::new(),
        call: Some(call),
        join: None,
        admin: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn support_pages_follow_account_permissions_and_keep_credentials_out() {
        use crate::settings::{Page, support};
        let api = Api::new("http://127.0.0.1:9").unwrap();
        let host = WinHost {
            hwnd: 0,
            requests: Arc::default(),
        };
        let voice = Voice::new(
            api.base().clone(),
            caper_client::voice::Repaint::new(|_| {}),
        );
        let mut live = Live::fresh(
            Worker::new(api, host.clone()),
            caper_client::media::Media::new(None, Arc::new(|| {})),
            Arc::default(),
            host,
            1,
            voice,
            crate::settings::preferences::Preferences::load(None),
        );
        live.token = Some("fixture-token".into());
        live.account_id = Some("team-member".into());
        assert!(support::snapshot(&live, Page::Feedback).is_none());
        assert!(support::audio_diagnostics(&live).is_none());
        assert!(
            !live
                .inbox_rows()
                .iter()
                .any(|r| r.kind == crate::directs::RowKind::Feedback)
        );
        live.feedback_team = true;
        live.feedback_waiting = 9;
        // Feedback sits in the account panel, not under Direct messages.
        assert!(
            live.direct_rows()
                .iter()
                .all(|r| r.kind != crate::directs::RowKind::Feedback)
        );
        let rows = live.inbox_rows();
        let row = rows
            .iter()
            .find(|r| r.kind == crate::directs::RowKind::Feedback)
            .unwrap();
        assert_eq!(row.count, Some(9));
        assert!(support::snapshot(&live, Page::Feedback).is_some());
        assert!(
            support::audio_diagnostics(&live).is_none(),
            "team permission does not grant diagnostics"
        );
        live.debug_enabled = true;
        assert!(
            support::audio_diagnostics(&live).is_none(),
            "nothing to report until the microphone is captured"
        );
    }

    #[test]
    fn profile_files_survive_open_and_voice_but_clear_only_after_their_own_send() {
        let api = Api::new("http://127.0.0.1:9").unwrap();
        let host = WinHost {
            hwnd: 0,
            requests: Arc::default(),
        };
        let voice = Voice::new(
            api.base().clone(),
            caper_client::voice::Repaint::new(|_| {}),
        );
        let mut live = Live::fresh(
            Worker::new(api, host.clone()),
            caper_client::media::Media::new(None, Arc::new(|| {})),
            Arc::default(),
            host,
            1,
            voice,
            crate::settings::preferences::Preferences::load(None),
        );
        let epoch = live.account_epoch;
        live.profile_drafts
            .entry("alex-id".into())
            .or_default()
            .files
            .push(caper_client::profile_dm::File::picked("alex.txt".into()));
        live.profile_drafts
            .entry("bob-id".into())
            .or_default()
            .files
            .push(caper_client::profile_dm::File::picked("bob.txt".into()));
        let send = |open_only, voice_only| {
            Box::new(caper_client::profile_dm::Send {
                person: "alex-id".into(),
                username: "alex".into(),
                name: "Me".into(),
                client_id: "same-key".into(),
                text: "kept payload".into(),
                files: vec![caper_client::profile_dm::File::picked(
                    "returned.txt".into(),
                )],
                settings: None,
                cancel: Arc::default(),
                retrying: false,
                open_only,
                voice_only,
                gif: None,
                direct: None,
            })
        };
        let direct = || {
            serde_json::from_value(serde_json::json!({
            "id": "dm-alex", "peer": {"id": "alex-id", "username": "alex", "displayName": "Alex"},
            "lastSeq": "1", "readSeq": "0", "status": "accepted"
        })).unwrap()
        };
        let card = || CardState {
            person: "alex-id".into(),
            sending: true,
            ..Default::default()
        };
        // The DM's navigation landing (here, failing) is what closes the card.
        let land = |live: &mut Live, updates: &mut Vec<Update>| {
            live.handle(
                Event::NavigationPrepared {
                    generation: live.generation,
                    navigation: live.navigation,
                    result: Err(caper_client::worker::LoadError {
                        message: "Offline".into(),
                        access_denied: false,
                        space_access_denied: false,
                    }),
                },
                updates,
            )
        };
        let mut updates = Vec::new();
        live.card = Some(card());
        live.handle(
            Event::ProfileSent {
                epoch,
                person: "alex-id".into(),
                send: send(false, false),
                result: Err(caper_client::profile_dm::Failure {
                    message: "Timed out".into(),
                    uncertain: true,
                }),
            },
            &mut updates,
        );
        let retry = live.profile_drafts["alex-id"].retry.as_ref().unwrap();
        assert!(retry.retrying);
        assert_eq!(retry.client_id, "same-key");
        assert_eq!(retry.text, "kept payload");
        assert_eq!(retry.files[0].name(), "returned.txt");
        assert!(!live.card.as_ref().unwrap().sending);

        // Closing and reopening, or navigating explicitly, must not silently
        // turn an uncertain send into a new editable payload.
        live.card = None;
        live.card = Some(card());
        live.handle(
            Event::ProfileSent {
                epoch,
                person: "alex-id".into(),
                send: send(true, false),
                result: Ok(direct()),
            },
            &mut updates,
        );
        // The card stays, inert, until the DM
        // replaces the channel, so the channel never shows between them.
        let waiting = live.card.as_ref().unwrap();
        assert!(waiting.sending);
        assert!(
            !updates
                .iter()
                .any(|u| matches!(u, Update::Profile(Some(_))))
        );
        land(&mut live, &mut updates);
        assert!(live.card.is_none());
        assert!(live.profile_drafts["alex-id"].retry.is_some());
        assert_eq!(
            live.profile_drafts["alex-id"].files[0].name(),
            "returned.txt"
        );
        assert!(
            updates
                .iter()
                .any(|u| matches!(u, Update::Profile(Some((id, false))) if id == "alex-id"))
        );

        live.profile_drafts.get_mut("alex-id").unwrap().retry = None;
        live.card = Some(card());
        live.handle(
            Event::ProfileSent {
                epoch,
                person: "alex-id".into(),
                send: send(false, true),
                result: Err(caper_client::profile_dm::Failure {
                    message: "Offline".into(),
                    uncertain: false,
                }),
            },
            &mut updates,
        );
        assert!(
            live.profile_drafts["alex-id"]
                .retry
                .as_ref()
                .unwrap()
                .voice_only
        );
        assert_eq!(
            live.profile_drafts["alex-id"].files[0].name(),
            "returned.txt"
        );
        live.handle(
            Event::ProfileSent {
                epoch,
                person: "alex-id".into(),
                send: send(false, true),
                result: Ok(direct()),
            },
            &mut updates,
        );
        assert!(live.profile_drafts["alex-id"].retry.is_none());
        assert!(live.card.is_some(), "voice alone keeps the card and draft");
        assert_eq!(live.profile_drafts["alex-id"].files.len(), 1);

        // A GIF goes alone too: it opens the DM but keeps the typed text
        // (`false`: not cleared) and the staged file.
        let mut gif = send(false, false);
        gif.text = String::new();
        gif.files.clear();
        gif.gif = Some(caper_client::klipy::Gif {
            kind: caper_client::klipy::Kind::Gif,
            slug: "wave".into(),
            title: "Wave".into(),
            width: 200,
            height: 200,
            gif: Some("https://static.klipy.com/wave.gif".into()),
            webp: None,
            mp4: None,
            still: None,
        });
        updates.clear();
        live.handle(
            Event::ProfileSent {
                epoch,
                person: "alex-id".into(),
                send: gif,
                result: Ok(direct()),
            },
            &mut updates,
        );
        land(&mut live, &mut updates);
        assert!(live.card.is_none(), "a GIF opens the DM like Send");
        assert_eq!(live.profile_drafts["alex-id"].files.len(), 1);
        assert!(
            updates
                .iter()
                .any(|u| matches!(u, Update::Profile(Some((id, false))) if id == "alex-id"))
        );
        live.card = Some(card());

        live.handle(
            Event::ProfileSent {
                epoch: epoch.wrapping_sub(1),
                person: "alex-id".into(),
                send: send(false, false),
                result: Ok(direct()),
            },
            &mut updates,
        );
        assert_eq!(
            live.profile_drafts["alex-id"].files.len(),
            1,
            "a prior account cannot clear this draft"
        );
        live.handle(
            Event::ProfileSent {
                epoch,
                person: "alex-id".into(),
                send: send(false, false),
                result: Ok(direct()),
            },
            &mut updates,
        );
        assert!(live.profile_drafts["alex-id"].files.is_empty());
        assert_eq!(live.profile_drafts["bob-id"].files[0].name(), "bob.txt");
        land(&mut live, &mut updates);
        assert!(
            updates
                .iter()
                .any(|u| matches!(u, Update::Profile(Some((id, true))) if id == "alex-id"))
        );
    }

    #[test]
    fn thread_files_have_independent_limits_and_send_without_consuming_other_drafts() {
        let api = Api::new("http://127.0.0.1:9").unwrap();
        let host = WinHost {
            hwnd: 0,
            requests: Arc::default(),
        };
        let voice = Voice::new(
            api.base().clone(),
            caper_client::voice::Repaint::new(|_| {}),
        );
        let mut live = Live::fresh(
            Worker::new(api, host.clone()),
            caper_client::media::Media::new(None, Arc::new(|| {})),
            Arc::default(),
            host,
            1,
            voice,
            crate::settings::preferences::Preferences::load(None),
        );
        live.token = Some("fixture-token".into());
        live.channel = Some("channel".into());
        live.chat_token = Some("fixture-chat".into());
        live.uploads = Some(Default::default());
        for key in 1..=10 {
            live.drafts.push(crate::uploads::Draft::new(
                caper_client::drafts::Upload::picked(
                    key,
                    "channel".into(),
                    None,
                    format!("channel-{key}.txt"),
                    None,
                ),
            ));
        }
        for (key, channel, root) in [
            (11, "channel", "root-a"),
            (12, "channel", "root-b"),
            (13, "other-channel", "root-a"),
        ] {
            live.drafts.push(crate::uploads::Draft::new(
                caper_client::drafts::Upload::picked(
                    key,
                    channel.into(),
                    Some(root.into()),
                    format!("thread-{key}.txt"),
                    None,
                ),
            ));
        }
        live.draft_keys = 20;
        assert_eq!(live.composer_drafts(None).len(), 10);
        assert_eq!(live.composer_drafts(Some("root-a")).len(), 1);
        assert_eq!(
            live.add_files(vec![("next.txt".into(), None)], Some("root-a")),
            None
        );
        assert!(
            live.add_files(vec![("full.txt".into(), None)], None)
                .is_some()
        );
        assert_eq!(
            live.send_with_files(
                String::new(),
                Some("quote".into()),
                Some(("root-a".into(), true))
            ),
            Sent::Waiting
        );
        for d in &mut live.drafts {
            if d.upload.channel == "channel" && d.upload.thread_root_id.as_deref() == Some("root-a")
            {
                let attachment = core::Attachment {
                    id: format!("asset-{}", d.upload.key),
                    kind: core::AttachmentKind::File,
                    content_type: "text/plain".into(),
                    name: d.upload.name.clone(),
                    size: 1,
                    spoiler: false,
                    width: None,
                    height: None,
                    duration_ms: None,
                    preview: false,
                    url: None,
                    preview_url: None,
                    unavailable: false,
                    status: core::AttachmentStatus::Ready,
                    animated: false,
                    voice: false,
                    waveform: None,
                    transcript: None,
                    progress: None,
                };
                d.upload
                    .apply(caper_client::worker::UploadUpdate::Finished(Ok(attachment)));
            }
        }
        assert_eq!(
            live.send_with_files(
                String::new(),
                Some("quote".into()),
                Some(("root-a".into(), true))
            ),
            Sent::Sent
        );
        assert!(live.composer_drafts(Some("root-a")).is_empty());
        assert_eq!(live.composer_drafts(None).len(), 10);
        assert_eq!(live.composer_drafts(Some("root-b"))[0].upload.key, 12);
        live.channel = Some("other-channel".into());
        assert_eq!(live.composer_drafts(Some("root-a"))[0].upload.key, 13);
    }

    #[test]
    fn voice_faces_levels_badges_and_playback_follow_the_current_account_and_call() {
        let api = Api::new("http://127.0.0.1:9").unwrap();
        let host = WinHost {
            hwnd: 0,
            requests: Arc::default(),
        };
        let voice = Voice::new(
            api.base().clone(),
            caper_client::voice::Repaint::new(|_| {}),
        );
        let mut live = Live::fresh(
            Worker::new(api, host.clone()),
            caper_client::media::Media::new(None, Arc::new(|| {})),
            Arc::default(),
            host,
            1,
            voice,
            crate::settings::preferences::Preferences::load(None),
        );
        live.token = Some("fixture".into());
        live.account_epoch = 17;
        live.account_name = "My saved name".into();
        let call = CallContext {
            channel_id: "room".into(),
            channel_name: "Room".into(),
            space_name: "Space".into(),
        };
        live.voice.active_space = Some("space".into());
        let mut out = Vec::new();
        live.handle(
            Event::VoiceActivityLoaded {
                epoch: 16,
                result: Ok(vec!["space".into()]),
            },
            &mut out,
        );
        assert_eq!(
            live.voice_badge("space"),
            None,
            "a former account's answer is ignored"
        );
        live.handle(
            Event::VoiceActivityLoaded {
                epoch: 17,
                result: Ok(vec!["space".into(), "elsewhere".into()]),
            },
            &mut out,
        );
        for phase in [
            Phase::Idle,
            Phase::Joining(call.clone()),
            Phase::Reconnecting(call.clone()),
            Phase::Failed(call.clone()),
        ] {
            live.voice.state.phase = phase;
            assert_eq!(live.voice_badge("space"), Some(false));
        }
        live.voice.state.phase = Phase::Connected(call);
        live.handle(
            Event::VoiceActivityLoaded {
                epoch: 17,
                result: Err("offline".into()),
            },
            &mut out,
        );
        assert_eq!(
            live.voice_badge("space"),
            Some(true),
            "the local connection does not depend on polling"
        );
        assert_eq!(
            live.voice_badge("elsewhere"),
            None,
            "failed polls clear stale activity"
        );
        live.voice.self_id = "self".into();
        live.voice.state.audio.muted = true;
        live.voice.participants = serde_json::from_value(serde_json::json!([
            {"id":"self","name":"Old name","muted":false,"deafened":false,"tracks":[]},
            {"id":"other","name":"Other","avatarId":4,"avatarAsset":"picture","avatarUrl":"https://example.invalid/picture","muted":false,"deafened":true,"tracks":[]}
        ])).unwrap();
        let people = live.voice_people("room");
        assert_eq!(people[0].name, "My saved name");
        assert!(people[0].muted, "local mute wins over the delayed roster");
        assert_eq!(people[1].avatar_asset.as_deref(), Some("picture"));
        assert!(people[1].deafened);
        live.rosters
            .insert("spectating".into(), (people.clone(), None));
        live.voice.activity.local = Some(Instant::now());
        live.voice
            .activity
            .participants
            .insert("other".into(), Instant::now());
        assert!(!live.voice_speaking("room", &people[0]));
        assert!(live.voice_speaking("room", &people[1]));
        assert!(
            !live.voice_speaking("spectating", &people[1]),
            "spectator identities don't imply audio levels"
        );
        live.participant_playback("other", 137, true);
        live.participant_playback("self", 0, true);
        assert_eq!(live.voice.playback("self").gain_percent, 100);
        assert!(!live.voice.playback("self").muted);
        assert_eq!(live.voice.playback("other").gain_percent, 137);
        assert!(live.voice.playback("other").muted);
        assert!(
            !live.voice_people("room")[1].muted,
            "Mute for me never changes their microphone"
        );
        live.voice.participants.reverse();
        assert_eq!(live.voice.playback("other").gain_percent, 137);
        live.participant_playback("other", 999, false);
        assert_eq!(live.voice.playback("other").gain_percent, 200);
        assert!(!live.voice.playback("other").muted);
        live.leave_voice();
        assert_eq!(live.voice.playback("other").gain_percent, 100);
        assert_eq!(live.voice_badge("space"), None);
    }

    #[test]
    fn stopped_voice_sends_separately_only_when_enabled_and_can_be_discarded() {
        use caper_client::uploads::{Body, Prepared, VoiceUpload};
        let api = Api::new("http://127.0.0.1:9").unwrap();
        let host = WinHost {
            hwnd: 0,
            requests: Arc::default(),
        };
        let voice = Voice::new(
            api.base().clone(),
            caper_client::voice::Repaint::new(|_| {}),
        );
        let mut live = Live::fresh(
            Worker::new(api, host.clone()),
            caper_client::media::Media::new(None, Arc::new(|| {})),
            Arc::default(),
            host,
            1,
            voice,
            crate::settings::preferences::Preferences::load(None),
        );
        live.token = Some("fixture-token".into());
        live.chat_token = Some("fixture-chat".into());
        live.channel = Some("general".into());
        live.uploads = Some(Default::default());
        let prepared = Arc::new(Prepared {
            name: "Voice message.m4a".into(),
            content_type: "audio/mp4".into(),
            kind: core::AttachmentKind::Audio,
            source_size: 1,
            size: 1,
            body: Body::Memory(Arc::from([0])),
            width: None,
            height: None,
            duration_ms: Some(2000),
            preview: None,
            thumbnail: None,
            voice: Some(VoiceUpload { waveform: None }),
        });
        assert!(!live.stage_voice(prepared.clone(), None).unwrap());
        assert_eq!(live.open_drafts().len(), 1, "the default waits for Send");
        let staged = live.open_drafts()[0].upload.key;
        live.remove_draft(staged);
        let manual = caper_client::drafts::Upload::picked(
            100,
            "general".into(),
            None,
            "keep.txt".into(),
            None,
        );
        live.drafts.push(crate::uploads::Draft::new(manual));
        live.preferences.set("voice-send-on-stop-v1", "true".into());
        assert!(
            live.stage_voice(prepared.clone(), Some("quoted-message".into()))
                .unwrap()
        );
        assert_eq!(live.visible_drafts().len(), 2);
        assert_eq!(
            live.open_drafts()
                .iter()
                .map(|d| d.upload.source_name.as_str())
                .collect::<Vec<_>>(),
            ["keep.txt"]
        );
        let outgoing = live.visible_drafts()[1].upload.key;
        let cancelled = live.visible_drafts()[1].upload.cancel.clone();
        live.remove_draft(outgoing);
        assert!(cancelled.load(std::sync::atomic::Ordering::Relaxed));
        assert_eq!(live.visible_drafts().len(), 1);
        live.preferences
            .set("voice-send-on-stop-v1", "false".into());
        assert!(!live.stage_voice(prepared, None).unwrap());
        assert_eq!(live.open_drafts().len(), 2, "turning it off stages again");
        assert!(
            live.voice_note_blocked().is_some(),
            "one staged recording per message"
        );
    }

    fn core_message(extra: serde_json::Value) -> core::Message {
        let mut m = serde_json::json!({
            "id": "b00000000000001",
            "channelId": "general",
            "seq": "1",
            "author": { "id": "member000002", "name": "Alex", "isGuest": false },
            "content": { "version": 1, "type": "text", "text": "hello **there**" },
            "clientMessageId": "00000000-0000-4000-9000-000000000001",
            "createdAt": "2026-10-01T09:00:00Z",
        });
        for (k, v) in extra.as_object().unwrap() {
            m[k] = v.clone();
        }
        serde_json::from_value(m).unwrap()
    }

    #[test]
    fn up_edits_your_newest_live_message_in_the_composers_conversation() {
        let me = "member000001";
        let n = |k: u32, extra: serde_json::Value| {
            let mut m = serde_json::json!({
                "id": format!("b0000000000000{k}"), "seq": k.to_string(),
                "author": { "id": me, "name": "Me", "isGuest": false },
                "clientMessageId": format!("00000000-0000-4000-9000-00000000000{k}"),
            });
            for (key, v) in extra.as_object().unwrap() {
                m[key] = v.clone();
            }
            core_message(m)
        };
        let root = n(1, serde_json::json!({}));
        let messages = [
            root.clone(),
            n(
                2,
                serde_json::json!({ "threadRootId": root.id, "broadcast": true }),
            ),
            // Only the thread shows it.
            n(3, serde_json::json!({ "threadRootId": root.id })),
            n(
                4,
                serde_json::json!({ "author": { "id": "member000002", "name": "Alex", "isGuest": false } }),
            ),
            n(
                5,
                serde_json::json!({ "deletedAt": "2026-10-01T09:05:00Z" }),
            ),
            n(
                6,
                serde_json::json!({ "forward": { "seq": "9", "message": null } }),
            ),
        ];
        let id = |m: Option<&core::Message>| m.map(|m| m.id.clone());
        assert_eq!(
            id(last_editable(&messages, me, None)),
            Some(messages[1].id.clone())
        );
        assert_eq!(
            id(last_editable(&messages, me, Some(root.id.as_str()))),
            Some(messages[2].id.clone())
        );
        // Someone else's newest message is theirs to edit, not yours.
        assert_eq!(
            id(last_editable(&messages, "member000002", None)),
            Some(messages[3].id.clone())
        );
        assert_eq!(
            id(last_editable(&messages, me, Some(messages[3].id.as_str()))),
            None
        );
        assert_eq!(id(last_editable(&messages[4..], me, None)), None);
    }

    #[test]
    fn opening_an_old_thread_reply_keeps_recent_replies_and_stops_on_missing_targets() {
        let api = Api::new("http://127.0.0.1:9").unwrap();
        let host = WinHost {
            hwnd: 0,
            requests: Arc::default(),
        };
        let voice = Voice::new(
            api.base().clone(),
            caper_client::voice::Repaint::new(|_| {}),
        );
        let mut live = Live::fresh(
            Worker::new(api, host.clone()),
            caper_client::media::Media::new(None, Arc::new(|| {})),
            Arc::default(),
            host,
            1,
            voice,
            crate::settings::preferences::Preferences::load(None),
        );
        live.channel = Some("general".into());
        let root = core_message(serde_json::json!({}));
        let older = core_message(serde_json::json!({
            "id": "b00000000000002", "seq": "20", "threadRootId": root.id,
            "clientMessageId": "00000000-0000-4000-9000-000000000002"
        }));
        let recent = core_message(serde_json::json!({
            "id": "b00000000000003", "seq": "90", "threadRootId": root.id,
            "clientMessageId": "00000000-0000-4000-9000-000000000003"
        }));
        let deliver = |live: &mut Live, messages: Vec<core::Message>, has_more| {
            let mut updates = Vec::new();
            live.handle(
                Event::ThreadLoaded {
                    generation: live.generation,
                    request: live.thread.as_ref().unwrap().request,
                    channel: "general".into(),
                    root: root.id.clone(),
                    result: Ok(core::ThreadHistory {
                        root: root.clone(),
                        messages,
                        cursor: "90".into(),
                        has_more,
                    }),
                },
                &mut updates,
            );
            updates
        };
        live.open_thread_at(&root.id, &older.id);
        assert_eq!(live.take_thread_focus(), None, "wait for history");
        deliver(&mut live, vec![recent.clone()], true);
        assert_eq!(
            live.take_thread_focus(),
            None,
            "the latest page is not the target"
        );
        deliver(&mut live, vec![older.clone()], true);
        assert_eq!(live.take_thread_focus().as_deref(), Some(older.id.as_str()));
        assert_eq!(live.take_thread_focus(), None, "focus is consumed once");
        let (view, _, _) = live.thread_view().unwrap();
        assert_eq!(
            view.messages
                .iter()
                .map(|m| m.id.as_str())
                .collect::<Vec<_>>(),
            [root.id.as_str(), older.id.as_str(), recent.id.as_str()]
        );

        live.open_thread_at(&root.id, "b00000000000004");
        deliver(&mut live, vec![older], true);
        assert!(
            live.thread.as_ref().unwrap().error.is_some(),
            "a repeated cursor stops automatic paging"
        );
        assert_eq!(live.take_thread_focus(), None);
        live.retry_thread();
        let updates = deliver(&mut live, Vec::new(), false);
        assert_eq!(live.take_thread_focus(), None);
        assert!(
            updates.iter().any(|u| matches!(u, Update::Warning(_))),
            "report an unavailable reply in the same update, not on a later wake"
        );
    }

    #[test]
    fn opening_a_conversation_shows_its_existing_pins() {
        let api = Api::new("http://127.0.0.1:9").unwrap();
        let host = WinHost {
            hwnd: 0,
            requests: Arc::default(),
        };
        let voice = Voice::new(
            api.base().clone(),
            caper_client::voice::Repaint::new(|_| {}),
        );
        let mut live = Live::fresh(
            Worker::new(api, host.clone()),
            caper_client::media::Media::new(None, Arc::new(|| {})),
            Arc::default(),
            host,
            1,
            voice,
            crate::settings::preferences::Preferences::load(None),
        );
        let pinned = serde_json::json!({
            "id": "b00000000000001", "channelId": "general", "seq": "1",
            "author": { "id": "member000002", "name": "Alex", "isGuest": false },
            "content": { "version": 1, "type": "text", "text": "pinned before opening" },
            "clientMessageId": "00000000-0000-4000-9000-000000000001",
            "createdAt": "2026-10-01T09:00:00Z",
            "pin": {
                "author": { "id": "member000001", "name": "Maya", "isGuest": false },
                "createdAt": "2026-10-01T09:05:00Z"
            },
            "pinSeq": "2",
        });
        let history: core::History = serde_json::from_value(serde_json::json!({
            "messages": [pinned],
            "pinnedMessages": [pinned],
            "cursor": "2",
            "hasMore": false,
            "space": { "id": "", "name": "Direct messages" },
            "channel": { "id": "general", "name": "general" },
        }))
        .unwrap();
        let mut updates = Vec::new();
        live.handle(
            Event::NavigationPrepared {
                generation: live.generation,
                navigation: live.navigation,
                result: Ok(caper_client::worker::PreparedNavigation {
                    detail: None,
                    conversation: Some((history, Err("no session in this test".into()))),
                }),
            },
            &mut updates,
        );
        let (pins, _) = live.pinned_view().unwrap();
        assert_eq!(
            pins.messages
                .iter()
                .map(|m| m.id.as_str())
                .collect::<Vec<_>>(),
            ["b00000000000001"],
            "pins made before opening the conversation are listed"
        );
    }

    #[test]
    fn space_with_no_joined_channels_still_opens_and_membership_refresh_syncs_rail() {
        let api = Api::new("http://127.0.0.1:9").unwrap();
        let host = WinHost {
            hwnd: 0,
            requests: Arc::default(),
        };
        let voice = Voice::new(
            api.base().clone(),
            caper_client::voice::Repaint::new(|_| {}),
        );
        let mut live = Live::fresh(
            Worker::new(api, host.clone()),
            caper_client::media::Media::new(None, Arc::new(|| {})),
            Arc::default(),
            host,
            1,
            voice,
            crate::settings::preferences::Preferences::load(None),
        );
        let alpha: core::Space = serde_json::from_value(serde_json::json!({
            "id": "space0000001", "name": "Alpha", "ownerId": "owner0000001"
        }))
        .unwrap();
        let beta: core::Space = serde_json::from_value(serde_json::json!({
            "id": "space0000002", "name": "Beta", "ownerId": "owner0000002"
        }))
        .unwrap();
        live.spaces = Some(core::Spaces {
            spaces: vec![alpha.clone()],
            invitations: vec![beta.clone()],
            limits: None,
        });
        live.invitations = vec![beta.clone()];
        live.membership_request = 1;
        live.membership_pending = true;

        // Accepting the invitation on mobile moves Beta from invitations to spaces.
        let mut updates = Vec::new();
        live.handle(
            Event::MembershipRefreshed {
                epoch: live.account_epoch,
                request: 1,
                revision: live.order_revision,
                navigation: live.navigation,
                result: Ok((
                    core::Spaces {
                        spaces: vec![alpha, beta.clone()],
                        invitations: Vec::new(),
                        limits: None,
                    },
                    None,
                )),
            },
            &mut updates,
        );
        assert!(
            updates.iter().any(|u| matches!(
                u,
                Update::Spaces(s) if s.1 == ["space0000001", "space0000002"]
            )),
            "new space accepted on another device must appear in the rail"
        );
        assert!(live.invitations.is_empty());

        // Opening Beta when it has no joined channels still loads the space.
        let detail: core::SpaceDetail = serde_json::from_value(serde_json::json!({
            "space": { "id": "space0000002", "name": "Beta", "ownerId": "owner0000002" },
            "channels": [
                { "id": "chan00000001", "spaceId": "space0000002", "name": "lounge", "private": false, "joined": false }
            ],
            "members": []
        }))
        .unwrap();
        updates.clear();
        live.handle(
            Event::NavigationPrepared {
                generation: live.generation,
                navigation: live.navigation,
                result: Ok(caper_client::worker::PreparedNavigation {
                    detail: Some(detail),
                    conversation: None,
                }),
            },
            &mut updates,
        );
        assert!(
            !updates.iter().any(|u| matches!(u, Update::Failed(_))),
            "opening a space without joined channels must not fail"
        );
        let loaded = updates
            .iter()
            .find_map(|u| match u {
                Update::Loaded(loaded) => Some(loaded),
                _ => None,
            })
            .expect("empty space emits Update::Loaded");
        assert_eq!(live.detail_space_id(), Some("space0000002"));
        assert!(!loaded.0.has_conversation());
        assert_eq!(loaded.0.space, 1);
        assert_eq!(loaded.0.empty_text().0, Some("No joined channels"));
    }

    #[test]
    fn hidden_channels_leave_the_list_and_their_category_counts_but_the_open_one_stays() {
        let spaces = core::Spaces {
            spaces: Vec::new(),
            invitations: Vec::new(),
            limits: None,
        };
        let channel = |id: &str, category: Option<&str>| {
            serde_json::json!({
                "id": id, "spaceId": "s", "name": id, "private": false, "categoryId": category
            })
        };
        let detail: core::SpaceDetail = serde_json::from_value(serde_json::json!({
            "space": {"id": "s", "name": "Studio", "ownerId": "owner"},
            "channels": [
                channel("general", None),
                channel("random", None),
                channel("clips", Some("media")),
                channel("music", Some("media")),
            ],
            "categories": [{"id": "media", "name": "Media"}],
            "members": []
        }))
        .unwrap();
        let hidden: HashSet<String> = ["random", "clips", "music"].map(String::from).into();
        let list = |open: &str| {
            let (c, ids) = conversation(
                &spaces,
                Some(&detail),
                Some(open),
                &[],
                None,
                false,
                None,
                None,
                &[],
                &hidden,
            );
            let names: Vec<String> = c.channels.iter().map(|c| c.name.clone()).collect();
            assert_eq!(names, ids.channels);
            let counts: Vec<usize> = c.categories.iter().map(|k| k.count).collect();
            (ids.channels, counts, c.channel)
        };
        // An emptied category stays, with none in it.
        assert_eq!(list("general"), (vec!["general".to_owned()], vec![0], 0));
        // The open channel shows though muted, in its place.
        assert_eq!(
            list("music"),
            (vec!["general".to_owned(), "music".to_owned()], vec![1], 1)
        );
        let (all, ..) = conversation(
            &spaces,
            Some(&detail),
            Some("general"),
            &[],
            None,
            false,
            None,
            None,
            &[],
            &HashSet::new(),
        );
        assert_eq!(all.channels.len(), 4);
    }

    #[test]
    fn no_space_can_show_an_empty_account_or_a_direct_without_stale_channels() {
        let spaces = core::Spaces {
            spaces: Vec::new(),
            invitations: Vec::new(),
            limits: None,
        };
        let (empty, ids) = conversation(
            &spaces,
            None,
            None,
            &[],
            None,
            false,
            None,
            None,
            &[],
            &HashSet::new(),
        );
        assert!(empty.spaces.is_empty() && empty.channels.is_empty() && empty.members.is_empty());
        assert!(!empty.has_conversation());
        assert_eq!(ids.open, None);
        assert_eq!(empty.empty_text().0, Some("Start a conversation"));

        let message = core_message(serde_json::json!({ "channelId": "dm" }));
        let (direct, ids) = conversation(
            &spaces,
            None,
            Some("dm"),
            &[message],
            Some("owner0000001"),
            false,
            None,
            Some(model::Direct {
                name: "Alex".into(),
                own: false,
                note: "".into(),
            }),
            &[],
            &HashSet::new(),
        );
        assert!(direct.has_conversation());
        assert!(direct.spaces.is_empty() && direct.channels.is_empty());
        assert_eq!(direct.listed_members, 0);
        assert_eq!(direct.title(), "Alex");
        assert_eq!(ids.open.as_deref(), Some("dm"));
        assert_eq!(direct.members[direct.messages[0].author].name, "Alex");
    }

    #[test]
    fn link_cards_and_picker_gifs_reach_the_row_until_it_is_deleted() {
        let content = serde_json::json!({
            "version": 1, "type": "text", "text": "look https://a.test/x",
            "gif": {
                "provider": "klipy", "kind": "gif", "slug": "wave", "title": "Wave",
                "width": 200, "height": 100,
                "gif": "https://static.klipy.com/wave.gif",
                "still": "https://static.klipy.com/wave.jpg",
            },
            "embeds": [{
                "version": 1, "url": "https://a.test/x",
                "site": { "name": "A", "domain": "a.test" },
                "blocks": [{ "type": "title", "text": "A page" }],
            }],
        });
        let row = message(
            &core_message(serde_json::json!({ "content": content })),
            0,
            false,
            None,
        );
        assert_eq!(row.embeds.len(), 1);
        assert_eq!(row.embeds[0].url, "https://a.test/x");
        let [gif] = row.attachments.as_slice() else {
            panic!("the GIF shows as one image: {:?}", row.attachments);
        };
        assert_eq!(
            gif.url.as_deref(),
            Some("https://static.klipy.com/wave.gif")
        );
        assert_eq!(gif.content_type, "image/gif");
        assert_eq!(gif.name, "Wave");

        let original = core_message(serde_json::json!({ "id": "original", "content": content }));
        let mut wrapper = core_message(serde_json::json!({
            "forward": { "seq": "9", "message": original },
        }));
        let shown = message(&wrapper, 0, false, None);
        assert!(
            shown.attachments.is_empty(),
            "the wrapper keeps its own media separate"
        );
        let forward = shown.forward.unwrap();
        assert_eq!(forward.seq, "9");
        let source = forward.message.unwrap();
        assert_eq!(source.id, "original");
        assert_eq!(source.content.gif.unwrap().title, "Wave");
        wrapper.forward.as_mut().unwrap().message = None;
        assert!(
            message(&wrapper, 0, false, None)
                .forward
                .unwrap()
                .message
                .is_none(),
            "unavailable is still a card"
        );
        wrapper.deleted_at = Some("2026-10-01T09:10:00Z".into());
        assert!(
            message(&wrapper, 0, false, None).forward.is_none(),
            "deleting the wrapper hides its forward"
        );

        let deleted = core_message(serde_json::json!({
            "content": content, "deletedAt": "2026-10-01T09:10:00Z",
        }));
        let row = message(&deleted, 0, false, None);
        assert!(row.embeds.is_empty() && row.attachments.is_empty());
    }

    #[test]
    fn dates_divide_the_first_message_and_each_new_day_and_end_groups() {
        let at =
            |id: &str, time: &str| core_message(serde_json::json!({ "id": id, "createdAt": time }));
        let mut ids = Ids::default();
        let first = ids.place(&at("a", "2026-10-01T12:00:00Z")).unwrap();
        let same_day = ids.place(&at("b", "2026-10-01T12:02:00Z")).unwrap();
        let next_day = ids.place(&at("c", "2026-10-02T12:03:00Z")).unwrap();
        assert!(first.2.is_some() && !first.1);
        assert!(
            same_day.2.is_none() && same_day.1,
            "same author and day groups"
        );
        let label = next_day.2.expect("a new day gets a divider");
        assert!(label.contains("October 2, 2026"), "{label}");
        assert!(!next_day.1, "a divider ends the group");
        assert!(ids.place(&at("c", "2026-10-02T12:03:00Z")).is_none());
    }

    #[test]
    fn a_sent_message_takes_over_its_pending_row_once() {
        let mut ids = Ids::default();
        ids.place(&core_message(serde_json::json!({ "id": "a" })))
            .unwrap();
        let client = "00000000-0000-4000-9000-00000000000b";
        ids.place(&core_message(serde_json::json!({ "id": client })))
            .unwrap();
        assert!(ids.confirm(client, "b"));
        assert_eq!(ids.rows.get("b"), Some(&1));
        assert!(!ids.rows.contains_key(client));
        // The gateway's copy of the same message adds no second row.
        let echo = core_message(serde_json::json!({ "id": "b", "clientMessageId": client }));
        assert!(ids.place(&echo).is_none());
        assert!(!ids.confirm(client, "b"));
        // Someone else's message has no pending row to take over.
        assert!(!ids.confirm("00000000-0000-4000-9000-00000000000c", "c"));
    }

    #[test]
    fn call_records_are_compact_ungrouped_rows_without_actions() {
        let at = |id: &str, time: &str, call: serde_json::Value| {
            core_message(
                serde_json::json!({ "id": id, "createdAt": time, "call": call,
                "reactions": [{ "emoji": "👍", "authorIds": ["member000002"] }] }),
            )
        };
        let open = at(
            "b",
            "2026-10-01T12:01:00Z",
            serde_json::json!({ "endedAt": null }),
        );
        let mut ids = Ids::default();
        ids.place(&at("a", "2026-10-01T12:00:00Z", serde_json::Value::Null))
            .unwrap();
        assert!(!ids.place(&open).unwrap().1, "a call never joins a group");
        let after = ids
            .place(&at("c", "2026-10-01T12:02:00Z", serde_json::Value::Null))
            .unwrap();
        assert!(!after.1, "the row after a call starts a new group");
        let row = message(&open, 0, true, Some("member000001"));
        let call = row.call.as_ref().unwrap();
        assert_eq!(call.text(), "Alex started a call.");
        assert!(!row.grouped && row.reactions.is_empty());
        let ended = at(
            "b",
            "2026-10-01T12:01:00Z",
            serde_json::json!({ "endedAt": "2026-10-01T12:03:30Z", "answered": false }),
        );
        let missed = message(&ended, 0, false, Some("member000001"));
        assert_eq!(missed.call.unwrap().text(), "You missed a call from Alex.");
        let own = message(&ended, 0, false, Some("member000002"));
        assert_eq!(own.call.unwrap().text(), "Alex started a call. No answer.");
        assert!(last_editable([&ended], "member000002", None).is_none());
    }

    #[test]
    fn rows_show_reactions_edits_deletions_replies_and_threads_as_egui_does() {
        let reacted = core_message(serde_json::json!({ "reactions": [
            { "emoji": "👍", "authorIds": ["member000002", "owner0000001"] },
            { "emoji": "🎉", "authorIds": ["member000002"] },
        ]}));
        let row = message(&reacted, 0, false, Some("owner0000001"));
        let chips: Vec<_> = row
            .reactions
            .iter()
            .map(|r| (r.emoji.as_str(), r.count, r.mine))
            .collect();
        assert_eq!(chips, [("👍", 2, true), ("🎉", 1, false)]);
        assert!(!row.time.contains("edited") && !row.edited_inline && !row.deleted);
        assert!(
            row != message(&reacted, 0, false, Some("member000003")),
            "mine changes the row"
        );

        let edited = core_message(serde_json::json!({
            "revision": 2, "editedAt": "2026-10-01T09:05:00Z", "editSeq": "2",
        }));
        assert!(message(&edited, 0, false, None).time.ends_with(" (edited)"));
        let grouped = message(&edited, 0, true, None);
        assert!(grouped.edited_inline && !grouped.time.contains("edited"));

        let deleted = core_message(serde_json::json!({
            "revision": 2, "editedAt": "2026-10-01T09:05:00Z", "editSeq": "2",
            "deletedAt": "2026-10-01T09:05:00Z",
            "content": { "version": 1, "type": "text", "text": "" },
            "reactions": [{ "emoji": "👍", "authorIds": ["member000002"] }],
        }));
        let row = message(&deleted, 0, false, None);
        assert!(row.deleted && row.reactions.is_empty() && !row.time.contains("edited"));
        assert!(row.reply.is_none() && row.thread_replies.is_none() && !row.thread_context);

        let quoted = |extra: serde_json::Value| {
            let mut reply = serde_json::json!({
                "id": "b00000000000002",
                "author": { "id": "member000001", "name": "Maya", "isGuest": false },
                "text": "short",
                "fullText": "the whole original",
                "hasAttachments": false,
            });
            for (k, v) in extra.as_object().unwrap() {
                reply[k] = v.clone();
            }
            message(
                &core_message(serde_json::json!({ "replyTo": reply })),
                0,
                false,
                None,
            )
            .reply
            .unwrap()
        };
        let reply = quoted(serde_json::json!({}));
        assert_eq!(
            (reply.author.name.as_str(), reply.text.as_str()),
            ("Maya", "the whole original")
        );
        assert!(
            quoted(serde_json::json!({ "deleted": true, "text": "", "fullText": null })).deleted
        );
        assert_eq!(
            quoted(serde_json::json!({ "text": "", "fullText": null })).text,
            "Message"
        );

        let root = core_message(serde_json::json!({
            "thread": { "replyCount": 2, "participants": [], "seq": "5" },
        }));
        assert_eq!(message(&root, 0, false, None).thread_replies, Some(2));
        let pin = |by: &str| {
            core_message(serde_json::json!({ "pin": {
                "author": { "id": by, "name": "Alex", "isGuest": false },
                "createdAt": "2026-10-01T09:01:00Z",
            }}))
        };
        let me = Some("owner0000001");
        assert_eq!(
            message(&pin("owner0000001"), 0, false, me)
                .pinned_by
                .as_deref(),
            Some("you")
        );
        assert_eq!(
            message(&pin("member000002"), 0, false, me)
                .pinned_by
                .as_deref(),
            Some("Alex")
        );
        let broadcast = core_message(serde_json::json!({
            "threadRootId": "b00000000000009", "broadcast": true,
        }));
        let shared = message(&broadcast, 0, false, None);
        assert!(shared.thread_context && shared.thread_replies.is_none());
        assert!(
            matches!(&row.spans[..], [Span::Rich { text, style: crate::formatting::ITALIC, .. }] if text == "This message was deleted.")
        );
    }
    fn shown(spans: &[Span]) -> Vec<(String, bool, bool, Option<String>)> {
        spans
            .iter()
            .map(|s| match s {
                Span::Rich {
                    text, style, href, ..
                } => (
                    text.clone(),
                    style & crate::formatting::BOLD != 0,
                    style & crate::formatting::ITALIC != 0,
                    href.clone(),
                ),
                _ => panic!("live messages are rich runs"),
            })
            .collect()
    }

    #[test]
    fn styles_and_links_split_into_runs_without_their_markers() {
        let runs = shown(&spans("**see https://caper.chat/x** and _this_", &[]));
        let text: String = runs.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(text, "see https://caper.chat/x and this");
        let link = runs.iter().find(|r| r.3.is_some()).expect("a link run");
        assert_eq!(link.0, "https://caper.chat/x");
        assert!(link.1, "the link keeps the bold around it");
        assert!(runs.iter().any(|r| r.0 == "this" && r.2 && !r.1));
        assert!(runs.iter().any(|r| r.0 == "see " && r.1 && r.3.is_none()));
    }

    #[test]
    fn every_style_bit_reaches_its_run() {
        use crate::formatting::{QUOTE, SPOILER, STRIKETHROUGH, UNDERLINE};
        let runs: Vec<(String, i32)> = spans("__u__ ~~s~~ ||x||\n> q", &[])
            .into_iter()
            .map(|s| match s {
                Span::Rich { text, style, .. } => (text, style),
                _ => panic!("live messages are rich runs"),
            })
            .collect();
        for (text, style) in [
            ("u", UNDERLINE),
            ("s", STRIKETHROUGH),
            ("x", SPOILER),
            ("q", QUOTE),
        ] {
            assert!(runs.contains(&(text.to_owned(), style)), "{text}: {runs:?}");
        }
    }

    #[test]
    fn resolved_mentions_become_pills_and_unresolved_ones_stay_text() {
        let maya = core::Mention {
            kind: "user".into(),
            id: Some("member000001".into()),
            username: Some("maya".into()),
            color: None,
        };
        let text = "hi @maya and @nobody, see **@maya's** https://x.example";
        let pills: Vec<String> = spans(text, std::slice::from_ref(&maya))
            .into_iter()
            .filter_map(|s| match s {
                Span::Rich {
                    text,
                    mention: true,
                    ..
                } => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(pills, ["@maya", "@maya"]);
    }

    #[test]
    fn inline_code_and_fenced_blocks_suppress_mentions_and_highlight() {
        let maya = core::Mention {
            kind: "user".into(),
            id: Some("member000001".into()),
            username: Some("maya".into()),
            color: None,
        };
        let inline = spans(
            "use `@maya` and `https://x.example`",
            std::slice::from_ref(&maya),
        );
        assert!(inline.iter().all(|s| !matches!(
            s,
            Span::Rich { mention: true, .. } | Span::Rich { href: Some(_), .. }
        )));
        let block = spans("```rust\nfn main() {}\n```", &[]);
        assert!(
            block
                .iter()
                .any(|s| matches!(s, Span::CodeBlock { text, token: 255 } if text == "Rust\n"))
        );
        assert!(
            block
                .iter()
                .any(|s| matches!(s, Span::CodeBlock { text, token: 1 } if text == "fn"))
        );
    }
}
