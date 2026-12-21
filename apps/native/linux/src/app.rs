//! The window's state and the worker events that change it.
//!
//! Widgets are built once (`ui`) and stay alive; worker events update the
//! state, then only the widgets whose content changed. The message lists are
//! `GtkListView`s over `GListStore`s that receive row diffs, so unchanged rows
//! keep their items and widgets.

use crate::host::{Signal, Wakes};
use crate::images::{Avatar, AvatarView, GroupAvatarView, Icon, Images};
use crate::rows::{self, Action, Row};
use crate::ui::{Ui, label};
use crate::uploads::{ChipAction, DraftFile};
use caper_client::Host;
use caper_client::api::Api;
use caper_client::gateway::{GatewayEvent, ProfileEvent};
use caper_client::mentions;
use caper_client::model::{
    Account, Apply, ChatSession, DirectConversation, DirectStatus, Message, MessageReply, Space,
    SpaceDetail, Spaces, Timeline,
};
use caper_client::notifications::{Scope, Status};
use caper_client::permissions;
use caper_client::reactions::Reacted;
use caper_client::saved_drafts::{SavedDrafts, thread_key};
use caper_client::sign_in::{
    MAX_RESENDS, RESEND_COOLDOWN, limit_hint, limit_wait, resend_countdown, resend_wait_for,
};
use caper_client::worker::{
    AccountOperation, AccountResult, AdminOperation, Command, Event, Worker, current,
};
use gtk::{gdk, gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

#[path = "account.rs"]
mod account;
#[path = "admin.rs"]
mod admin;
#[path = "audio.rs"]
mod audio;
#[path = "background.rs"]
mod background;
#[path = "bench.rs"]
mod bench;
#[path = "call.rs"]
mod call;
#[path = "context.rs"]
mod context;
#[path = "editor.rs"]
mod editor;
#[path = "emoji.rs"]
mod emoji;
#[path = "feedback.rs"]
mod feedback;
#[path = "forward.rs"]
mod forward;
#[path = "gifs.rs"]
mod gifs;
#[path = "group.rs"]
mod group;
#[path = "history.rs"]
mod history;
#[path = "inbox.rs"]
mod inbox;
#[path = "inbox_files.rs"]
mod inbox_files;
#[path = "jump.rs"]
mod jump;
#[path = "members.rs"]
mod members;
#[path = "narrow.rs"]
mod narrow;
#[path = "notify.rs"]
mod notify;
#[path = "official.rs"]
mod official;
#[path = "panes.rs"]
mod panes;
#[path = "picture.rs"]
mod picture;
#[path = "profile.rs"]
mod profile;
#[path = "rail_drag.rs"]
mod rail_drag;
#[path = "reactors.rs"]
mod reactors;
#[path = "recording.rs"]
pub(crate) mod recording;
#[path = "requests.rs"]
mod requests;
#[path = "roles.rs"]
mod roles;
#[path = "scheduling.rs"]
mod scheduling;
#[path = "screens.rs"]
mod screens;
#[path = "search.rs"]
mod search;
#[path = "settings.rs"]
pub(crate) mod settings;
#[path = "switcher.rs"]
mod switcher;
#[path = "unread_banner.rs"]
mod unread_banner;
#[path = "updates.rs"]
mod updates;

const STYLE: &str = include_str!("style.css");
/// Others' typing shows this long after their last update (desktop's).
const TYPING_SHOWN: Duration = Duration::from_secs(6);
/// Your typing is re-announced this often while you type, and ends this
/// long after your last keystroke.
const TYPING_PULSE: Duration = Duration::from_secs(2);
const TYPING_IDLE: Duration = Duration::from_secs(3);

/// A widget of GType `class` with the accessible name `name`. gtk4-rs binds
/// `gtk_accessible_update_property` only from GTK 4.10 (`v4_10`), so this uses
/// GtkBuilder's `<accessibility>` element, which GTK 4.0 already reads.
pub fn named<T: IsA<glib::Object>>(class: &str, name: &str) -> T {
    let xml = format!(
        "<interface><object class=\"{class}\" id=\"widget\"><accessibility><property name=\"label\">{}</property></accessibility></object></interface>",
        glib::markup_escape_text(name)
    );
    gtk::Builder::from_string(&xml)
        .object("widget")
        .expect("a GTK widget class")
}

/// Shows `text` on a `named` button, keeping its accessible name, which
/// `set_label` would replace with the text.
pub fn show_text(button: &gtk::Button, text: &str) {
    button.set_child(Some(&gtk::Label::new(Some(text))));
    button.add_css_class("text-button");
}

/// Gives an existing widget the accessible name `name`, the same way: a
/// template's `<accessibility>` element applied to it.
pub fn rename(widget: &gtk::Widget, name: &str) {
    let label = glib::markup_escape_text(name);
    apply_accessibility(
        widget,
        &format!("<property name=\"label\">{label}</property>"),
    );
}

/// Tells assistive technology whether a disclosure button's section is open,
/// the same way (`gtk_accessible_update_state` is bound only from GTK 4.10).
pub fn set_expanded(widget: &gtk::Widget, open: bool) {
    apply_accessibility(widget, &format!("<state name=\"expanded\">{open}</state>"));
}

/// Applies accessible properties or states (`inner`, a template's
/// `<accessibility>` contents) to an existing widget.
pub fn apply_accessibility(widget: &gtk::Widget, inner: &str) {
    let class = widget.type_();
    let parent = class.parent().unwrap_or(gtk::Widget::static_type());
    let xml = format!(
        "<interface><template class=\"{}\" parent=\"{}\"><accessibility>{inner}</accessibility></template></interface>",
        class.name(),
        parent.name(),
    );
    if let Err(error) = gtk::Builder::new().extend_with_template(widget, class, &xml) {
        eprintln!("caper: could not update a widget's accessibility: {error}");
    }
}

/// Direct messages rows that aren't DMs: your notes before they exist, and
/// New message. Neither is a valid conversation id.
const SELF_NOTES: &str = "\u{0}self-notes";
const NEW_MESSAGE: &str = "\u{0}new-message";
/// Category ids this client keeps collapsed in the sidebar, across spaces
/// and runs (web's `caper:collapsed-categories`).
const COLLAPSED_CATEGORIES: &str = "collapsed-categories";

fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

/// `gtk_list_box_remove_all` is GTK 4.12; rows must leave through `remove`
/// so the list's own bookkeeping forgets them.
fn clear_list(list: &gtk::ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}

/// What the conversation's error banner can try again.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Retry {
    /// The conversation failed to open: "Try again".
    Reload,
    /// An older page failed: "Retry".
    Older,
    /// No messaging session: "Reconnect".
    Session,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Loading,
    SignIn,
    Chat,
}

struct Pending {
    /// The send as it went out, resent unchanged when the connection
    /// returns after a failure with an unknown outcome.
    outgoing: caper_client::worker::Outgoing,
    /// Its last attempt failed without a refusal: it waits for the gateway.
    unconfirmed: bool,
    /// How many automatic timer retries have already been attempted.
    retry_attempts: usize,
    /// Whether an automatic retry timer is currently pending for this send.
    retry_scheduled: bool,
    client_id: String,
    text: String,
    created_at: String,
    thread: Option<String>,
    /// Reply quote attached to this send, restored if the server refuses it.
    reply_quote: Option<MessageReply>,
    /// Its uploaded files, returned to the composer if the send fails.
    files: Vec<DraftFile>,
    /// A KLIPY GIF sent on its own, and what to tell KLIPY once it is.
    gif: Option<caper_client::klipy::Gif>,
    share: Option<caper_client::klipy::Share>,
}

/// A "Replying to" bar's excerpt as markup: the quoted text (its label stops
/// after two lines), its resolved mentions drawn quietly.
fn reply_excerpt(quote: &MessageReply) -> String {
    let text = quote.full_text.as_deref().unwrap_or(&quote.text);
    if text.trim().is_empty() {
        let label = if quote.has_attachments {
            caper_client::model::attachments_label(&quote.attachments)
        } else {
            "Message"
        };
        return glib::markup_escape_text(label).to_string();
    }
    // GTK limits lines per paragraph, so the text runs on as one.
    let text = text.replace(['\n', '\r'], " ");
    crate::markup::quiet_mentions(&text, text.len(), &quote.mentions)
}

/// What the main composer is doing besides a new message.
#[allow(clippy::large_enum_variant)]
enum Compose {
    Reply {
        id: String,
        /// The quoted message as its reply will reference it.
        quote: Box<MessageReply>,
    },
    Edit {
        original: Box<Message>,
        request: u64,
        stashed_text: String,
        stashed_files: Vec<DraftFile>,
        gif: Option<caper_client::klipy::Gif>,
        gif_share: Option<caper_client::klipy::Share>,
    },
}

struct Thread {
    root: String,
    /// The root as the thread read returned it (it may be outside history).
    message: Option<Message>,
    request: u64,
    loading: bool,
    /// Older replies exist before the oldest loaded one.
    has_more: bool,
    /// A reply to bring into view: older pages load until it is there.
    focus: Option<String>,
    /// The message the reply box quotes.
    reply: Option<Box<MessageReply>>,
    /// Thread notification state (`(state, participating)`) once loaded.
    subscription: Option<(String, bool)>,
    subscription_saving: bool,
}

impl Thread {
    fn is_following(&self) -> Option<bool> {
        self.subscription.as_ref().map(|(state, participating)| {
            state == "following" || (state == "default" && *participating)
        })
    }
}

struct Typer {
    name: String,
    /// Their typing status, shown while they type alone.
    status: Option<caper_client::model::TypingStatus>,
    revision: u64,
    expires: Instant,
}

#[derive(Default)]
struct State {
    page: Option<Page>,
    /// Fences conversation events: advanced by every conversation load.
    generation: u64,
    /// Fences account events: advanced by every sign-in and sign-out.
    epoch: u64,
    navigation: u64,
    request: u64,
    busy: bool,
    error: Option<String>,
    /// A failed message action's `error`, cleared after a few seconds unless
    /// something replaced it.
    fading_error: Option<String>,
    email: String,
    challenge: Option<String>,
    code_sent_at: Option<Instant>,
    resend_cooldown: Duration,
    /// Code attempts the server allows before a new code is needed.
    attempts_remaining: Option<u64>,
    /// A new code arrived: the old one's field empties, as desktop.
    clear_code: bool,
    resends_remaining: u8,
    resending: bool,
    signin_status: Option<&'static str>,
    /// The field changed since the sign-in error arrived: it stays in place,
    /// dimmed, until the next result replaces it, so the form never jumps.
    signin_error_stale: bool,
    token: Option<String>,
    account: Option<Account>,
    spaces: Vec<Space>,
    space: Option<String>,
    /// Target space while `PrepareNavigation` loads, keeping the current view steady.
    pending_space: Option<String>,
    /// Last joined channel opened in each space, restored when switching back.
    last_channel: HashMap<String, String>,
    detail: Option<SpaceDetail>,
    channel: Option<String>,
    /// The open DM, when `channel` is one.
    direct: Option<String>,
    directs: Vec<DirectConversation>,
    channel_name: String,
    session: Option<ChatSession>,
    session_error: Option<String>,
    timeline: Timeline,
    has_more: bool,
    loading_older: bool,
    status: String,
    pending: Option<Pending>,
    queued_sends: std::collections::VecDeque<Pending>,
    send_error: Option<String>,
    /// A draft that failed to send, returned to an empty composer.
    returned_draft: Option<(String, bool)>,
    compose: Option<Compose>,
    edit_request: u64,
    /// The open edit's last save failed (`send_error` says why).
    edit_failed: bool,
    delete_request: u64,
    reactions: caper_client::reactions::Reactions,
    joining: bool,
    thread: Option<Thread>,
    /// What the lists show, shared with their items.
    rows: Vec<Rc<Row>>,
    thread_rows: Vec<Rc<Row>>,
    /// When rows arrived at a live end, for their entrance.
    arrived: HashMap<String, Instant>,
    markup: rows::Markup,
    /// The message lists' built rows, kept while they are unchanged.
    row_cache: rows::Cache,
    thread_row_cache: rows::Cache,
    /// Unread messages and mentions per space, then channel.
    unread: HashMap<String, HashMap<String, (u64, u64)>>,
    unread_revision: u64,
    /// The newest sequence each conversation was marked read through.
    read_through: HashMap<String, u64>,
    presence: HashMap<String, String>,
    /// A large space's member list past its first page, and the members
    /// last watched by id (`caper_client::member_pages`).
    member_pages: Option<caper_client::member_pages::MemberPages>,
    member_watch: Option<(String, Vec<String>)>,
    typers: HashMap<String, Typer>,
    typing_sent: Option<Instant>,
    typing_edited: Option<Instant>,
    /// Advanced when the rail, sidebar or member list changes.
    layout: u64,
    /// Advanced when presence or paged member state changes.
    members_revision: u64,
    /// Upload settings once `GET /api/assets/usage` answered (`None`:
    /// unavailable or not yet known).
    uploads: Option<caper_client::compress::Compression>,
    uploads_checked: bool,
    /// Files in every composer, uploading or uploaded.
    files: Vec<DraftFile>,
    /// Removed files waiting `REMOVAL_GRACE` to be added again, by channel
    /// and thread, their uploads still running.
    parked: caper_client::drafts::Parked<(String, Option<String>), DraftFile>,
    file_keys: u64,
    /// Advanced when any file changes, so chips redraw.
    files_revision: u64,
    /// Voice messages sending on their own (\"Send voice messages as soon
    /// as I stop recording\"): uploading, failed, or waiting their turn.
    voice_sends: Vec<recording::VoiceSend>,
    /// `GET /api/people`: `@` suggestions in DMs and the new DM field.
    people: Option<Vec<caper_client::model::Person>>,
    /// The new DM dialog: its lookup request, whether a lookup or the
    /// create is pending, the person found (a pill once events are
    /// handled), whether to open the conversation then, and its error.
    direct_lookup: u64,
    direct_finding: bool,
    direct_opening: bool,
    direct_recipient: Option<caper_client::model::Person>,
    direct_submit: bool,
    direct_error: Option<String>,
    /// New message's pills: the people chosen so far, maybe you.
    direct_chosen: Vec<caper_client::model::Person>,
    /// The group with exactly the chosen people, offered before another.
    direct_existing: Option<String>,
    /// Group settings and Leave group (`group.rs`).
    group: group::GroupState,
    /// A DM created from the dialog, opened once events are handled.
    open_created: Option<String>,
    /// "Go to message" from Pins: earlier pages load until it is in view.
    jump_to: Option<String>,
    /// A forward's original in another conversation: the navigation that
    /// goes there, its channel and the thread to open once it loads.
    forward_focus: Option<(u64, String, String, Option<String>)>,
    /// That thread and the reply to focus in it, ready to open.
    forward_thread: Option<(String, Option<String>)>,
    /// The message opened from elsewhere, highlighted until the
    /// conversation or thread changes.
    focused: Option<String>,
    /// When that jump's target first showed (monotonic µs): its highlight
    /// fades from then. Each jump sets it back to `None`, so another jump,
    /// even to the same message, starts the highlight again.
    focused_at: Option<i64>,
    /// Each channel's read and last sequence from the latest unread load.
    reads: HashMap<String, (u64, u64)>,
    /// What was unread in the open channel when you arrived: "New messages"
    /// goes above the first such message from someone else.
    unread_boundary: Option<(u64, u64, u64)>,
    /// Mark unread this visit: the channel, the thread root (for a reply)
    /// and the message "New messages" goes above. Reads there pause until
    /// you leave the conversation.
    marked: Option<(String, Option<String>, String)>,
    /// The channel and the unread messages whose banner you dismissed
    /// (`caper_client::unread_banner`): it stays away until another divider.
    unread_dismissed: Option<(String, caper_client::unread_banner::Key)>,
    /// Cards for message links in shown messages (`caper_client::link_cards`).
    link_cards: caper_client::link_cards::LinkCards,
    /// The visit's read snapshot is on its way; marking read waits for it.
    unread_visit_pending: bool,
    /// The read snapshot a navigation requested beside its history, by
    /// navigation, with its answer once it came; the visit adopts it.
    unread_snapshot: Option<(u64, Option<caper_client::model::UnreadSpaces>)>,
    /// Thread roots in the open channel with unread replies, and the first
    /// unread reply's seq (`ThreadUnread`). One request is in flight at a
    /// time; `dirty` asks for a fresh snapshot after it.
    thread_unread: std::collections::BTreeMap<String, String>,
    thread_unread_busy: bool,
    thread_unread_dirty: bool,
    thread_unread_revision: u64,
    /// Preloaded or recently opened thread pages in the open channel: root
    /// message and whether older replies exist (the replies themselves live in
    /// `timeline`).
    thread_cache: HashMap<String, (Message, bool)>,
    /// In-flight initial thread loads by root ID, shared between hover
    /// prefetch and explicit open.
    thread_prefetch: HashMap<String, u64>,
    /// Cached thread notification states by root ID in the open channel.
    thread_subscriptions: HashMap<String, (String, bool)>,
    /// In-flight thread subscription fetches by root ID.
    thread_subscription_prefetch: HashSet<String>,
    /// Spaces with someone in voice, for the rail.
    voice_activity: std::collections::BTreeSet<String>,
    voice_activity_loading: bool,
    /// The space your call was in at the last voice render, to notice you leaving it.
    voice_space_was: Option<String>,
    /// "Toggle channels": only the open channel and channels with live voice show.
    channels_collapsed: bool,
    /// What the error banner's button tries again.
    retry: Option<Retry>,
    /// Unsent composer text by conversation (and thread replies by
    /// `thread_key`), restored on return and kept on disk for the account.
    drafts: SavedDrafts,
    /// The opened conversation's draft, for the composer at the next render.
    restore_draft: Option<String>,
    /// The signed-in account still needs a username and display name.
    profile_setup: bool,
    /// The open profile card's state.
    card: Option<profile::CardState>,
    /// The one-time offer to join the official Caper space.
    official: official::Offer,
    /// People you blocked (`GET /api/blocks`), once loaded.
    blocks: Option<Vec<caper_client::model::BlockedAccount>>,
    block_busy: bool,
    /// Blocked runs you chose to show, by their first message.
    shown_blocked: HashSet<String>,
    /// Fences space invitations and membership changes.
    membership_request: u64,
    /// Message requests: the section, and an answer in flight.
    requests: requests::Requests,
    /// Who reacted, by message, for chip hover cards and View reactions.
    reactors: std::collections::BTreeMap<String, caper_client::reactions::ReactorCache>,
    /// The open View reactions window: message ID and selected emoji.
    reactors_view: Option<(String, String)>,
    /// The open Message history and its latest request.
    history: Option<history::History>,
    history_request: u64,
    /// KLIPY's key once `GET /api/klipy` answered, and when it was asked.
    klipy: Option<caper_client::klipy::Config>,
    klipy_checked: Option<Instant>,
    /// A jump's history window, newer messages past it, and a context
    /// read in flight.
    context_window: Option<context::Window>,
    has_newer: bool,
    context_loading: bool,
    /// Reply quotes shown in full, by the replying message.
    expanded_quotes: HashSet<String>,
    /// The Caper team's feedback inbox, whether it shows, and how many
    /// reports wait for a reply (`app::feedback`).
    feedback: caper_client::feedback::Inbox,
    feedback_open: bool,
    feedback_waiting: u64,
    /// The open feedback visit, one on its way, and where the report is
    /// once its conversation loads: a reported reply's thread after the
    /// root's context, or the report in a channel the team member is in.
    visit: Option<caper_client::feedback::Visit>,
    visit_request: Option<caper_client::feedback::VisitRequest>,
    report_thread: Option<(String, caper_client::feedback::ThreadFocus)>,
    report_focus: Option<(u64, caper_client::feedback::VisitTarget)>,
    /// The notifications inbox, and each row's inline reply.
    inbox: caper_client::activity::Inbox,
    replies: HashMap<String, inbox::Reply>,
    /// An inbox row's message to bring into view once its conversation
    /// loads: the navigation, channel, message and thread root.
    arrival: Option<(u64, String, String, Option<String>)>,
    /// That message, ready to jump to.
    arrival_ready: Option<(String, Option<String>)>,
    /// A failed install reported from the update review.
    update_report: Option<updates::Report>,
    /// Privacy and notification settings.
    settings: settings::AccountSettings,
    /// Space and channel management, invites and membership.
    admin: admin::Admin,
    /// Roles, channel permissions and the audit log in settings.
    roles: roles::Roles,
    /// Voice rosters, availability and a join's membership check.
    calls: call::Calls,
    /// The account's pending and failed scheduled messages, and who each
    /// conversation reaches by time zone.
    scheduled: caper_client::scheduled::Scheduled,
}

impl State {
    /// A fresh DM list; an open DM keeps its peer's current name.
    fn set_directs(&mut self, directs: Vec<DirectConversation>) {
        if self.directs == directs {
            return;
        }
        self.directs = directs;
        if let Some(direct) = &self.direct
            && let Some(entry) = self.directs.iter().find(|entry| &entry.id == direct)
        {
            self.channel_name = entry.title().to_owned();
        }
        self.layout += 1;
    }

    /// You read the DM `direct` through `seq`. The sidebar is rebuilt only
    /// when it showed the DM unread (a count, or your notes' dot).
    fn direct_read(&mut self, direct: &str, seq: &str) {
        if let Some(entry) = self.directs.iter_mut().find(|entry| entry.id == direct) {
            if entry.unread_count.unwrap_or(0) > 0 || entry.has_unread() {
                self.layout += 1;
            }
            entry.unread_count = Some(0);
            seq.clone_into(&mut entry.read_seq);
        }
    }

    /// The server stored a channel's read: its badge clears, rebuilding
    /// the sidebar only when it showed one.
    pub(super) fn space_has_unread(&self, space: &str) -> bool {
        self.unread
            .get(space)
            .is_some_and(|channels| channels.values().any(|&counts| counts != (0, 0)))
    }

    fn space_read(&mut self, space: &str) {
        if self.unread.remove(space).is_some() {
            self.layout += 1;
        }
    }

    fn channel_read(&mut self, space: &str, channel: &str) {
        if let Some(entry) = self
            .unread
            .get_mut(space)
            .and_then(|channels| channels.get_mut(channel))
            && *entry != (0, 0)
        {
            *entry = (0, 0);
            self.layout += 1;
        }
    }

    fn page(&self) -> Page {
        self.page.unwrap_or(Page::Loading)
    }

    /// You can write here. An incoming request stays read-only until it is
    /// accepted, and a block stops reactions, pins and edits too.
    fn joined(&self) -> bool {
        if self.direct.is_some() {
            return self.open_request().is_none() && !self.open_blocked();
        }
        self.detail
            .as_ref()
            .and_then(|detail| {
                detail
                    .channels
                    .iter()
                    .find(|channel| Some(&channel.id) == self.channel.as_ref())
            })
            .is_none_or(|channel| channel.joined)
    }

    fn message(&self, id: &str) -> Option<&Message> {
        self.timeline
            .get(id)
            .or_else(|| {
                self.thread
                    .as_ref()
                    .and_then(|thread| thread.message.as_ref())
                    .filter(|message| message.id == id)
            })
            .or_else(|| {
                self.timeline
                    .pinned_messages()
                    .find(|message| message.id == id)
            })
    }

    /// Where Mark unread on `id` moves the read position back, when it is
    /// offered: a channel or DM message, or a reply in a thread you started
    /// or replied in (only participants have thread read state).
    fn unread_target(&self, id: &str) -> Option<caper_client::api::UnreadTarget> {
        use caper_client::api::UnreadTarget;
        let message = self.message(id)?;
        let channel = self.channel.clone()?;
        if self.token.is_none()
            || message.is_deleted()
            || caper_client::joins::is_join(message)
            || message.channel_id != channel
            || self.visiting().is_some()
            || self.open_request().is_some()
        {
            return None;
        }
        if let Some(root) = &message.thread_root_id {
            let me = self.account.as_ref()?.id.as_str();
            let mine = |message: &Message| {
                message.author.id == me
                    && (message.id == *root || message.thread_root_id.as_ref() == Some(root))
            };
            let started = self
                .thread
                .as_ref()
                .and_then(|thread| thread.message.as_ref())
                .is_some_and(mine);
            return (started || self.timeline.messages().any(mine)).then(|| UnreadTarget::Thread {
                channel,
                root: root.clone(),
            });
        }
        if self.direct.as_ref() == Some(&channel) {
            return Some(UnreadTarget::Direct {
                conversation: channel,
            });
        }
        Some(UnreadTarget::Channel {
            space: self.space.clone()?,
            channel,
        })
    }

    /// You marked the open conversation (not a thread in it) unread.
    fn marked_here(&self) -> bool {
        self.marked.as_ref().is_some_and(|(channel, root, _)| {
            root.is_none() && self.channel.as_ref() == Some(channel)
        })
    }

    fn can_mark_unread(&self, id: &str) -> bool {
        self.unread_target(id).is_some()
    }

    /// Who `@` can suggest, never yourself, and which specials apply, as on
    /// the desktop: a space channel offers its members, `everyone` and
    /// `here`; a DM offers `GET /api/people`, plus its peer.
    fn mention_people(&self) -> (Vec<mentions::Person>, mentions::Specials) {
        let me = self.account.as_ref().map(|account| account.id.as_str());
        // A visit has no member list: its reporter and the loaded authors
        // whose username is known.
        if let Some(visit) = self.visiting() {
            let authors: HashSet<&str> = self
                .timeline
                .messages()
                .map(|message| message.author.id.as_str())
                .collect();
            let known = self
                .people
                .iter()
                .flatten()
                .filter(|person| authors.contains(person.id.as_str()))
                .map(mentions::Person::from);
            let reporter = visit.reporter.as_ref().map(|person| mentions::Person {
                username: person.username.clone(),
                display_name: person.display_name.clone(),
                avatar_id: person.avatar_id,
                avatar_asset: person.avatar_asset.clone(),
                avatar_url: person.avatar_url.clone(),
                invited: false,
            });
            let me = self
                .account
                .as_ref()
                .and_then(|account| account.username.as_deref());
            let mut people: Vec<mentions::Person> = Vec::new();
            for person in reporter.into_iter().chain(known) {
                if Some(person.username.as_str()) != me
                    && !people.iter().any(|known| known.username == person.username)
                {
                    people.push(person);
                }
            }
            return (
                people,
                mentions::Specials {
                    channel: false,
                    feedback: true,
                },
            );
        }
        if let Some(id) = &self.direct {
            let known = self.people.as_deref().unwrap_or_default();
            // A DM's peer, or (as web) a group's members.
            let peers: Vec<caper_client::model::Person> = self
                .directs
                .iter()
                .filter(|direct| &direct.id == id)
                .flat_map(DirectConversation::people)
                .filter(|peer| !known.iter().any(|person| person.id == peer.id))
                .map(|peer| caper_client::model::Person {
                    admin: peer.admin,
                    id: peer.id.clone(),
                    username: peer.username.clone(),
                    display_name: peer.display_name.clone(),
                    avatar_id: peer.avatar_id,
                    avatar_asset: peer.avatar_asset.clone(),
                    avatar_url: peer.avatar_url.clone(),
                })
                .collect();
            let group = self
                .directs
                .iter()
                .find(|direct| &direct.id == id)
                .and_then(|direct| direct.group.as_ref());
            let people = known
                .iter()
                .chain(&peers)
                // In a group, only its members.
                .filter(|person| {
                    group.is_none_or(|group| group.members.iter().any(|m| m.id == person.id))
                })
                .filter(|person| Some(person.id.as_str()) != me)
                .map(mentions::Person::from)
                .collect();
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
            .filter(|detail| self.space.as_ref() == Some(&detail.space.id))
            .map_or_else(Vec::new, |detail| {
                detail
                    .members
                    .iter()
                    .filter(|member| Some(member.id.as_str()) != me)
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

    fn name(&self) -> String {
        self.account
            .as_ref()
            .and_then(|account| account.display_name.clone())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "Guest".into())
    }
}

#[derive(PartialEq, Eq)]
struct RailSpaceKey {
    id: String,
    name: String,
    icon_asset: Option<String>,
    unread: bool,
    voice: u8,
    official: bool,
}

/// Everything a reply shelf shows (`content::reply_shelf`).
#[derive(PartialEq, Eq)]
struct ShelfKey {
    attachments: Vec<caper_client::model::Attachment>,
    gif: Option<caper_client::klipy::Gif>,
    embeds: Vec<caper_client::model::Embed>,
}

#[derive(PartialEq, Eq)]
struct RailKey {
    spaces: Vec<RailSpaceKey>,
    invitations: Vec<(String, String)>,
    can_create_space: bool,
    create_tooltip: String,
}

#[derive(PartialEq, Eq)]
enum ChannelEntryKey {
    Category {
        id: String,
        name: String,
        emoji: Option<String>,
        count: usize,
        open: bool,
    },
    Channel {
        id: String,
        name: String,
        private: bool,
        joined: bool,
        open: bool,
        unread: (u64, u64),
        muted: Option<String>,
        join: Option<call::RowJoinKey>,
        voice: Option<call::ChannelVoiceKey>,
    },
}

#[derive(PartialEq, Eq)]
struct ChannelsKey {
    space_id: Option<String>,
    manage_channels: bool,
    can_create_channel: bool,
    channels_per_space: Option<usize>,
    channels_collapsed: bool,
    has_direct: bool,
    entries: Vec<ChannelEntryKey>,
}

#[derive(PartialEq, Eq)]
struct DirectAvatarKey {
    name: String,
    avatar_id: Option<i32>,
    avatar_asset: Option<String>,
    avatar_url: Option<String>,
    ready: bool,
}

#[derive(PartialEq, Eq)]
struct DirectAccountKey {
    display: String,
    avatar_id: Option<i32>,
    avatar_asset: Option<String>,
    avatar_url: Option<String>,
    ready: bool,
    unread: bool,
    own_id: Option<String>,
}

#[derive(PartialEq, Eq)]
struct DirectRowKey {
    id: String,
    title: String,
    avatars: Vec<DirectAvatarKey>,
    unread: u64,
    blocked: bool,
    outgoing: bool,
    muted: Option<String>,
}

#[derive(PartialEq, Eq)]
struct DirectsKey {
    account: Option<DirectAccountKey>,
    rows: Vec<DirectRowKey>,
    selected: Option<String>,
}

pub struct App {
    ui: Ui,
    api: Api,
    /// The main composer's link preview (as desktop and web).
    link_preview: RefCell<caper_client::embeds::ComposerPreview>,
    /// Which link the shown preview card is for, so it redraws only on change.
    shown_preview: RefCell<Option<String>>,
    /// The same pair for the thread's reply composer.
    thread_link_preview: RefCell<caper_client::embeds::ComposerPreview>,
    shown_thread_preview: RefCell<Option<String>>,
    admin_window: RefCell<Option<admin::AdminWindow>>,
    /// Add emoji and Manage space's Emoji section (`emoji`).
    emoji_ui: RefCell<emoji::EmojiUi>,
    confirm_window: RefCell<Option<admin::ConfirmWindow>>,
    official_window: RefCell<Option<official::OfficialWindow>>,
    images: Rc<Images>,
    worker: Worker<Wakes>,
    state: RefCell<State>,
    /// Keep the newest message in view as rows arrive and are measured.
    follow: Cell<bool>,
    /// The same for the thread pane.
    thread_follow: Cell<bool>,
    /// A conversation's draft is being put back: not typing.
    restoring: Cell<bool>,
    /// The status emoji the typing row shows, so it rebuilds only on change.
    typing_emojis_shown: RefCell<Vec<String>>,
    /// The app stylesheet, reloaded at the interface zoom.
    style: gtk::CssProvider,
    /// Dynamic theme token overrides (Obsidian Dark, Paper Light, or custom .capertheme.json).
    theme_style: gtk::CssProvider,
    zoom: Cell<f64>,
    zoom_wheel: Cell<f64>,
    /// Hides "Zoom N%" when the latest change is two seconds old.
    zoom_shown: Cell<u64>,
    /// `pin_tail` is moving the list: its scrolling is not the reader's.
    settling: Cell<bool>,
    /// `pin_thread_tail` is moving the thread list: avoids stacking tick callbacks.
    thread_settling: Cell<bool>,
    /// The same for the thread while Jump to latest glides it (`jump`).
    gliding: Cell<bool>,
    /// A render is due once arriving rows land (`rows::mark_arrivals`).
    landing: Cell<bool>,
    rendered_layout: Cell<u64>,
    rendered_files: Cell<u64>,
    /// Last inputs rendered by `render_members` so unchanged renders short-circuit.
    rendered_members: RefCell<Option<members::RenderKey>>,
    /// What the composer's and the thread's reply shelves show, so a render
    /// rebuilds one only when its quote's media changed.
    reply_shelves: RefCell<[Option<ShelfKey>; 2]>,
    /// Last rendered "Also send to <b>…</b>" destination label.
    thread_broadcast_dest: RefCell<Option<String>>,
    /// Last rendered `Compose::Edit` GIF chip title, if shown in `compose_shelf`.
    edit_gif_chip: RefCell<Option<String>>,
    /// The rail's last rendered structure and buttons; selection updates in place.
    rail_key: RefCell<Option<RailKey>>,
    rail_buttons: RefCell<Vec<(String, gtk::Button)>>,
    /// The channels and directs lists' last rendered inputs so unrelated layout
    /// bumps don't destroy and recreate their GTK widgets.
    channels_key: RefCell<Option<ChannelsKey>>,
    directs_key: RefCell<Option<DirectsKey>>,
    /// A rail menu's action ("space", "action") waiting for its space to open.
    rail_action: RefCell<Option<(String, String)>>,
    /// A press on a space tile that may rearrange the rail (`rail_drag`).
    rail_drag: RefCell<rail_drag::RailDrag>,
    /// The open file dialog: GTK drops a native dialog nothing holds.
    chooser: RefCell<Option<gtk::FileChooserNative>>,
    channel_ids: RefCell<Vec<String>>,
    direct_ids: RefCell<Vec<String>>,
    /// The message request rows, after "Message requests".
    request_ids: RefCell<Vec<String>>,
    /// What the member list shows.
    members_shown: RefCell<members::Shown>,
    /// A paged member search waiting for typing to pause.
    member_search_timer: RefCell<Option<glib::SourceId>>,
    activity: Cell<Instant>,
    /// The typing timer runs only while someone types.
    ticking: Cell<bool>,
    /// The timer sending draft saves runs only while one waits on a pause.
    draft_timer: Cell<bool>,
    /// The timer releasing removed files runs only while some are parked.
    parked_ticking: Cell<bool>,
    /// The sign-in countdown's pending redraw.
    countdown: Cell<bool>,
    /// The channel and thread composers' `:`/`@` suggestions.
    suggestions: RefCell<Vec<Rc<crate::suggest::Popup>>>,
    direct_dialog: RefCell<Option<DirectDialog>>,
    group_dialog: RefCell<group::Dialogs>,
    /// The open Pins view: its list and the rows it shows.
    pins: RefCell<Option<PinsView>>,
    /// Schedule message's open menu and list (`scheduling`).
    scheduling: RefCell<scheduling::View>,
    /// The open profile card's widgets.
    profile: RefCell<Option<profile::Card>>,
    forwarding: RefCell<forward::Forwarding>,
    /// The open quick switcher (Ctrl+K).
    switcher: RefCell<Option<switcher::Switcher>>,
    /// The open search dialog (Ctrl+F).
    search: RefCell<Option<search::SearchView>>,
    profile_dialog: RefCell<Option<account::ProfileDialog>>,
    /// Wakes the main loop from other threads.
    wakes: Wakes,
    settings: RefCell<Option<settings::SettingsDialog>>,
    prefs: Rc<crate::prefs::Prefs>,
    /// Quit Caper was chosen: the window's close quits.
    quitting: Cell<bool>,
    /// Closing minimized the window, which hasn't been active since.
    closed_away: Cell<bool>,
    /// Pending background/unfocused cache trim timer and whether it also drops glow.
    idle_trim: RefCell<Option<(glib::SourceId, bool)>>,
    /// A redraw is waiting for the next timed mute to end.
    /// When the scheduled redraw for the next timed mute or Do Not
    /// Disturb ending fires.
    mute_timer: Cell<Option<Instant>>,
    /// The voice call, and what the call card last showed.
    voice: RefCell<caper_client::voice::Voice>,
    voice_ticking: Cell<bool>,
    rendered_toggles: Cell<Option<(bool, bool)>>,
    rendered_card: RefCell<String>,
    /// Your call's avatars (card and sidebar roster), whose speaking ring
    /// `render_voice` toggles in place: the avatar, its person and muted.
    speaking_rings: RefCell<Vec<(gtk::Widget, String, bool)>>,
    voice_timer: RefCell<Option<gtk::Label>>,
    /// Which of your call's people lists are open, and whose volume.
    voice_lists: RefCell<call::VoiceLists>,
    /// Screen shares above the call's conversation (`screens`).
    screens: RefCell<screens::Screens>,
    audio: RefCell<Option<audio::AudioDialog>>,
    /// The sidebar's live room timers and their session starts.
    room_timers: RefCell<Vec<(gtk::Label, u64)>>,
    room_ticking: Cell<bool>,
    report: RefCell<Option<audio::ReportDialog>>,
    history_window: RefCell<Option<history::HistoryWindow>>,
    gif_picker: RefCell<Option<gifs::Picker>>,
    gif_warm: RefCell<gifs::Warm>,
    /// `caper://` invites handed off by later launches, and the one waiting
    /// for sign-in and a finished profile.
    invite_links: RefCell<Option<std::sync::mpsc::Receiver<String>>>,
    /// The link preview player that is playing, and the conversation (space,
    /// channel, DM) it started in: leaving it closes the player.
    web_player: RefCell<Option<(crate::web_player::Player, ConversationKey)>>,
    pending_invite: RefCell<Option<String>>,
    inbox_window: RefCell<Option<inbox::InboxWindow>>,
    feedback_page: RefCell<Option<feedback::Page>>,
    /// Background update checks, this revision's What's new, and their
    /// windows.
    updates: RefCell<caper_client::updates::Updates>,
    whats_new: RefCell<caper_client::whats_new::WhatsNew>,
    whats_new_window: RefCell<Option<updates::WhatsNewWindow>>,
    update_window: RefCell<Option<updates::UpdateWindow>>,
    /// The open View reactions window.
    reactors_window: RefCell<Option<reactors::ReactorsWindow>>,
    /// The open attachment editor.
    editor: RefCell<Option<editor::EditorWindow>>,
    /// Edited files opened in another app, kept until quit.
    opened: RefCell<Vec<std::sync::Arc<caper_client::uploads::Scratch>>>,
    /// The microphone recording from a composer, a dictation being
    /// transcribed, and a stopped voice-note preview (`recording`).
    recording: RefCell<Option<recording::Recording>>,
    dictation: RefCell<Option<recording::Dictation>>,
    voice_preview: RefCell<Option<recording::VoicePreview>>,
    recording_ticking: Cell<bool>,
    /// What each composer's voice-send rows show, so they rebuild on change.
    voice_send_rows: RefCell<[String; 2]>,
    /// The member list's saved width is placed (`panes`).
    panes_placed: Cell<bool>,
    /// The open thread has its saved width (`panes`).
    thread_placed: Cell<bool>,
    /// The window is 760 px or less, Browse is open there, and whether a
    /// wide window showed the member list (`narrow`).
    narrow: Cell<bool>,
    browsing: Cell<bool>,
    wide_members: Cell<bool>,
    /// Opening a thread beside the conversation hid the member list, so
    /// closing it shows the list again; the reader's own toggle clears it.
    thread_hid_members: Cell<bool>,
}

struct PinsView {
    popover: gtk::Popover,
    list: gtk::Box,
    rows: Vec<Row>,
    /// Each card's widgets, alive while it shows.
    cards: Vec<rows::Standalone>,
}

/// The New message dialog's widgets.
struct DirectDialog {
    window: gtk::Window,
    field: Rc<crate::people::PeopleField>,
    /// The field's box: a pill per chosen person, then the text.
    pills: gtk::Box,
    /// The pills `pills` shows and whether a lookup or create was pending.
    shown: RefCell<Option<(Vec<String>, bool)>>,
    error: gtk::Label,
    /// "You already have a group with these people." and its choices.
    existing: gtk::Box,
    open_existing: gtk::Button,
    start_new: gtk::Button,
    open: gtk::Button,
}

/// Where a later launch hands this one a `caper://` invite: egui's file
/// (eframe's storage directory), so whichever Caper is open receives it.
pub fn link_handoff() -> std::path::PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| glib::home_dir().join(".local/share"))
        .join("caper/link-handoff")
}

/// Each account's unsent drafts (`caper_client::saved_drafts`), one file per
/// account, in `$XDG_DATA_HOME/caper/drafts`.
fn drafts_dir() -> std::path::PathBuf {
    glib::user_data_dir().join("caper/drafts")
}

type ConversationKey = (Option<String>, Option<String>, Option<String>);

pub fn start(
    application: &gtk::Application,
    base: &str,
    process_start: Instant,
    launch_invite: Option<String>,
) {
    let api = match Api::new(base) {
        Ok(api) => api,
        Err(error) => {
            eprintln!("{error}");
            application.quit();
            return;
        }
    };
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_application_prefer_dark_theme(true);
    }
    let style = gtk::CssProvider::new();
    let theme_style = gtk::CssProvider::new();
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &style,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        gtk::style_context_add_provider_for_display(
            &display,
            &theme_style,
            gtk::STYLE_PROVIDER_PRIORITY_USER,
        );
        // Without a compositor (some X11 sessions) popups have no alpha, so
        // a popover's or tooltip's rounded corners would paint black.
        if !display.is_composited() {
            let square = gtk::CssProvider::new();
            square.load_from_data(
                "popover.background > contents, tooltip.background { border-radius: 0; }",
            );
            gtk::style_context_add_provider_for_display(
                &display,
                &square,
                gtk::STYLE_PROVIDER_PRIORITY_USER + 1,
            );
        }
    }
    crate::hover::install();
    let (sender, receiver) = async_channel::unbounded();
    let wakes = Wakes::new(sender.clone());
    let images = Rc::new(Images::new(api.clone(), sender.clone()));
    // Rows reach the app once it exists.
    let slot: Rc<RefCell<Weak<App>>> = Rc::default();
    let handler = |thread: bool| -> rows::Handler {
        let slot = slot.clone();
        Rc::new(move |action| {
            if let Some(app) = slot.borrow().upgrade() {
                app.row_action(action, thread);
            }
        })
    };
    let squish_report: Rc<dyn Fn(u32, u32)> = {
        let slot = slot.clone();
        let api = api.clone();
        Rc::new(move |squishes, flings| {
            if squishes == 0 && flings == 0 {
                return;
            }
            let token = slot
                .borrow()
                .upgrade()
                .and_then(|app| app.state.borrow().token.clone());
            let api = api.clone();
            std::thread::spawn(move || {
                api.report_squishes(token.as_deref(), squishes, flings, "linux");
            });
        })
    };
    let ui = Ui::build(
        application,
        &images,
        handler(false),
        handler(true),
        squish_report,
    );
    let prefs = Rc::new(crate::prefs::Prefs::load());
    prefs.follow_window(&ui.window);
    {
        // A dragged pane's width still settling is written as the app quits.
        let prefs = prefs.clone();
        application.connect_shutdown(move |_| prefs.flush());
    }
    let zoom = crate::zoom::valid(prefs.get::<f64>("zoom").unwrap_or(1.0));
    caper_client::dates::set(caper_client::dates::DateFormat::from_value(
        &prefs
            .get::<String>(caper_client::dates::KEY)
            .unwrap_or_default(),
    ));
    caper_client::dates::set_time(caper_client::dates::TimeFormat::from_value(
        &prefs
            .get::<String>(caper_client::dates::TIME_KEY)
            .unwrap_or_default(),
    ));
    style.load_from_data(&crate::zoom::scale_css(STYLE, zoom));
    let active_theme = match prefs
        .get::<String>(caper_client::themes::THEME_PREF_KEY)
        .and_then(|raw| caper_client::themes::parse_theme_preference(&raw).ok())
    {
        Some(doc) if doc.id == "paper" || doc.is_light() => caper_client::themes::paper(),
        _ => caper_client::themes::obsidian(),
    };
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_application_prefer_dark_theme(!active_theme.is_light());
    }
    theme_style.load_from_data(&settings::theme_css(&active_theme));
    ui.rail_glow
        .set_sidebar(crate::glow::rgb(&active_theme.surfaces.sidebar));
    let repaint = wakes.clone();
    let voice = caper_client::voice::Voice::new(
        api.base().clone(),
        caper_client::voice::Repaint::new(move |delay| {
            repaint.wake_after(delay.unwrap_or_default());
        }),
    );
    let app = Rc::new(App {
        ui,
        voice: RefCell::new(voice),
        voice_ticking: Cell::new(false),
        rendered_toggles: Cell::new(None),
        rendered_card: RefCell::default(),
        speaking_rings: RefCell::default(),
        voice_timer: RefCell::default(),
        voice_lists: RefCell::default(),
        screens: RefCell::default(),
        audio: RefCell::default(),
        room_timers: RefCell::default(),
        room_ticking: Cell::new(false),
        report: RefCell::default(),
        editor: RefCell::default(),
        opened: RefCell::default(),
        recording: RefCell::default(),
        dictation: RefCell::default(),
        voice_preview: RefCell::default(),
        recording_ticking: Cell::new(false),
        voice_send_rows: RefCell::default(),
        panes_placed: Cell::new(false),
        thread_placed: Cell::new(false),
        narrow: Cell::new(false),
        browsing: Cell::new(false),
        wide_members: Cell::new(true),
        thread_hid_members: Cell::new(false),
        images,
        worker: Worker::new(api.clone(), wakes.clone()),
        state: RefCell::new(State::default()),
        follow: Cell::new(true),
        thread_follow: Cell::new(true),
        restoring: Cell::new(false),
        typing_emojis_shown: RefCell::default(),
        style,
        theme_style,
        zoom: Cell::new(zoom),
        zoom_wheel: Cell::new(0.0),
        zoom_shown: Cell::new(0),
        settling: Cell::new(false),
        thread_settling: Cell::new(false),
        gliding: Cell::new(false),
        landing: Cell::new(false),
        rendered_layout: Cell::new(u64::MAX),
        rendered_files: Cell::new(u64::MAX),
        rendered_members: RefCell::default(),
        reply_shelves: RefCell::default(),
        thread_broadcast_dest: RefCell::default(),
        edit_gif_chip: RefCell::default(),
        rail_key: RefCell::default(),
        rail_buttons: RefCell::default(),
        channels_key: RefCell::default(),
        directs_key: RefCell::default(),
        rail_action: RefCell::default(),
        rail_drag: RefCell::default(),
        chooser: RefCell::default(),
        emoji_ui: RefCell::default(),
        channel_ids: RefCell::default(),
        link_preview: RefCell::default(),
        shown_preview: RefCell::default(),
        thread_link_preview: RefCell::default(),
        shown_thread_preview: RefCell::default(),
        direct_ids: RefCell::default(),
        request_ids: RefCell::default(),
        reactors_window: RefCell::default(),
        history_window: RefCell::default(),
        inbox_window: RefCell::default(),
        feedback_page: RefCell::default(),
        updates: RefCell::new(caper_client::updates::Updates::start(
            {
                let wakes = wakes.clone();
                move || wakes.wake()
            },
            true,
        )),
        whats_new: RefCell::new(caper_client::whats_new::WhatsNew::new(
            &api.base().origin().ascii_serialization(),
            caper_client::whats_new::PLATFORM,
        )),
        whats_new_window: RefCell::default(),
        update_window: RefCell::default(),
        gif_picker: RefCell::default(),
        gif_warm: RefCell::default(),
        invite_links: RefCell::new({
            let wakes = sender.clone();
            caper_client::app_link::listen_at(&link_handoff(), move || {
                let _ = wakes.try_send(Signal::Front);
                let _ = wakes.try_send(Signal::Wake);
            })
        }),
        pending_invite: RefCell::new(launch_invite),
        web_player: RefCell::default(),
        members_shown: RefCell::default(),
        member_search_timer: RefCell::default(),
        activity: Cell::new(Instant::now()),
        ticking: Cell::new(false),
        draft_timer: Cell::new(false),
        parked_ticking: Cell::new(false),
        countdown: Cell::new(false),
        suggestions: RefCell::default(),
        direct_dialog: RefCell::default(),
        group_dialog: RefCell::default(),
        pins: RefCell::default(),
        scheduling: RefCell::default(),
        profile: RefCell::default(),
        forwarding: RefCell::default(),
        switcher: RefCell::default(),
        search: RefCell::default(),
        profile_dialog: RefCell::default(),
        wakes,
        settings: RefCell::default(),
        mute_timer: Cell::new(None),
        api: api.clone(),
        admin_window: RefCell::default(),
        confirm_window: RefCell::default(),
        official_window: RefCell::default(),
        prefs,
        quitting: Cell::new(false),
        closed_away: Cell::new(false),
        idle_trim: RefCell::new(None),
    });
    *slot.borrow_mut() = Rc::downgrade(&app);
    for composer in [&app.ui.composer, &app.ui.thread_composer] {
        let weak = Rc::downgrade(&app);
        let popup = crate::suggest::Popup::new(composer, app.images.clone(), move || {
            let app = weak.upgrade()?;
            let state = app.state.try_borrow().ok()?;
            Some(state.mention_people())
        });
        app.suggestions.borrow_mut().push(popup);
    }
    app.connect_scheduling();
    // Insert emoji at the caret, as on desktop.
    for composer in [&app.ui.composer, &app.ui.thread_composer] {
        let weak = Rc::downgrade(&app);
        let view = composer.view.clone();
        composer.emoji.connect_clicked(move |button| {
            let Some(app) = weak.upgrade() else { return };
            let view = view.clone();
            crate::picker::show(
                &app.images,
                button.upcast_ref(),
                "Insert emoji",
                HashSet::new(),
                None,
                move |emoji, _| {
                    let buffer = view.buffer();
                    buffer.insert_at_cursor(&emoji);
                    view.grab_focus();
                },
            );
        });
    }
    app.restore_voice();
    app.connect();
    app.connect_voice();
    app.connect_drop();
    app.connect_requests();
    app.connect_groups();
    app.connect_gifs();
    app.connect_recording();
    app.connect_panes();
    app.connect_narrow();
    app.connect_rail_drag();
    app.connect_feedback();
    app.connect_inbox();
    app.start_updates();
    app.install_actions();
    app.install_shortcuts();
    app.install_notification_actions();
    app.install_admin_actions();
    app.follow_close();
    app.render();
    app.connect_bench(process_start);
    crate::ui::watch_toplevels();
    // The window shows before any network request finishes.
    app.ui.window.present();
    app.worker.send(Command::Restore { generation: 0 });
    glib::spawn_future_local(async move {
        let pictures_pending = Rc::new(Cell::new(false));
        while let Ok(signal) = receiver.recv().await {
            match signal {
                Signal::Wake => app.receive(),
                Signal::Title(title) => app.ui.window.set_title(Some(&title)),
                Signal::Front => app.ui.window.present(),
                Signal::Media {
                    generation,
                    key,
                    url,
                    premultiplied_bgra,
                    result,
                } => app
                    .images
                    .media
                    .loaded(generation, key, url, premultiplied_bgra, result),
                Signal::RefreshMedia => app.refresh_media(),
                Signal::Picture {
                    generation,
                    asset,
                    url,
                    premultiplied_bgra,
                    image,
                    glow,
                    edge,
                } => {
                    app.images.loaded_with_format(
                        generation,
                        asset,
                        url,
                        premultiplied_bgra,
                        image,
                        glow,
                        edge,
                    );
                    app.rendered_members.borrow_mut().take();
                    // Pictures arrive in bursts (a space's avatars): one
                    // sidebar rebuild after the burst, not one per picture.
                    if !pictures_pending.replace(true) {
                        let app = app.clone();
                        let pending = pictures_pending.clone();
                        glib::idle_add_local_once(move || {
                            pending.set(false);
                            app.state.borrow_mut().layout += 1;
                            app.render();
                            // Custom emoji pictures outside the message list.
                            crate::picker::refresh();
                            app.render_add_emoji();
                            app.render_emoji_section();
                        });
                    }
                }
            }
        }
    });
}

impl App {
    fn connect(self: &Rc<Self>) {
        let ui = &self.ui;
        let app = self.clone();
        ui.email.connect_activate(move |_| app.request_code(false));
        let app = self.clone();
        ui.email_button
            .button
            .connect_clicked(move |_| app.request_code(false));
        let app = self.clone();
        ui.code.connect_activate(move |_| app.verify());
        // As desktop: an edit dims the error and decides whether the
        // action can be used.
        for entry in [ui.email.clone(), ui.code.clone()] {
            let app = self.clone();
            entry.connect_changed(move |_| {
                if let Ok(mut state) = app.state.try_borrow_mut() {
                    if state.error.is_some() {
                        state.signin_error_stale = true;
                    }
                    drop(state);
                    app.render();
                }
            });
        }
        let app = self.clone();
        ui.first_name
            .connect_activate(move |_| app.create_first_space());
        let app = self.clone();
        ui.first_create
            .connect_clicked(move |_| app.create_first_space());
        let app = self.clone();
        ui.first_name.connect_changed(move |_| {
            if let Ok(mut state) = app.state.try_borrow_mut() {
                state.error = None;
            }
            app.render();
        });
        let app = self.clone();
        ui.first_join
            .connect_clicked(move |_| app.open_join_invite());
        let app = self.clone();
        ui.first_directs.connect_clicked(move |_| {
            let existing = {
                let state = app.state.borrow();
                let me = state.account.as_ref().map(|account| account.id.as_str());
                state
                    .directs
                    .iter()
                    .find(|direct| me.is_some_and(|me| direct.is_with(me)))
                    .map(|direct| direct.id.clone())
            };
            if let Some(id) = existing {
                app.open_direct(id);
            } else {
                app.create_self_notes();
            }
        });
        let app = self.clone();
        ui.first_logout.connect_clicked(move |_| app.sign_out());
        // Your avatar and name open the Profile & Status popover (status + Edit profile).
        let app = self.clone();
        ui.account_profile
            .connect_clicked(move |button| app.dnd_menu(button));
        let app = self.clone();
        ui.code_button.button.connect_clicked(move |_| {
            // Out of attempts, it asks for a new code instead.
            if app.state.borrow().attempts_remaining == Some(0) {
                app.request_code(true);
            } else {
                app.verify();
            }
        });
        let app = self.clone();
        ui.resend.connect_clicked(move |_| app.request_code(true));
        let app = self.clone();
        ui.other_email.connect_clicked(move |_| {
            {
                let mut state = app.state.borrow_mut();
                state.challenge = None;
                state.error = None;
                state.signin_error_stale = false;
                state.signin_status = None;
                state.attempts_remaining = None;
                state.code_sent_at = None;
                state.resend_cooldown = RESEND_COOLDOWN;
                state.resends_remaining = MAX_RESENDS;
            }
            app.render();
        });
        let app = self.clone();
        ui.settings.connect_clicked(move |_| app.open_settings());

        let app = self.clone();
        // Showing or hiding the member list is the reader's choice, kept
        // when a thread that hid it closes.
        ui.members_toggle.connect_toggled(move |_| {
            app.thread_hid_members.set(false);
            app.render();
        });
        let app = self.clone();
        ui.error_retry.connect_clicked(move |_| app.retry());
        let app = self.clone();
        ui.empty_action
            .connect_clicked(move |_| app.open_create_channel());
        let app = self.clone();
        ui.empty_message
            .connect_clicked(move |_| app.message_space_owner());
        let app = self.clone();
        ui.empty_invite.connect_clicked(move |_| {
            let channel = app.state.borrow().channel.clone();
            app.open_invite_people(channel);
        });
        for button in ui.thread_back.iter().chain([&ui.thread_close]) {
            let app = self.clone();
            button.connect_clicked(move |_| app.close_thread());
        }
        let app = self.clone();
        ui.thread_sub
            .connect_clicked(move |_| app.toggle_thread_subscription());

        let app = self.clone();
        ui.channels.connect_row_activated(move |_, row| {
            let id = usize::try_from(row.index())
                .ok()
                .and_then(|index| app.channel_ids.borrow().get(index).cloned())
                .filter(|id| !id.is_empty());
            if let Some(id) = id {
                let mut state = app.state.borrow_mut();
                if state.channel.as_deref() != Some(&id) {
                    let space = state.space.clone();
                    app.navigate(&mut state, space, Some(id));
                }
                // The open channel too: narrow Browse or the inbox goes
                // back to it.
                app.browsing.set(false);
                state.feedback_open = false;
                drop(state);
                app.render();
            }
        });
        let app = self.clone();
        ui.channels_toggle.connect_clicked(move |_| {
            {
                let mut state = app.state.borrow_mut();
                state.channels_collapsed = !state.channels_collapsed;
                state.layout += 1;
            }
            app.render();
        });
        let app = self.clone();
        ui.directs.connect_row_activated(move |_, row| {
            let id = usize::try_from(row.index())
                .ok()
                .and_then(|index| app.direct_ids.borrow().get(index).cloned());
            match id {
                Some(id) if id == NEW_MESSAGE => app.open_start_direct(),
                Some(id) if id == SELF_NOTES => app.create_self_notes(),
                Some(id) => app.open_direct(id),
                None => {}
            }
        });
        let app = self.clone();
        ui.members
            .connect_row_activated(move |_, row| app.open_member(row));
        let app = self.clone();
        ui.join.connect_clicked(move |_| app.join());
        let app = self.clone();
        ui.load_newer.connect_clicked(move |_| app.load_newer());
        let app = self.clone();
        ui.member_search
            .connect_search_changed(move |_| app.render_members());
        // A large space's search asks the server once typing pauses.
        let app = self.clone();
        ui.member_search
            .connect_changed(move |_| app.schedule_member_search());
        // Reaching the end of a large space's list loads its next page.
        let app = self.clone();
        ui.members_scroll.connect_edge_reached(move |_, edge| {
            if edge == gtk::PositionType::Bottom {
                app.load_more_members();
            }
        });
        let app = self.clone();
        ui.member_search.connect_stop_search(move |entry| {
            entry.set_text("");
            entry.set_visible(false);
            app.render_members();
            // The hidden field can't keep focus; its button opened it.
            app.ui.member_search_button.grab_focus();
        });
        let entry = ui.member_search.clone();
        ui.member_search_button.connect_clicked(move |_| {
            entry.set_visible(true);
            entry.grab_focus();
        });
        let app = self.clone();
        ui.members_close.connect_clicked(move |_| {
            app.ui.members_toggle.set_active(false);
            app.focus_composer();
        });
        let app = self.clone();
        ui.search_button.connect_clicked(move |_| app.open_search());
        let app = self.clone();
        ui.pins_button
            .connect_clicked(move |button| app.open_pins(button.upcast_ref()));
        let app = self.clone();
        ui.channel_title_button
            .connect_clicked(move |button| app.open_dm_header_menu(button.upcast_ref()));
        let app = self.clone();
        ui.new_direct
            .connect_clicked(move |_| app.open_start_direct());
        let app = self.clone();
        ui.compose_cancel
            .connect_clicked(move |_| app.cancel_compose());
        let app = self.clone();
        ui.compose_reload
            .connect_clicked(move |_| app.reload_edit());
        let app = self.clone();
        ui.thread_reply_cancel.connect_clicked(move |_| {
            app.cancel_thread_reply();
            app.ui.thread_composer.view.grab_focus();
        });

        for thread in [false, true] {
            let composer = if thread {
                &ui.thread_composer
            } else {
                &ui.composer
            };
            // Enter sends; Shift+Enter is a new line; Escape cancels a
            // reply or an edit.
            let keys = gtk::EventControllerKey::new();
            keys.set_propagation_phase(gtk::PropagationPhase::Capture);
            let (app, rich) = (self.clone(), composer.rich.clone());
            let view = composer.view.downgrade();
            keys.connect_key_pressed(move |_, key, _, modifiers| {
                app.active();
                // An IME's Enter and Escape are its own.
                if rich.composing() {
                    return glib::Propagation::Proceed;
                }
                let popup = app.suggestions.borrow().get(usize::from(thread)).cloned();
                if popup.is_some_and(|popup| popup.key(key, modifiers)) {
                    return glib::Propagation::Stop;
                }
                // As in Discord and Slack, a bare Up in an empty composer
                // edits your last message.
                if matches!(key, gdk::Key::Up | gdk::Key::KP_Up)
                    && !modifiers.intersects(
                        gdk::ModifierType::SHIFT_MASK
                            | gdk::ModifierType::CONTROL_MASK
                            | gdk::ModifierType::ALT_MASK
                            | gdk::ModifierType::SUPER_MASK
                            | gdk::ModifierType::META_MASK,
                    )
                    && view
                        .upgrade()
                        .is_some_and(|view| view.buffer().char_count() == 0)
                    && app.edit_last(thread)
                {
                    return glib::Propagation::Stop;
                }
                if matches!(key, gdk::Key::Return | gdk::Key::KP_Enter)
                    && !modifiers.contains(gdk::ModifierType::SHIFT_MASK)
                    && !view
                        .upgrade()
                        .is_some_and(|view| crate::composing::in_open_code_block(&view.buffer()))
                {
                    app.send_message(thread);
                    return glib::Propagation::Stop;
                }
                if matches!(key, gdk::Key::v | gdk::Key::V)
                    && modifiers.contains(gdk::ModifierType::CONTROL_MASK)
                    && app.paste_files(thread)
                {
                    return glib::Propagation::Stop;
                }
                if key == gdk::Key::Escape && !thread && app.state.borrow().compose.is_some() {
                    app.cancel_compose();
                    return glib::Propagation::Stop;
                }
                if key == gdk::Key::Escape && thread && app.cancel_thread_reply() {
                    return glib::Propagation::Stop;
                }
                // As on web, Escape in the reply box closes the thread.
                if key == gdk::Key::Escape && thread {
                    app.close_thread();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
            composer.view.add_controller(keys);
            if let Some(send) = &composer.send {
                let app = self.clone();
                let field = composer.view.clone();
                send.connect_clicked(move |_| {
                    app.send_message(thread);
                    // Send hides once the reply clears; the caret stays.
                    field.grab_focus();
                });
            }
            let app = self.clone();
            composer
                .attach
                .connect_clicked(move |button| app.attach_menu(thread, button.upcast_ref()));
            let app = self.clone();
            composer.view.buffer().connect_changed(move |buffer| {
                if !thread && !app.restoring.get() {
                    if buffer.char_count() > 0 {
                        app.typed();
                    } else if let Ok(mut state) = app.state.try_borrow_mut() {
                        app.set_typing(&mut state, false);
                    }
                }
                app.save_draft(thread, buffer);
                app.update_link_preview(thread);
            });
        }

        // The thread follows its newest reply while read at the bottom, and
        // loads older replies near the top.
        let app = self.clone();
        ui.thread_list
            .scroller
            .vadjustment()
            .connect_value_changed(move |adjustment| {
                if app.gliding.get() {
                    return;
                }
                let bottom = adjustment.upper() - adjustment.page_size();
                app.thread_follow.set(adjustment.value() >= bottom - 48.0);
                app.sync_jump(true, None);
                if adjustment.upper() > adjustment.page_size()
                    && adjustment.value() < adjustment.page_size()
                {
                    let app = app.clone();
                    glib::idle_add_local_once(move || app.load_older_replies());
                }
            });

        let app = self.clone();
        ui.thread_list
            .scroller
            .vadjustment()
            .connect_changed(move |_| {
                if !app.gliding.get() {
                    app.sync_jump(true, None);
                }
            });
        for thread in [false, true] {
            let app = self.clone();
            let list = if thread { &ui.thread_list } else { &ui.list };
            list.jump
                .button
                .connect_clicked(move |_| app.jump_to_latest(thread));
        }
        let app = self.clone();
        ui.unread
            .jump
            .connect_clicked(move |_| app.jump_to_unread());
        let app = self.clone();
        ui.unread
            .dismiss
            .connect_clicked(move |_| app.mark_unread_read());
        // Each list keeps the composer floating over its end clear
        // (`ui::float_composer`). Read at the newest message, it stays in
        // view as the composer grows; older history keeps its place.
        let app = self.clone();
        ui.list.view.connect_margin_bottom_notify(move |_| {
            if app.follow.get() {
                app.pin_tail();
            }
        });
        let app = self.clone();
        ui.thread_list.view.connect_margin_bottom_notify(move |_| {
            if app.thread_follow.get() {
                app.pin_thread_tail();
            }
        });

        let adjustment = ui.list.scroller.vadjustment();
        let app = self.clone();
        // Taller or shorter (rows arriving or measured, a resize): Jump to
        // latest's distance changed without a scroll.
        adjustment.connect_changed(move |_| {
            if !app.settling.get() {
                app.sync_jump(false, None);
            }
            app.sync_unread_banner();
        });
        let app = self.clone();
        adjustment.connect_value_changed(move |adjustment| {
            if app.settling.get() {
                return;
            }
            let bottom = adjustment.upper() - adjustment.page_size();
            app.follow.set(adjustment.value() >= bottom - 48.0);
            app.sync_jump(false, None);
            app.sync_unread_banner();
            app.active();
            // Near the top: load earlier history, after this signal.
            if adjustment.upper() > adjustment.page_size()
                && adjustment.value() < adjustment.page_size()
            {
                let app = app.clone();
                glib::idle_add_local_once(move || app.load_older());
            }
        });
    }

    /// The row menu's actions, each taking the message id.
    /// Window shortcuts the desktop has: Ctrl+, opens Settings, End jumps
    /// to the latest message (outside text fields), Ctrl+= / Ctrl+− /
    /// Ctrl+0 zoom the interface, and the navigation keys (`switcher`).
    fn install_shortcuts(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let Some(app) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            app.active();
            if app.navigation_key(key, modifiers) {
                return glib::Propagation::Stop;
            }
            let control = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
            let others =
                modifiers.intersects(gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK);
            if others {
                return glib::Propagation::Proceed;
            }
            if let Some(next) = zoom_key(app.zoom.get(), key, modifiers) {
                app.zoom_wheel.set(0.0);
                app.set_zoom(next);
                return glib::Propagation::Stop;
            }
            match key {
                gdk::Key::comma if control => {
                    let app = app.clone();
                    glib::idle_add_local_once(move || app.open_settings());
                    glib::Propagation::Stop
                }
                gdk::Key::q if control => {
                    app.quit_app();
                    glib::Propagation::Stop
                }
                gdk::Key::End if !control => {
                    let typing =
                        gtk::prelude::GtkWindowExt::focus(&app.ui.window).is_some_and(|widget| {
                            widget.is::<gtk::TextView>()
                                || widget.is::<gtk::Text>()
                                || widget.is::<gtk::Entry>()
                                // A focused pane line takes End itself.
                                || widget.is::<gtk::Paned>()
                        });
                    if typing || app.state.borrow().page() != Page::Chat {
                        return glib::Propagation::Proceed;
                    }
                    if app.state.borrow().has_newer {
                        app.jump_to_latest(false);
                    } else {
                        app.follow.set(true);
                        app.pin_tail();
                    }
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        self.ui.window.add_controller(keys);
        // Pointer clicks and motion anywhere in the window also count as active use.
        let click = gtk::GestureClick::new();
        click.set_button(0);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        click.connect_pressed(move |_, _, _, _| {
            if let Some(app) = weak.upgrade() {
                app.active();
            }
        });
        self.ui.window.add_controller(click);
        let motion = gtk::EventControllerMotion::new();
        motion.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        motion.connect_motion(move |_, _, _| {
            if let Some(app) = weak.upgrade() {
                app.active();
            }
        });
        self.ui.window.add_controller(motion);
        // Escape marks the open conversation read once nothing else used
        // it: popovers, suggestions, the thread and dialogs take it first.
        let escape = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(self);
        escape.connect_key_pressed(move |_, key, _, modifiers| match weak.upgrade() {
            Some(app)
                if key == gdk::Key::Escape && modifiers.is_empty() && app.mark_open_read() =>
            {
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        self.ui.window.add_controller(escape);
        self.install_zoom_scroll(&self.ui.window);
        // Zoom also works from Settings and every other dialog window, as
        // on the desktop: each gets the same keys and Ctrl+scroll when it opens.
        let weak = Rc::downgrade(self);
        gtk::Window::toplevels().connect_items_changed(move |list, position, _, added| {
            for index in position..position + added {
                let Some(window) = list
                    .item(index)
                    .and_downcast::<gtk::Window>()
                    .filter(|window| window.transient_for().is_some())
                else {
                    continue;
                };
                let keys = gtk::EventControllerKey::new();
                keys.set_propagation_phase(gtk::PropagationPhase::Capture);
                let weak_keys = weak.clone();
                keys.connect_key_pressed(move |_, key, _, modifiers| {
                    let Some(app) = weak_keys.upgrade() else {
                        return glib::Propagation::Proceed;
                    };
                    match zoom_key(app.zoom.get(), key, modifiers) {
                        Some(next) => {
                            app.zoom_wheel.set(0.0);
                            app.set_zoom(next);
                            glib::Propagation::Stop
                        }
                        None => glib::Propagation::Proceed,
                    }
                });
                window.add_controller(keys);
                if let Some(app) = weak.upgrade() {
                    app.install_zoom_scroll(&window);
                }
            }
        });
    }

    /// Ctrl+scroll zooms the interface anywhere outside the media viewer,
    /// where Ctrl+scroll zooms the picture instead.
    fn install_zoom_scroll(self: &Rc<Self>, window: &impl IsA<gtk::Widget>) {
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        scroll.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        scroll.connect_scroll(move |controller, _, dy| {
            if controller
                .widget()
                .is_some_and(|widget| widget.has_css_class("viewer"))
            {
                return glib::Propagation::Proceed;
            }
            let modifiers = controller.current_event_state();
            if !modifiers.contains(gdk::ModifierType::CONTROL_MASK)
                || modifiers.intersects(gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK)
            {
                return glib::Propagation::Proceed;
            }
            let Some(app) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            app.active();
            let notches = match controller.unit() {
                gdk::ScrollUnit::Surface => -dy / 40.0,
                _ => -dy,
            };
            let mut accum = app.zoom_wheel.get();
            let steps = crate::zoom::wheel_steps(&mut accum, notches);
            app.zoom_wheel.set(accum);
            if steps != 0 {
                app.set_zoom(crate::zoom::zoom_steps(app.zoom.get(), steps));
            }
            glib::Propagation::Stop
        });
        window.add_controller(scroll);
    }

    fn set_zoom(self: &Rc<Self>, factor: f64) {
        if factor != self.zoom.replace(factor) {
            self.prefs.set("zoom", factor);
            self.style
                .load_from_data(&crate::zoom::scale_css(STYLE, factor));
            // The tiles grow or shrink under the glow.
            self.ui.rail_glow.kick();
        }
        let notice = &self.ui.zoom_notice;
        notice.set_label(&format!("Zoom {:.0}%", factor * 100.0));
        notice.set_visible(true);
        let shown = self.zoom_shown.get() + 1;
        self.zoom_shown.set(shown);
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_secs(2), move || {
            if let Some(app) = weak.upgrade()
                && app.zoom_shown.get() == shown
            {
                app.ui.zoom_notice.set_visible(false);
            }
        });
    }

    fn install_actions(self: &Rc<Self>) {
        let group = gio::SimpleActionGroup::new();
        type Run = fn(&Rc<App>, String);
        let actions: [(&str, Run); 15] = [
            ("reactions", |app, id| app.open_reactors(id)),
            ("history", |app, id| app.open_history(&id)),
            ("reply", |app, id| {
                let in_thread = {
                    let state = app.state.borrow();
                    state.thread.as_ref().is_some_and(|thread| {
                        state.message(&id).is_some_and(|m| {
                            m.thread_root_id.as_deref() == Some(thread.root.as_str())
                        })
                    })
                };
                app.row_action(Action::Reply(id), in_thread);
            }),
            ("thread", |app, id| {
                app.row_action(Action::Thread(id), false)
            }),
            ("copy-link", |app, id| {
                let link = app.state.borrow().message(&id).map(|message| {
                    caper_client::message_links::url(&message.channel_id, &message.id)
                });
                if let Some(link) = link {
                    app.ui.window.clipboard().set_text(&link);
                }
            }),
            ("mark-unread", |app, id| app.mark_unread(&id)),
            // Its target is the text itself.
            ("copy-selected", |app, text| {
                app.ui.window.clipboard().set_text(&text)
            }),
            ("block", |app, id| {
                let account = app.message_author_account(&id);
                if let Some(account) = account {
                    app.confirm_block(account, None);
                }
            }),
            ("unblock", |app, id| {
                let account = app.message_author_account(&id);
                if let Some(account) = account {
                    app.set_block(account, false, None);
                }
            }),
            ("forward", |app, id| app.open_forward(&id)),
            ("edit", |app, id| app.start_edit(&id)),
            ("delete", |app, id| app.confirm_delete(id)),
            ("pin", |app, id| app.pin(id, true)),
            ("unpin", |app, id| app.pin(id, false)),
            ("copy", |app, id| {
                if let Some(message) = app.state.borrow().message(&id) {
                    app.ui.window.clipboard().set_text(&message.content.text);
                }
            }),
        ];
        for (name, run) in actions {
            let action = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
            let app = Rc::downgrade(self);
            action.connect_activate(move |_, parameter| {
                if let (Some(app), Some(id)) = (
                    app.upgrade(),
                    parameter.and_then(|value| value.get::<String>()),
                ) {
                    run(&app, id);
                }
            });
            group.add_action(&action);
        }
        self.ui.window.insert_action_group("row", Some(&group));
    }

    /// Asks for fresh signed URLs for the media that wants them.
    fn refresh_media(&self) {
        let Some(token) = self.state.borrow().token.clone() else {
            return;
        };
        let ids = self.images.media.take_refresh();
        if !ids.is_empty() {
            self.worker
                .send(Command::RefreshAttachmentUrls { token, ids });
        }
    }

    /// Tells the gateway someone is here, at most every few seconds.
    fn active(&self) {
        if self.activity.get().elapsed() > Duration::from_secs(5) {
            self.activity.set(Instant::now());
            self.worker.send(Command::Activity);
        }
    }

    // ---------------------------------------------------------------------
    // Sign-in and sign-out.

    fn request_code(self: &Rc<Self>, resend: bool) {
        {
            let mut state = self.state.borrow_mut();
            if state.busy {
                return;
            }
            let email = if resend {
                state.email.clone()
            } else {
                self.ui.email.text().trim().to_owned()
            };
            if email.contains('@') {
                state.busy = true;
                state.resending = resend;
                if !resend {
                    state.resends_remaining = MAX_RESENDS;
                }
                state.email.clone_from(&email);
                self.worker.send(Command::RequestCode {
                    generation: state.generation,
                    email,
                });
            }
        }
        self.render();
    }

    fn verify(self: &Rc<Self>) {
        {
            let mut state = self.state.borrow_mut();
            let mut code = self.ui.code.text().to_string();
            caper_client::sign_in::clean_sign_in_code(&mut code);
            if state.busy {
                return;
            }
            let Some(challenge) = state.challenge.clone() else {
                return;
            };
            // As desktop: Enter does what the button can, nothing more.
            if code.len() == 6 && state.attempts_remaining != Some(0) {
                state.busy = true;
                self.worker.send(Command::VerifyCode {
                    generation: state.generation,
                    challenge,
                    code,
                });
            }
        }
        self.render();
    }

    fn landings(&self) -> caper_client::navigation::SpaceLandings {
        caper_client::navigation::SpaceLandings::restore(
            &self
                .prefs
                .get::<String>(caper_client::navigation::SpaceLandings::STORAGE_KEY)
                .unwrap_or_default(),
        )
    }

    /// The next launch, such as after a restart to update, opens here.
    fn save_landing(&self, account: &str, space: &str, channel: &str) {
        let mut landings = self.landings();
        landings.set(
            account,
            caper_client::navigation::SpaceLanding {
                space: space.to_owned(),
                channel: Some(channel.to_owned()),
            },
        );
        if let Some(json) = landings.to_json() {
            self.prefs
                .set(caper_client::navigation::SpaceLandings::STORAGE_KEY, json);
        }
    }

    fn establish(&self, state: &mut State, token: String, account: Account, spaces: Spaces) {
        state.epoch += 1;
        state.admin.feed_live = false;
        state.admin.detail_checked = None;
        // A schedule sent before signing in again is never answered here.
        *self.scheduling.borrow_mut() = scheduling::View::default();
        // Another account's answers say nothing about this one's access.
        state.link_cards.clear();
        state.token = Some(token);
        crate::rows::set_quick_reactions(account.quick_reactions());
        state.drafts.open_for(Some(&drafts_dir()), &account.id);
        // The space and channel this account last had open (as web and the
        // Mac do), else the first space and its first joined channel.
        let saved = self.landings().get(&account.id).cloned();
        state.account = Some(account);
        state.set_spaces(spaces);
        let landing = {
            let ids: Vec<&str> = state.spaces.iter().map(|space| space.id.as_str()).collect();
            caper_client::navigation::initial_space(&ids, saved.as_ref())
        };
        if let Some(saved) = saved
            && landing.as_deref() == Some(saved.space.as_str())
            && let Some(channel) = saved.channel
        {
            // Opened only while still joined; else the first joined one.
            state.last_channel.entry(saved.space).or_insert(channel);
        }
        let opening_space = if state.needs_profile() {
            state.profile_setup = true;
            state.page = Some(Page::Chat);
            None
        } else if let Some(space) = landing {
            // Show the Squishy Caper loading screen (also after signing in from
            // the sign-in page) until the landing space and channel arrive in
            // `navigation_prepared`.
            state.page = None;
            Some(space)
        } else {
            state.page = Some(Page::Chat);
            None
        };
        state.layout += 1;
        if !state.needs_profile() {
            self.check_official_space(state);
        }
        // The DM list, uploads, Klipy, drafts and scheduled messages arrive with `Restore`.
        self.refresh_unread(state);
        if let Some(token) = state.token.clone() {
            self.worker.send(Command::AssetUsage { token });
        }
        self.check_klipy(state);
        self.account_op(state, AccountOperation::LoadBlocks);
        state.settings = settings::AccountSettings::default();
        self.load_notifications(state);
        self.start_notifications(state);
        if let Some(space) = opening_space {
            self.navigate(state, Some(space), None);
        }
    }

    /// Desktop's sign-out: stop the gateway, forget the saved session, revoke
    /// it on the server, and return to sign-in.
    fn sign_out(self: &Rc<Self>) {
        self.close_audio();
        self.clear_recording();
        if let Some(report) = self.report.borrow_mut().take() {
            report.window.destroy();
        }
        self.voice.borrow_mut().leave();
        self.voice.borrow_mut().error = None;
        self.close_forward();
        self.close_profile_editor();
        self.close_settings();
        self.close_inbox();
        for window in [
            self.admin_window.borrow_mut().take().map(|w| w.window),
            self.confirm_window.borrow_mut().take().map(|w| w.window),
        ]
        .into_iter()
        .flatten()
        {
            window.destroy();
        }
        {
            let mut state = self.state.borrow_mut();
            // Edited drafts stay on the server for the next sign-in.
            self.flush_drafts(&mut state);
            let token = state.token.take();
            for reply in state.replies.values() {
                if let Some(cancel) = &reply.cancel {
                    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                if let Some(token) = &token {
                    for file in &reply.files {
                        inbox_files::abandon(&file.file, &self.api, token);
                    }
                }
            }
            let parked = state.parked.take_all();
            // Staged files stop uploading, but those that finished stay: the
            // synced draft keeps them on the server for the next sign-in.
            for file in &state.files {
                file.stop();
            }
            let uploaded: Vec<String> = parked
                .iter()
                .chain(state.voice_sends.iter().map(|send| &send.file))
                .inspect(|file| file.stop())
                .filter_map(|file| file.attachment.as_ref().map(|file| file.id.clone()))
                .collect();
            if let Some(token) = token.clone()
                && !uploaded.is_empty()
            {
                self.worker.send(Command::CancelAssets {
                    token,
                    ids: uploaded,
                });
            }
            state.generation += 1;
            Self::clear_watch(&mut state.calls);
            self.worker.send(Command::StopGateway);
            self.worker.send(Command::StopNotifications);
            self.worker.send(Command::ClearCredential {
                generation: state.generation,
            });
            if let Some(token) = token {
                self.worker.send(Command::Logout {
                    generation: state.generation,
                    token,
                });
            }
            self.worker.showing(None);
            // Another account on this computer must never see these drafts.
            state.drafts.erase();
            let keep = (state.generation, state.epoch + 1, state.email.clone());
            *state = State {
                page: Some(Page::SignIn),
                generation: keep.0,
                epoch: keep.1,
                email: keep.2,
                layout: state.layout + 1,
                rows: std::mem::take(&mut state.rows),
                thread_rows: std::mem::take(&mut state.thread_rows),
                ..State::default()
            };
        }
        self.images.clear_pictures();
        self.forget_emoji();
        self.ui.code.set_text("");
        self.ui.composer.view.buffer().set_text("");
        self.ui.thread_composer.view.buffer().set_text("");
        self.render();
    }

    // ---------------------------------------------------------------------
    // Navigation.

    fn navigate(&self, state: &mut State, space: Option<String>, channel: Option<String>) {
        state.visit_request = None;
        state.feedback_open = false;
        self.leave_conversation(state);
        if state.space != space {
            state.detail = None;
            state.space.clone_from(&space);
            state.presence.clear();
        }
        if let Some(name) = state.detail.as_ref().and_then(|detail| {
            detail
                .channels
                .iter()
                .find(|entry| Some(&entry.id) == channel.as_ref())
                .map(|entry| entry.name.clone())
        }) {
            state.channel_name = name;
        }
        state.channel.clone_from(&channel);
        // Choosing a channel leaves narrow Browse; a space alone keeps it.
        if channel.is_some() {
            self.browsing.set(false);
        }
        // As desktop: snapshot the read position fresh on arrival, before
        // this visit marks anything read, so the divider stays put.
        state.unread_boundary = None;
        state.unread_visit_pending = false;
        state.thread_unread.clear();
        state.thread_unread_dirty = true;
        // The read snapshot goes out with the history, not after it.
        state.unread_snapshot = None;
        if let Some(token) = state.token.clone() {
            state.unread_snapshot = Some((state.navigation, None));
            self.worker.send(Command::LoadUnread {
                epoch: state.epoch,
                revision: state.unread_revision,
                visit: Some(state.navigation),
                token,
            });
        }
        state.restore_draft = Some(
            channel
                .as_ref()
                .map(|channel| state.drafts.get(channel).to_owned())
                .unwrap_or_default(),
        );
        self.prepare(state, space, channel);
    }

    /// Your notes don't exist yet: create the DM with yourself, which then
    /// opens as any created DM does.
    fn create_self_notes(self: &Rc<Self>) {
        let mut state = self.state.borrow_mut();
        let (Some(token), Some(username)) = (
            state.token.clone(),
            state
                .account
                .as_ref()
                .and_then(|account| account.username.clone()),
        ) else {
            return;
        };
        if state.direct_opening {
            return;
        }
        state.direct_opening = true;
        self.worker.send(Command::CreateDirect {
            generation: state.epoch,
            navigation: state.navigation,
            token,
            username,
        });
    }

    fn open_direct(self: &Rc<Self>, id: String) {
        {
            let mut state = self.state.borrow_mut();
            if state.channel.as_deref() == Some(&id) {
                // Narrow Browse goes back to the open DM, as from the inbox.
                state.feedback_open = false;
                drop(state);
                self.set_browsing(false);
                return;
            }
            self.enter_direct(&mut state, id);
        }
        self.render();
    }

    fn enter_direct(&self, state: &mut State, id: String) {
        state.visit_request = None;
        state.feedback_open = false;
        self.leave_conversation(state);
        state.channel_name = state
            .directs
            .iter()
            .find(|direct| direct.id == id)
            .map(|direct| direct.title().to_owned())
            .unwrap_or_default();
        state.channel = Some(id.clone());
        state.direct = Some(id.clone());
        self.browsing.set(false);
        state.restore_draft = Some(state.drafts.get(&id).to_owned());
        self.load_people(state);
        self.prepare(state, None, Some(id));
    }

    fn leave_conversation(&self, state: &mut State) {
        state.marked = None;
        self.reset_conversation(state, true);
    }

    fn reset_conversation(&self, state: &mut State, bump_navigation: bool) {
        self.ui.composer.rich.end();
        for popup in self.suggestions.borrow().iter() {
            popup.hide();
        }
        state.unread_dismissed = None;
        // The composer's unsent text stays with its conversation (an edit
        // in progress is not a draft). Leaving while editing cancels any new
        // edit-only uploads and restores the conversation's stashed files.
        if let Some(Compose::Edit {
            stashed_text,
            stashed_files,
            ..
        }) = state.compose.take()
        {
            self.clear_edit_files(state, true);
            state.files.extend(stashed_files);
            state.files_revision += 1;
            if let Some(channel) = state.channel.clone() {
                state.drafts.set(&channel, &stashed_text);
            }
        } else if let Some(channel) = state.channel.clone() {
            let buffer = self.ui.composer.view.buffer();
            let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), true);
            state.drafts.set(&channel, &text);
        }
        self.set_typing(state, false);
        *self.link_preview.borrow_mut() = Default::default();
        *self.thread_link_preview.borrow_mut() = Default::default();
        state.pending_space = None;
        state.generation += 1;
        if bump_navigation {
            state.navigation += 1;
        }
        state.loading_older = false;
        state.session = None;
        state.session_error = None;
        // Leaving with an unconfirmed send gives it back as that
        // conversation's draft, as a refused one would be.
        if let Some(pending) = state.pending.take().filter(|pending| pending.unconfirmed) {
            state.files.extend(pending.files);
            if pending.thread.is_none() && state.drafts.get(&pending.outgoing.channel).is_empty() {
                state.drafts.set(&pending.outgoing.channel, &pending.text);
            }
        }
        for queued in state.queued_sends.drain(..) {
            state.files.extend(queued.files);
            if queued.thread.is_none() && state.drafts.get(&queued.outgoing.channel).is_empty() {
                state.drafts.set(&queued.outgoing.channel, &queued.text);
            }
        }
        // Leaving the conversation (and its thread) saves their drafts now.
        self.flush_drafts(state);
        state.compose = None;
        state.thread = None;
        state.thread_cache.clear();
        state.thread_prefetch.clear();
        state.thread_subscriptions.clear();
        state.thread_subscription_prefetch.clear();
        state.focused = None;
        state.typers.clear();
        state.reactions.clear();
        state.reactors.clear();
        state.reactors_view = None;
        state.history = None;
        state.context_window = None;
        state.has_newer = false;
        state.context_loading = false;
        state.expanded_quotes.clear();
        state.files_revision += 1;
        state.direct = None;
        state.visit = None;
        state.report_thread = None;
        state.jump_to = None;
        if let Some(pins) = self.pins.borrow_mut().take() {
            pins.popover.popdown();
        }
        state.status = "Loading…".into();
        state.error = None;
        state.retry = None;
        state.send_error = None;
        state.layout += 1;
        // DMs started or answered elsewhere appear as you move around.
        self.load_directs(state);
        self.check_klipy(state);
    }

    fn prepare(&self, state: &mut State, space: Option<String>, channel: Option<String>) {
        // A voice message sending on its own belongs to its conversation.
        self.discard_voice_sends(state, channel.as_deref());
        for file in state.parked.take_all() {
            self.release_file(state, file);
        }
        // A report's conversation, read without joining it.
        let visit = space.is_none()
            && state
                .visit_request
                .as_ref()
                .is_some_and(|request| channel.as_ref() == Some(&request.target.channel));
        let preferred = if channel.is_none() {
            space
                .as_deref()
                .and_then(|id| state.last_channel.get(id).cloned())
        } else {
            None
        };
        self.worker.send(Command::PrepareNavigation {
            generation: state.generation,
            navigation: state.navigation,
            token: state.token.clone(),
            space,
            channel,
            name: state.name(),
            cached: None,
            visit,
            preferred,
        });
    }

    fn sync_rail_selection(&self, selected: Option<&str>) {
        for (id, button) in self.rail_buttons.borrow().iter() {
            if selected == Some(id.as_str()) {
                button.add_css_class("selected");
            } else {
                button.remove_css_class("selected");
            }
        }
    }

    fn sync_rail_glow(&self, state: &State, selected_space: Option<&str>) {
        // The selected space's glow, in its icon's colours (Caper green for
        // an initial), plus the active channel or DM row in the sidebar.
        let glow_colors = state
            .spaces
            .iter()
            .map(|space| {
                space
                    .icon()
                    .map_or(caper_client::space_glow::DEFAULT_COLORS, |icon| {
                        self.images.glow_colors(&crate::images::Avatar {
                            name: space.name.clone(),
                            mascot: None,
                            picture: Some((
                                icon.asset.to_owned(),
                                icon.url.unwrap_or_default().to_owned(),
                            )),
                        })
                    })
            })
            .collect();
        let in_direct = state.direct.is_some();
        let me = state.account.as_ref().map(|account| account.id.as_str());
        let dm_avatar_colors = |id: &str| -> [caper_client::space_glow::Rgb; 2] {
            if let Some(direct) = state.directs.iter().find(|d| d.id == id) {
                if me.is_some_and(|me| direct.is_with(me))
                    && let Some(account) = &state.account
                {
                    let display = account
                        .display_name
                        .clone()
                        .filter(|n| !n.trim().is_empty())
                        .or_else(|| account.username.clone())
                        .unwrap_or_else(|| "You".into());
                    return self.images.glow_colors(&Avatar::new(
                        &display,
                        account.avatar_id,
                        &account.avatar_asset,
                        &account.avatar_url,
                    ));
                }
                return self.images.glow_colors(&peer_avatar(direct));
            }
            caper_client::space_glow::DEFAULT_COLORS
        };
        let mut dm_rows = Vec::new();
        let mut dm_colors = Vec::new();
        for (i, id) in self.direct_ids.borrow().iter().enumerate() {
            if id == NEW_MESSAGE || id == SELF_NOTES {
                continue;
            }
            if let Some(row) = self.ui.directs.row_at_index(i as i32) {
                dm_rows.push(row);
                dm_colors.push(dm_avatar_colors(id));
            }
        }
        let active_dm_colors = state.direct.as_deref().map(dm_avatar_colors);
        let active_row = if in_direct {
            state
                .direct
                .as_deref()
                .and_then(|id| Some((format!("dm:{id}"), self.ui.directs.selected_row()?)))
        } else {
            state
                .channel
                .as_deref()
                .and_then(|id| Some((format!("ch:{id}"), self.ui.channels.selected_row()?)))
        };
        let selected = if in_direct {
            None
        } else {
            selected_space.and_then(|id| {
                Some((
                    state.spaces.iter().position(|space| space.id == id)?,
                    id.to_owned(),
                ))
            })
        };
        self.ui.rail_glow.set_nav(crate::glow::NavState {
            tiles: self
                .rail_buttons
                .borrow()
                .iter()
                .map(|(_, button)| button.clone())
                .collect(),
            colors: glow_colors,
            selected,
            active_row,
            in_direct,
            active_dm_colors,
            dm_rows,
            dm_colors,
        });
    }

    fn select_space(self: &Rc<Self>, id: String) {
        let deferred = {
            let mut state = self.state.borrow_mut();
            if state.space.as_deref() == Some(&id) && state.direct.is_none() {
                if state.pending_space.take().is_some() {
                    state.navigation += 1;
                    self.sync_rail_selection(Some(&id));
                    self.sync_rail_glow(&state, Some(&id));
                }
                return;
            }
            if state.detail.is_some() || state.direct.is_some() {
                if state.pending_space.as_deref() == Some(&id) {
                    return;
                }
                state.visit_request = None;
                state.feedback_open = false;
                state.pending_space = Some(id.clone());
                state.navigation += 1;
                state.unread_snapshot = None;
                if let Some(token) = state.token.clone() {
                    state.unread_snapshot = Some((state.navigation, None));
                    self.worker.send(Command::LoadUnread {
                        epoch: state.epoch,
                        revision: state.unread_revision,
                        visit: Some(state.navigation),
                        token,
                    });
                }
                self.prepare(&mut state, Some(id.clone()), None);
                if state.direct.is_none() {
                    self.sync_rail_selection(Some(&id));
                    self.sync_rail_glow(&state, Some(&id));
                }
                true
            } else {
                self.navigate(&mut state, Some(id), None);
                false
            }
        };
        if !deferred {
            self.render();
        }
    }

    fn reload(&self, state: &mut State) {
        match state.direct.clone() {
            Some(direct) => {
                self.leave_conversation(state);
                state.channel = Some(direct.clone());
                state.direct = Some(direct.clone());
                state.restore_draft = Some(state.drafts.get(&direct).to_owned());
                self.prepare(state, None, Some(direct));
            }
            None => {
                let (space, channel) = (state.space.clone(), state.channel.clone());
                self.navigate(state, space, channel);
            }
        }
    }

    fn connect_gateway(&self, state: &mut State, channel: String) {
        state.status = "Connecting…".into();
        self.worker.send(Command::Connect {
            generation: state.generation,
            token: state.token.clone(),
            channel,
            cursor: state.timeline.cursor(),
            presence: state
                .detail
                .as_ref()
                .filter(|_| state.token.is_some())
                .map(|detail| (detail.space.id.clone(), Vec::new())),
            media: self.media_watch(state),
        });
    }

    fn join(self: &Rc<Self>) {
        {
            let mut state = self.state.borrow_mut();
            let (Some(token), Some(space), Some(channel)) = (
                state.token.clone(),
                state.space.clone(),
                state.channel.clone(),
            ) else {
                return;
            };
            if state.joining {
                return;
            }
            state.joining = true;
            state.error = None;
            self.worker.send(Command::Admin {
                generation: state.generation,
                token,
                operation: AdminOperation::JoinChannel { space, channel },
            });
        }
        self.render();
    }

    fn load_older(self: &Rc<Self>) {
        let Ok(mut state) = self.state.try_borrow_mut() else {
            return;
        };
        if state.loading_older || !state.has_more {
            return;
        }
        let Some(channel) = state.channel.clone() else {
            return;
        };
        let Some(before) = state
            .timeline
            .messages()
            .find(|message| message.is_channel_message())
            .map(|message| message.seq.clone())
        else {
            return;
        };
        state.loading_older = true;
        state.request += 1;
        self.worker.send(Command::LoadOlder {
            generation: state.generation,
            request: state.request,
            token: state.token.clone(),
            channel,
            before,
        });
    }

    // ---------------------------------------------------------------------
    // Unread state and DMs.

    /// The desktop's New message dialog, as web's: a "To" field holding a
    /// pill per chosen person ahead of its text, with known people
    /// suggested below it. A pick, or Enter on an exact username (looked up
    /// when unknown), adds a pill; Enter on empty text or the primary
    /// button opens it. Nobody else (just you) opens your notes, one other
    /// person a DM, more start a group of up to 10, and a group with
    /// exactly these people offers to open it or start another.
    fn open_start_direct(self: &Rc<Self>) {
        self.close_start_direct();
        {
            let mut state = self.state.borrow_mut();
            if state.token.is_none() {
                return;
            }
            state.direct_lookup += 1;
            state.direct_finding = false;
            state.direct_opening = false;
            state.direct_recipient = None;
            state.direct_submit = false;
            state.direct_error = None;
            state.direct_chosen.clear();
            state.direct_existing = None;
            self.load_people(&state);
        }
        let window = gtk::Window::builder()
            .transient_for(&self.ui.window)
            .modal(true)
            .title("New message")
            .default_width(420)
            .resizable(false)
            .build();
        close_on_escape(&window);
        window.add_css_class("caper");
        window.add_css_class("dialog");
        let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
        root.add_css_class("dialog-body");
        root.append(&label("New message", &["dialog-title"]));
        let note = label(caper_client::model::NEW_MESSAGE_NOTE, &["muted"]);
        note.set_wrap(true);
        root.append(&note);
        let to = gtk::Box::new(gtk::Orientation::Vertical, 6);
        to.append(&label("To", &["field"]));
        root.append(&to);
        let field = crate::people::PeopleField::new(self.images.clone(), "To");
        // The field's box, styled as an entry: pills, then a frameless
        // entry taking the rest of the last line.
        let pills: gtk::Box = named("GtkBox", "People in this conversation");
        pills.set_layout_manager(Some(crate::wrap::WrapLayout::default()));
        pills.add_css_class("token-field");
        field.root.remove(&field.entry);
        field.entry.set_has_frame(false);
        field.entry.set_width_chars(12);
        field.entry.add_css_class("token-entry");
        pills.append(&field.entry);
        field.root.prepend(&pills);
        let click = gtk::GestureClick::new();
        let entry = field.entry.downgrade();
        click.connect_pressed(move |_, _, _, _| {
            if let Some(entry) = entry.upgrade() {
                entry.grab_focus_without_selecting();
            }
        });
        pills.add_controller(click);
        to.append(&field.root);
        let error = label("", &["error"]);
        error.set_wrap(true);
        error.set_visible(false);
        root.append(&error);
        let existing = gtk::Box::new(gtk::Orientation::Vertical, 6);
        existing.append(&label(caper_client::model::EXISTING_GROUP_NOTE, &[]));
        let choices = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let open_existing = gtk::Button::with_label("Open");
        let start_new = gtk::Button::with_label("Start a new group");
        choices.append(&open_existing);
        choices.append(&start_new);
        existing.append(&choices);
        existing.set_visible(false);
        root.append(&existing);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        buttons.set_halign(gtk::Align::End);
        let cancel = gtk::Button::with_label("Cancel");
        let open = gtk::Button::with_label("Open conversation");
        open.add_css_class("primary");
        buttons.append(&cancel);
        buttons.append(&open);
        root.append(&buttons);
        window.set_child(Some(&root));

        let app = self.clone();
        field.connect_changed(move |_| {
            {
                let mut state = app.state.borrow_mut();
                state.direct_lookup += 1;
                state.direct_finding = false;
                state.direct_recipient = None;
                state.direct_submit = false;
                state.direct_error = None;
                state.direct_existing = None;
            }
            app.render_start_direct();
        });
        let app = self.clone();
        field.connect_picked(move |username| {
            let person = app
                .state
                .borrow()
                .people
                .iter()
                .flatten()
                .find(|person| person.username == username)
                .cloned();
            if let Some(person) = person {
                app.add_direct_person(person);
            }
        });
        // Backspace in empty text removes the last pill.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(app) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let empty = app
                .direct_dialog
                .borrow()
                .as_ref()
                .is_some_and(|dialog| dialog.field.text().is_empty());
            if key != gdk::Key::BackSpace || !empty {
                return glib::Propagation::Proceed;
            }
            {
                let mut state = app.state.borrow_mut();
                if state.direct_finding
                    || state.direct_opening
                    || state.direct_chosen.pop().is_none()
                {
                    return glib::Propagation::Proceed;
                }
                state.direct_existing = None;
                state.direct_error = None;
            }
            app.render_start_direct();
            glib::Propagation::Stop
        });
        field.entry.add_controller(keys);
        let app = self.clone();
        field
            .entry
            .connect_activate(move |_| app.submit_start_direct(false));
        let app = self.clone();
        open.connect_clicked(move |_| app.submit_start_direct(true));
        let app = self.clone();
        open_existing.connect_clicked(move |_| {
            let id = app.state.borrow().direct_existing.clone();
            if let Some(id) = id {
                app.close_start_direct();
                app.open_direct(id);
            }
        });
        let app = self.clone();
        start_new.connect_clicked(move |_| app.start_direct(true));
        let app = self.clone();
        cancel.connect_clicked(move |_| app.close_start_direct());
        let app = Rc::downgrade(self);
        window.connect_close_request(move |_| {
            if let Some(app) = app.upgrade() {
                app.direct_dialog.borrow_mut().take();
            }
            glib::Propagation::Proceed
        });
        *self.direct_dialog.borrow_mut() = Some(DirectDialog {
            window: window.clone(),
            field: field.clone(),
            pills,
            shown: RefCell::default(),
            error,
            existing,
            open_existing,
            start_new,
            open,
        });
        self.render_start_direct();
        window.present();
        field.entry.grab_focus();
    }

    fn close_start_direct(&self) {
        let dialog = self.direct_dialog.borrow_mut().take();
        if let Some(dialog) = dialog {
            dialog.window.destroy();
        }
    }

    /// The person exactly `text` names without a lookup: you, or one of
    /// the known people.
    fn direct_known(state: &State, text: &str) -> Option<caper_client::model::Person> {
        if text.is_empty() {
            return None;
        }
        if let Some(account) = &state.account
            && account.username.as_deref() == Some(text)
        {
            return Some(caper_client::model::Person {
                admin: false,
                id: account.id.clone(),
                username: text.to_owned(),
                display_name: account
                    .display_name
                    .clone()
                    .unwrap_or_else(|| text.to_owned()),
                avatar_id: account.avatar_id,
                avatar_asset: account.avatar_asset.clone(),
                avatar_url: account.avatar_url.clone(),
            });
        }
        state
            .people
            .iter()
            .flatten()
            .find(|person| person.username == text)
            .cloned()
    }

    /// The pills other than you: whom the conversation is with.
    fn direct_others(state: &State) -> Vec<&caper_client::model::Person> {
        let me = state.account.as_ref().map(|account| account.id.as_str());
        state
            .direct_chosen
            .iter()
            .filter(|person| Some(person.id.as_str()) != me)
            .collect()
    }

    /// Adds `person` as a pill (once, while there is room) and empties the
    /// text for the next name.
    fn add_direct_person(self: &Rc<Self>, person: caper_client::model::Person) {
        let Some(field) = self
            .direct_dialog
            .borrow()
            .as_ref()
            .map(|dialog| dialog.field.clone())
        else {
            return;
        };
        {
            let mut state = self.state.borrow_mut();
            let full = state.direct_chosen.len() + 1 >= caper_client::model::GROUP_MEMBER_LIMIT;
            if !full && !state.direct_chosen.iter().any(|item| item.id == person.id) {
                state.direct_chosen.push(person);
                state.direct_existing = None;
                state.direct_error = None;
            }
        }
        // Resets the lookup through the field's change handler.
        field.entry.set_text("");
        self.render_start_direct();
        field.entry.grab_focus_without_selecting();
    }

    /// Enter (`open` false) or the primary button (`open` true). Typed
    /// text becomes a pill first, looked up when nobody known has that
    /// username; then the button, or Enter in empty text, opens the
    /// conversation.
    fn submit_start_direct(self: &Rc<Self>, open: bool) {
        let Some(text) = self
            .direct_dialog
            .borrow()
            .as_ref()
            .map(|dialog| dialog.field.text())
        else {
            return;
        };
        if !text.is_empty() {
            let known = {
                let state = self.state.borrow();
                if state.direct_finding || state.direct_opening {
                    return;
                }
                Self::direct_known(&state, &text)
            };
            match known {
                Some(person) => {
                    self.add_direct_person(person);
                    if !open {
                        return;
                    }
                }
                None => {
                    {
                        let mut state = self.state.borrow_mut();
                        let Some(token) = state.token.clone() else {
                            return;
                        };
                        if text.len() < 3 {
                            return;
                        }
                        state.direct_lookup += 1;
                        state.direct_finding = true;
                        state.direct_submit = open;
                        state.direct_error = None;
                        self.worker.send(Command::LookupDirect {
                            generation: state.epoch,
                            navigation: state.navigation,
                            request: state.direct_lookup,
                            token,
                            username: text,
                        });
                    }
                    self.render_start_direct();
                    return;
                }
            }
        }
        {
            let mut state = self.state.borrow_mut();
            if state.token.is_none() || state.direct_finding || state.direct_opening {
                return;
            }
            if state.direct_chosen.is_empty() {
                return;
            }
            state.direct_error = None;
            let others: Vec<String> = Self::direct_others(&state)
                .iter()
                .map(|person| person.id.clone())
                .collect();
            if others.len() > 1
                && let Some(me) = state.account.as_ref().map(|account| account.id.clone())
            {
                let ids: Vec<&str> = std::iter::once(me.as_str())
                    .chain(others.iter().map(String::as_str))
                    .collect();
                if let Some(existing) = caper_client::model::group_with(&state.directs, &ids) {
                    state.direct_existing = Some(existing.id.clone());
                    drop(state);
                    self.render_start_direct();
                    return;
                }
            }
        }
        self.start_direct(false);
    }

    /// Just you opens your notes, one other person a DM; several start a
    /// group (`separate` even when one with exactly them exists).
    fn start_direct(self: &Rc<Self>, separate: bool) {
        {
            let mut state = self.state.borrow_mut();
            let Some(token) = state.token.clone() else {
                return;
            };
            if state.direct_opening {
                return;
            }
            let mut usernames: Vec<String> = Self::direct_others(&state)
                .into_iter()
                .map(|person| person.username.clone())
                .collect();
            if usernames.is_empty() {
                // Only you are chosen: your notes.
                usernames.extend(
                    state
                        .direct_chosen
                        .first()
                        .map(|person| person.username.clone()),
                );
            }
            let command = match usernames.len() {
                0 => return,
                1 => Command::CreateDirect {
                    generation: state.epoch,
                    navigation: state.navigation,
                    token,
                    username: usernames.remove(0),
                },
                _ => Command::CreateGroup {
                    generation: state.epoch,
                    navigation: state.navigation,
                    token,
                    usernames,
                    separate,
                },
            };
            state.direct_error = None;
            state.direct_opening = true;
            self.worker.send(command);
        }
        self.render_start_direct();
    }

    fn render_start_direct(self: &Rc<Self>) {
        let dialog = self.direct_dialog.borrow();
        let Some(dialog) = dialog.as_ref() else {
            return;
        };
        let state = self.state.borrow();
        let text = dialog.field.text();
        let pending = state.direct_finding || state.direct_opening;
        let me = state.account.as_ref().map(|account| account.id.as_str());
        let full = state.direct_chosen.len() + 1 >= caper_client::model::GROUP_MEMBER_LIMIT;
        let people: Vec<mentions::Person> = state
            .people
            .iter()
            .flatten()
            .filter(|_| !pending)
            .filter(|person| Some(person.id.as_str()) != me)
            .filter(|person| !state.direct_chosen.iter().any(|item| item.id == person.id))
            .map(mentions::Person::from)
            .collect();
        dialog.field.set_people(people);
        dialog.field.entry.set_editable(!pending && !full);
        dialog.field.entry.set_placeholder_text(Some(if full {
            caper_client::model::GROUP_FULL_PLACEHOLDER
        } else if state.direct_chosen.is_empty() {
            "@username"
        } else {
            "Add someone else"
        }));
        // The pills, ahead of the text: rebuilt when they change, and only
        // new ones arrive.
        let ids: Vec<String> = state
            .direct_chosen
            .iter()
            .map(|person| person.id.clone())
            .collect();
        let mut shown = dialog.shown.borrow_mut();
        if shown.as_ref() != Some(&(ids.clone(), pending)) {
            let before: HashSet<String> = shown
                .as_ref()
                .map(|(ids, _)| ids.iter().cloned().collect())
                .unwrap_or_default();
            let entry: &gtk::Widget = dialog.field.entry.upcast_ref();
            let mut child = dialog.pills.first_child();
            while let Some(item) = child {
                child = item.next_sibling();
                if &item != entry {
                    dialog.pills.remove(&item);
                }
            }
            for person in &state.direct_chosen {
                let pill = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                pill.add_css_class("pill");
                if !before.contains(&person.id) {
                    pill.add_css_class("arriving");
                }
                let avatar = AvatarView::new(20, false);
                avatar.set(
                    &self.images,
                    &Avatar::new(
                        &person.display_name,
                        person.avatar_id,
                        &person.avatar_asset,
                        &person.avatar_url,
                    ),
                );
                avatar.root.set_valign(gtk::Align::Center);
                pill.append(&avatar.root);
                let name = label(&person.display_name, &[]);
                name.set_ellipsize(gtk::pango::EllipsizeMode::End);
                name.set_max_width_chars(18);
                pill.append(&name);
                let remove: gtk::Button =
                    named("GtkButton", &format!("Remove {}", person.display_name));
                remove.set_tooltip_text(Some("Remove"));
                remove.set_child(Some(&self.images.icon_image(Icon::Close, "#b9bcbe", 12)));
                remove.add_css_class("flat");
                remove.add_css_class("pill-remove");
                remove.set_valign(gtk::Align::Center);
                remove.set_sensitive(!pending);
                let (weak, id) = (Rc::downgrade(self), person.id.clone());
                remove.connect_clicked(move |_| {
                    if let Some(app) = weak.upgrade() {
                        {
                            let mut state = app.state.borrow_mut();
                            state.direct_chosen.retain(|item| item.id != id);
                            state.direct_existing = None;
                            state.direct_error = None;
                        }
                        let app = app.clone();
                        // Not while this pill's own click is being handled.
                        glib::idle_add_local_once(move || {
                            app.render_start_direct();
                            let field = app
                                .direct_dialog
                                .borrow()
                                .as_ref()
                                .map(|dialog| dialog.field.clone());
                            if let Some(field) = field {
                                field.entry.grab_focus_without_selecting();
                            }
                        });
                    }
                });
                pill.append(&remove);
                pill.insert_before(&dialog.pills, Some(entry));
            }
            *shown = Some((ids, pending));
        }
        drop(shown);
        let existing = state
            .direct_existing
            .as_ref()
            .and_then(|id| state.directs.iter().find(|direct| &direct.id == id));
        dialog.existing.set_visible(existing.is_some());
        if let Some(existing) = existing {
            dialog
                .open_existing
                .set_label(&format!("Open {}", existing.title()));
        }
        dialog.open_existing.set_sensitive(!pending);
        dialog.start_new.set_sensitive(!pending);
        // Typed text counts as one more person: known, or looked up when
        // the button is pressed.
        let known = Self::direct_known(&state, &text);
        let typed_other = match &known {
            Some(person) => {
                Some(person.id.as_str()) != me
                    && !state.direct_chosen.iter().any(|item| item.id == person.id)
            }
            None => !text.is_empty(),
        };
        let others = Self::direct_others(&state).len() + usize::from(typed_other);
        dialog.open.set_label(if state.direct_opening {
            "Opening…"
        } else if state.direct_finding {
            "Finding…"
        } else if others > 1 {
            "Start group"
        } else {
            "Open conversation"
        });
        dialog.open.set_sensitive(
            !pending
                && if text.is_empty() {
                    !state.direct_chosen.is_empty()
                } else {
                    known.is_some() || text.len() >= 3
                },
        );
        let error = state.direct_error.as_deref().unwrap_or_default();
        dialog.error.set_label(error);
        dialog.error.set_visible(!error.is_empty());
    }

    /// The desktop's Pins: the conversation's pinned messages, newest pin
    /// first, each with Go to message.
    fn open_pins(self: &Rc<Self>, anchor: &gtk::Widget) {
        if let Some(pins) = self.pins.borrow_mut().take() {
            pins.popover.popdown();
        }
        let popover = gtk::Popover::new();
        popover.add_css_class("pins");
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.set_size_request(560, -1);
        // As web: the title with "Close pins", which takes the first focus.
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let title = label("Pins", &["dialog-title"]);
        title.set_hexpand(true);
        header.append(&title);
        let close: gtk::Button = named("GtkButton", "Close pins");
        close.set_tooltip_text(Some("Close"));
        close.set_child(Some(&self.images.icon_image(Icon::Close, "#b9bcbe", 18)));
        close.add_css_class("flat");
        close.set_valign(gtk::Align::Center);
        let (weak, app) = (popover.downgrade(), Rc::downgrade(self));
        close.connect_clicked(move |_| {
            if let Some(popover) = weak.upgrade() {
                popover.popdown();
            }
            if let Some(app) = app.upgrade() {
                app.focus_composer();
            }
        });
        header.append(&close);
        root.append(&header);
        let list = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(640)
            .child(&list)
            .build();
        root.append(&scroller);
        popover.set_child(Some(&root));
        let app = Rc::downgrade(self);
        popover.connect_closed(move |_| {
            if let Some(app) = app.upgrade()
                && let Ok(mut pins) = app.pins.try_borrow_mut()
            {
                pins.take();
            }
        });
        *self.pins.borrow_mut() = Some(PinsView {
            popover: popover.clone(),
            list,
            rows: Vec::new(),
            cards: Vec::new(),
        });
        popup(&popover, anchor);
        self.render_pins();
        close.grab_focus();
    }

    fn render_pins(self: &Rc<Self>) {
        let Ok(mut pins) = self.pins.try_borrow_mut() else {
            return;
        };
        let Some(view) = pins.as_mut() else {
            return;
        };
        let rows = {
            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            let me = state.account.as_ref().map(|account| account.id.clone());
            let author = state
                .session
                .as_ref()
                .map(|session| session.author.id.clone());
            let joined = state.session.is_some() && state.joined();
            let revealed = self.images.media.revealed.borrow();
            let blocked = state.blocked_ids();
            let viewer = rows::Viewer {
                thread_unread: &state.thread_unread,
                reactors: &state.reactors,
                expanded_quotes: &state.expanded_quotes,
                link_cards: &state.link_cards,
                revealed: &revealed,
                blocked: &blocked,
                shown_blocked: &state.shown_blocked,
                me: me.as_deref(),
                author: author.as_deref(),
                joined,
                bits: state.channel_bits(),
                in_thread: true,
                surface: "pins",
                images: &self.images,
                reactions: &state.reactions,
                editing_id: None,
            };
            let pinned: Vec<Message> = state.timeline.pinned_messages().cloned().collect();
            pinned
                .iter()
                .flat_map(|message| {
                    rows::build(
                        std::iter::once(message),
                        None,
                        &mut state.markup,
                        &mut rows::Cache::default(),
                        &viewer,
                    )
                })
                .map(|row| {
                    let mut row = Rc::unwrap_or_clone(row);
                    row.grouped = false;
                    row.day = None;
                    row
                })
                .collect::<Vec<Row>>()
        };
        // A new list is empty but still needs its empty state.
        if rows == view.rows && view.list.first_child().is_some() {
            return;
        }
        while let Some(child) = view.list.first_child() {
            view.list.remove(&child);
        }
        view.cards.clear();
        if rows.is_empty() {
            let empty = gtk::Box::new(gtk::Orientation::Vertical, 4);
            empty.add_css_class("pins-empty");
            empty.append(&crate::squishy::build_squishy_area(
                116,
                self.squish_reporter(),
            ));
            empty.append(&label("No pinned messages.", &["field"]));
            empty.append(&label(
                "Messages you pin will appear here.",
                &["muted", "small"],
            ));
            view.list.append(&empty);
        }
        let weak = Rc::downgrade(self);
        let handler: rows::Handler = Rc::new(move |action| {
            if let Some(app) = weak.upgrade() {
                app.row_action(action, false);
            }
        });
        for row in &rows {
            let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
            card.add_css_class("pin-card");
            if row.pinned_own {
                card.add_css_class("own");
            }
            let standalone = rows::Standalone::new(&self.images, row, &handler);
            // The card carries the wash.
            standalone.root().remove_css_class("pin-wash");
            standalone.root().remove_css_class("pin-wash-own");
            card.append(standalone.root());
            let go = gtk::Button::with_label("Go to message");
            go.add_css_class("flat");
            go.set_halign(gtk::Align::End);
            let (weak, id) = (Rc::downgrade(self), row.id.clone());
            go.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.go_to_message(id.clone());
                }
            });
            card.append(&go);
            // As web: a plain click on the card goes there too; buttons, links,
            // profiles, quotes and text selection keep theirs.
            let click = gtk::GestureClick::new();
            // Ahead of the selectable body label, which takes its clicks.
            click.set_propagation_phase(gtk::PropagationPhase::Capture);
            let (weak, id) = (Rc::downgrade(self), row.id.clone());
            click.connect_released(move |gesture, presses, x, y| {
                let Some(card) = gesture.widget() else {
                    return;
                };
                let target = card.pick(x, y, gtk::PickFlags::DEFAULT);
                let own = std::iter::successors(target, gtk::Widget::parent)
                    .take_while(|widget| widget != &card)
                    .any(|widget| {
                        widget.is::<gtk::Button>()
                            || widget.cursor().and_then(|cursor| cursor.name()).as_deref()
                                == Some("pointer")
                            || widget
                                .downcast_ref::<gtk::Label>()
                                .is_some_and(|label| label.current_uri().is_some())
                    });
                if presses == 1
                    && !own
                    && !selects_text(&card)
                    && let Some(app) = weak.upgrade()
                {
                    app.go_to_message(id.clone());
                }
            });
            card.add_controller(click);
            view.list.append(&card);
            view.cards.push(standalone);
        }
        view.rows = rows;
    }

    /// Closes Pins and scrolls to `id`, loading earlier pages until it is
    /// in the list; a thread reply opens its thread.
    fn go_to_message(self: &Rc<Self>, id: String) {
        let root = self
            .state
            .borrow()
            .timeline
            .pinned_messages()
            .find(|message| message.id == id)
            .and_then(|message| message.thread_root_id.clone());
        self.jump_to_message(id, root);
    }

    fn continue_jump(self: &Rc<Self>) {
        let (position, more) = {
            let state = self.state.borrow();
            let Some(id) = &state.jump_to else {
                return;
            };
            (
                state.rows.iter().position(|row| &row.id == id),
                state.has_more && !state.loading_older,
            )
        };
        match position {
            Some(position) => {
                self.state.borrow_mut().jump_to = None;
                self.follow.set(false);
                let _ = self.ui.list.view.activate_action(
                    "list.scroll-to-item",
                    Some(&u32::try_from(position).unwrap_or_default().to_variant()),
                );
                // A target already in view at the end doesn't scroll, so
                // nothing else would resume following new messages.
                let app = self.clone();
                glib::idle_add_local_once(move || {
                    let adjustment = app.ui.list.scroller.vadjustment();
                    let bottom = adjustment.upper() - adjustment.page_size();
                    app.follow.set(adjustment.value() >= bottom - 48.0);
                });
            }
            None if more => self.load_older(),
            None => {
                let loading = self.state.borrow().loading_older;
                if !loading {
                    self.state.borrow_mut().jump_to = None;
                }
            }
        }
    }

    /// An account-scoped request (blocks, invitations, settings), fenced by
    /// the sign-in epoch.
    fn account_op(&self, state: &State, operation: AccountOperation) {
        if let Some(token) = state.token.clone() {
            self.worker.send(Command::Account {
                epoch: state.epoch,
                token,
                operation,
            });
        }
    }

    fn account_result(&self, state: &mut State, result: AccountResult) {
        match result {
            AccountResult::Blocks(Ok(blocks)) => {
                state.blocks = Some(blocks);
                state.settings.blocks_error = None;
            }
            AccountResult::Blocks(Err(error)) => state.settings.blocks_error = Some(error),
            AccountResult::Privacy(result) => match result {
                // A save in flight owns the shown value.
                Ok(value) if !state.settings.privacy_saving => state.settings.privacy = Some(value),
                Ok(_) => {}
                Err(error) => state.settings.privacy_error = Some(error),
            },
            AccountResult::PrivacySaved { previous, result } => {
                state.settings.privacy_saving = false;
                match result {
                    Ok(value) => {
                        state.settings.privacy = Some(value);
                        state.settings.privacy_error = None;
                    }
                    Err(error) => {
                        state.settings.privacy = previous;
                        state.settings.privacy_error = Some(format!("Could not save: {error}"));
                    }
                }
            }
            AccountResult::TypingStatus(result) => match result {
                // A save in flight owns the shown value.
                Ok(status) if !state.settings.typing_saving => {
                    state.settings.typing_saved(status);
                    state.settings.typing_error = None;
                }
                Ok(_) => {}
                Err(error) => state.settings.typing_error = Some(error),
            },
            AccountResult::TypingStatusSaved(result) => {
                state.settings.typing_saving = false;
                match result {
                    Ok(status) => {
                        if let Some(account) = state.account.as_mut() {
                            account.typing_status = Some(status.clone());
                        }
                        state.settings.typing_saved(status);
                        // The draft takes the saved value even when it was
                        // already shown (the word as the server tidied it).
                        state.settings.typing_loaded += 1;
                        state.settings.typing_error = None;
                        state.settings.typing_notice = true;
                    }
                    Err(error) => {
                        state.settings.typing_error = Some(format!("Could not save: {error}"));
                    }
                }
            }
            AccountResult::Notifications { revision, result } => {
                state.settings.notifications.finish_load(revision, result);
                state.layout += 1;
            }
            AccountResult::NotificationsSaved { scope, result } => {
                // A change made while this one saved goes next.
                if let Some(change) = state.settings.notifications.finish_save(&scope, result) {
                    if scope == Scope::Account {
                        state.settings.pause_error = settings::pause_error(&change);
                    }
                    self.account_op(state, AccountOperation::SaveNotifications { scope, change });
                }
                state.layout += 1;
            }
            result @ (AccountResult::Accepted { .. } | AccountResult::Declined { .. }) => {
                self.request_result(state, result)
            }
            result @ AccountResult::Group { .. } => self.group_result(state, result),
            AccountResult::Block {
                account,
                blocked,
                request,
                result,
            } => {
                state.block_busy = false;
                state.layout += 1;
                let open = state
                    .open_peer_direct()
                    .is_some_and(|direct| direct.is_with(&account.id));
                let card = state.card.as_mut().filter(|card| card.person == account.id);
                if let Err(error) = result {
                    match card {
                        Some(card) => card.error = Some(error),
                        // The request or blocked bar shows its own.
                        None if open => state.requests.error = Some(error),
                        None => {
                            state.fading_error = Some(error.clone());
                            state.error = Some(error);
                        }
                    }
                    return;
                }
                if open {
                    state.requests.error = None;
                }
                if !blocked && let Some(card) = card {
                    card.status = Some("Unblocked.".into());
                }
                let blocks = state.blocks.get_or_insert_with(Vec::new);
                blocks.retain(|entry| entry.id != account.id);
                if blocked {
                    blocks.insert(0, account.clone());
                }
                for direct in &mut state.directs {
                    if direct.is_with(&account.id) {
                        direct.blocked = blocked;
                    }
                }
                if blocked {
                    // Blocking also declines their pending request.
                    let requests: Vec<String> = state
                        .incoming_requests()
                        .filter(|direct| direct.is_with(&account.id))
                        .map(|direct| direct.id.clone())
                        .chain(request)
                        .collect();
                    for id in requests {
                        self.leave_request(state, &id);
                    }
                }
            }
            result @ (AccountResult::DefaultInviteLink { .. }
            | AccountResult::InviteLinks { .. }
            | AccountResult::InviteLinkCreated { .. }
            | AccountResult::InviteLinkRevoked { .. }
            | AccountResult::VanityLink { .. }
            | AccountResult::JoinChannel { .. }
            | AccountResult::InvitePreview { .. }
            | AccountResult::InviteJoined { .. }) => self.invite_result(state, result),
            result @ (AccountResult::OfficialSpace(_)
            | AccountResult::OfficialSpaceJoined(_)
            | AccountResult::OfficialSpaceDismissed(_)) => self.official_result(state, result),
            AccountResult::MemberPage {
                space,
                after,
                query,
                result,
            } => self.member_page(state, &space, after, query, result),
            AccountResult::Invitation {
                space,
                user,
                request,
                result,
            } => {
                if let Some(card) = state.card.as_mut().filter(|card| {
                    card.person == user
                        && card.inviting.as_ref() == Some(&(request, space.id.clone()))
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
                }
            }
        }
    }

    /// Refreshes `GET /api/people`; the previous list stays until it answers.
    fn load_people(&self, state: &State) {
        if let Some(token) = state.token.clone() {
            self.worker.send(Command::LoadPeople {
                generation: state.epoch,
                token,
            });
        }
    }

    fn load_directs(&self, state: &State) {
        if let Some(token) = state.token.clone() {
            // Fenced by the account, not a conversation: navigation follows.
            self.worker.send(Command::LoadDirects {
                generation: state.epoch,
                token,
            });
        }
    }

    fn refresh_unread(&self, state: &mut State) {
        if let Some(token) = state.token.clone() {
            state.unread_revision += 1;
            self.worker.send(Command::LoadUnread {
                epoch: state.epoch,
                revision: state.unread_revision,
                visit: None,
                token,
            });
        }
    }

    /// Mark unread: moves the read position to just before `id`, synced
    /// through the server. "New messages" goes above it, and the
    /// conversation stops marking itself read until you leave it.
    fn mark_unread(self: &Rc<Self>, id: &str) {
        {
            let mut state = self.state.borrow_mut();
            let (Some(target), Some(token), Some(message)) = (
                state.unread_target(id),
                state.token.clone(),
                state.message(id).cloned(),
            ) else {
                return;
            };
            let seq = message
                .seq
                .parse::<u64>()
                .unwrap_or(1)
                .saturating_sub(1)
                .to_string();
            let root = message.thread_root_id.clone();
            state.marked = Some((message.channel_id.clone(), root, message.id.clone()));
            state.unread_dismissed = None;
            // A later read must move it forward again.
            state.read_through.remove(&message.channel_id);
            self.worker.send(Command::MarkUnread {
                epoch: state.epoch,
                token,
                target,
                seq,
            });
        }
        self.render();
    }

    /// A message link (`caper.chat/m/...`): asks the API whether this
    /// account may see it, then opens it like a notification.
    pub(super) fn open_message_link(&self, channel: String, message: String) {
        let state = self.state.borrow();
        let Some(token) = state.token.clone() else {
            return;
        };
        self.worker.send(Command::ResolveMessageLink {
            epoch: state.epoch,
            token,
            channel,
            message,
            open: true,
        });
    }

    /// Fills reply shelf `slot` (0 the composer's, 1 the thread's) with
    /// `quote`'s media, unless it already shows exactly that: a rebuild
    /// would restart its pictures and any voice message playing in it.
    fn render_reply_shelf(
        &self,
        slot: usize,
        shelf: &gtk::Box,
        quote: &MessageReply,
        window: &gtk::ApplicationWindow,
    ) {
        let mut shelves = self.reply_shelves.borrow_mut();
        if shelves[slot].as_ref().is_some_and(|key| {
            key.attachments == quote.attachments
                && key.gif == quote.gif
                && key.embeds == quote.embeds
        }) {
            return;
        }
        shelves[slot] = Some(ShelfKey {
            attachments: quote.attachments.clone(),
            gif: quote.gif.clone(),
            embeds: quote.embeds.clone(),
        });
        drop(shelves);
        while let Some(child) = shelf.first_child() {
            shelf.remove(&child);
        }
        if let Some(built) = crate::content::reply_shelf(
            &self.images,
            &quote.attachments,
            quote.gif.as_ref(),
            &quote.embeds,
            Some(window),
            None,
        ) {
            shelf.append(&built);
            shelf.set_visible(true);
        } else {
            shelf.set_visible(false);
        }
    }

    /// Asks about the message links in loaded messages whose cards are due
    /// (never asked, or older than `link_cards::REFRESH`). Off screen they
    /// wait, as on web, and catch up when the window shows (`room_resume`).
    fn request_link_cards(&self) {
        if !self.window_shown() {
            return;
        }
        let mut state = self.state.borrow_mut();
        let Some(token) = state.token.clone() else {
            return;
        };
        let now = Instant::now();
        let state = &mut *state;
        let mut due = Vec::new();
        for message in state
            .timeline
            .messages()
            .filter(|message| !message.is_deleted())
        {
            if message.content.text.contains("/m/") {
                due.extend(state.link_cards.due(&message.content.text, now));
            }
        }
        for (channel, message) in due {
            self.worker.send(Command::ResolveMessageLink {
                epoch: state.epoch,
                token: token.clone(),
                channel,
                message,
                open: false,
            });
        }
    }

    /// [`Self::mark_read`] for what opens or arrives on its own: only while
    /// the window is active, as web and Windows read only in front. Coming
    /// back to the window reads it then (`admin.rs`).
    fn mark_seen(&self, state: &mut State) {
        if self.ui.window.is_active() {
            self.mark_read(state);
        }
    }

    fn toggle_thread_subscription(self: &Rc<Self>) {
        let mut state = self.state.borrow_mut();
        let (Some(token), Some(channel)) = (state.token.clone(), state.channel.clone()) else {
            return;
        };
        let generation = state.generation;
        let Some(thread) = state.thread.as_mut() else {
            return;
        };
        if thread.subscription_saving {
            return;
        }
        let Some(following) = thread.is_following() else {
            return;
        };
        let next = if following { "muted" } else { "following" };
        thread.subscription_saving = true;
        let root = thread.root.clone();
        self.worker.send(Command::SetThreadSubscription {
            generation,
            token,
            channel,
            root,
            state: next.to_owned(),
        });
        drop(state);
        self.render();
    }

    /// Marks every readable unread channel in `space` read in one request.
    pub(super) fn mark_space_read(self: &Rc<Self>, space: &str) {
        let mut state = self.state.borrow_mut();
        let Some(token) = state.token.clone() else {
            return;
        };
        if space.is_empty() {
            return;
        }
        state.space_read(space);
        self.worker.send(Command::ReadSpace {
            epoch: state.epoch,
            token,
            space: space.to_owned(),
        });
        drop(state);
        self.render();
    }

    /// Marks the open conversation read through its newest message.
    fn mark_read(&self, state: &mut State) {
        // Reading a request must not look like engaging with it.
        // Nor does a jump's window away from the newest messages.
        // A feedback visit has no read marker to move.
        if state.unread_visit_pending
            || state.open_request().is_some()
            || state.has_newer
            || state.visiting().is_some()
            || state.marked_here()
        {
            return;
        }
        let (Some(token), Some(channel)) = (state.token.clone(), state.channel.clone()) else {
            return;
        };
        let seq = state.timeline.cursor();
        let through = seq.parse::<u64>().unwrap_or(0);
        if through == 0
            || state
                .read_through
                .get(&channel)
                .is_some_and(|read| *read >= through)
        {
            return;
        }
        state.read_through.insert(channel.clone(), through);
        if let Some(direct) = state.direct.clone() {
            state.direct_read(&direct, &seq);
            self.worker.send(Command::ReadDirect {
                token,
                id: direct,
                seq,
            });
        } else if let Some(space) = state.space.clone() {
            self.worker.send(Command::ReadChannel {
                epoch: state.epoch,
                token,
                space,
                channel,
                seq,
            });
        }
    }

    // ---------------------------------------------------------------------
    // Typing.

    /// The composer changed: announce typing, at most every pulse.
    fn typed(self: &Rc<Self>) {
        let Ok(mut state) = self.state.try_borrow_mut() else {
            return;
        };
        if matches!(state.compose, Some(Compose::Edit { .. })) {
            return;
        }
        let now = Instant::now();
        state.typing_edited = Some(now);
        if state
            .typing_sent
            .is_none_or(|sent| now.duration_since(sent) >= TYPING_PULSE)
        {
            self.set_typing(&mut state, true);
        }
        drop(state);
        self.tick();
    }

    fn set_typing(&self, state: &mut State, typing: bool) {
        if !typing && state.typing_sent.is_none() {
            return;
        }
        let (Some(session), Some(channel)) = (&state.session, &state.channel) else {
            state.typing_sent = None;
            return;
        };
        self.worker.send(Command::Typing {
            token: state.token.clone(),
            chat_token: session.token.clone(),
            channel: channel.clone(),
            typing,
        });
        state.typing_sent = typing.then(Instant::now);
    }

    /// Clears a failed message action's error after as long as Apple's, unless
    /// another error or a new screen replaced it.
    fn fade_error(self: &Rc<Self>, error: String) {
        let app = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_secs(8), move || {
            let Some(app) = app.upgrade() else { return };
            {
                let mut state = app.state.borrow_mut();
                if state.error.as_deref() != Some(error.as_str()) {
                    return;
                }
                state.error = None;
            }
            app.render();
        });
    }

    /// While anyone types: expire typing indicators, and end your own after
    /// a pause. Stops itself once nobody is typing.
    fn tick(self: &Rc<Self>) {
        if self.ticking.replace(true) {
            return;
        }
        let app = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(500), move || {
            let Some(app) = app.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let busy = {
                let mut state = app.state.borrow_mut();
                let now = Instant::now();
                state.typers.retain(|_, typer| typer.expires > now);
                if state.typing_sent.is_some()
                    && state
                        .typing_edited
                        .is_none_or(|edited| now.duration_since(edited) >= TYPING_IDLE)
                {
                    app.set_typing(&mut state, false);
                }
                state.typing_sent.is_some() || !state.typers.is_empty()
            };
            app.render_typing();
            if busy {
                glib::ControlFlow::Continue
            } else {
                app.ticking.set(false);
                glib::ControlFlow::Break
            }
        });
    }

    // ---------------------------------------------------------------------
    // Files: attach, paste, drop, upload, retry and remove.

    /// Whether this conversation takes files now.
    fn can_attach(state: &State) -> bool {
        state.can_here(permissions::ATTACH_FILES)
            && state.uploads.is_some()
            && state.token.is_some()
            && state.session.is_some()
            && state.joined()
            && !state
                .detail
                .as_ref()
                .is_some_and(|detail| detail.space.demo)
    }

    fn files_in(state: &State, root: Option<&str>) -> usize {
        state
            .files
            .iter()
            .filter(|file| {
                state.channel.as_ref() == Some(&file.channel)
                    && file.thread_root_id.as_deref() == root
            })
            .count()
    }

    /// The composer's root: the open thread's for its composer.
    fn composer_root(state: &State, thread: bool) -> Option<String> {
        thread
            .then(|| state.thread.as_ref().map(|thread| thread.root.clone()))
            .flatten()
    }

    /// Starts preparing and uploading `paths` (at most ten per composer).
    fn add_files(
        self: &Rc<Self>,
        paths: Vec<(
            std::path::PathBuf,
            Option<std::sync::Arc<caper_client::uploads::Scratch>>,
        )>,
        thread: bool,
    ) {
        {
            let mut state = self.state.borrow_mut();
            let (Some(settings), Some(token), Some(channel)) = (
                state.uploads.clone(),
                state.token.clone(),
                state.channel.clone(),
            ) else {
                return;
            };
            if paths.is_empty() || !Self::can_attach(&state) {
                return;
            }
            let root = Self::composer_root(&state, thread);
            let (room, error) =
                crate::uploads::room(Self::files_in(&state, root.as_deref()), paths.len());
            state.send_error = error;
            let target = (channel.clone(), root.clone());
            for (path, scratch) in paths.into_iter().take(room) {
                // The same file removed moments ago comes back as it was.
                if scratch.is_none()
                    && let Some(source) = caper_client::drafts::source_key(&path)
                    && let Some(mut file) = state.parked.restore(&target, &source)
                {
                    file.spoiler = false;
                    state.files.push(file);
                    continue;
                }
                state.file_keys += 1;
                let file = DraftFile::new(
                    state.file_keys,
                    channel.clone(),
                    root.clone(),
                    path,
                    scratch,
                );
                self.worker
                    .send(file.command(token.clone(), settings.clone()));
                state.files.push(file);
            }
            state.files_revision += 1;
        }
        self.render();
    }

    fn upload_update(
        &self,
        state: &mut State,
        key: u64,
        token: String,
        update: caper_client::worker::UploadUpdate,
    ) {
        use caper_client::worker::UploadUpdate;
        let voice = state.voice_sends.iter().any(|send| send.file.key == key);
        let file = state
            .files
            .iter_mut()
            .chain(
                state
                    .pending
                    .iter_mut()
                    .flat_map(|pending| pending.files.iter_mut()),
            )
            .chain(state.voice_sends.iter_mut().map(|send| &mut send.file))
            .chain(state.parked.items_mut())
            .find(|file| file.key == key);
        let Some(file) = file else {
            // Removed while it uploaded: give its reservation back.
            if let UploadUpdate::Finished(Ok(attachment)) = update {
                self.worker.send(Command::CancelAssets {
                    token,
                    ids: vec![attachment.id],
                });
            }
            return;
        };
        let storage_full = match &update {
            UploadUpdate::Finished(Err(error)) if error.storage_full => Some(error.message.clone()),
            _ => None,
        };
        if let Some(image) = file.upload.apply(update) {
            if let Some(attachment) = &file.attachment {
                self.images.media.insert_local(&attachment.id, &image);
            }
            file.thumbnail = Some(image);
        }
        if let Some(attachment) = &file.attachment
            && let Some(image) = &file.thumbnail
        {
            // You see your own copy without a download.
            self.images.media.insert_local(&attachment.id, image);
        }
        if storage_full.is_some() {
            file.error = storage_full;
        }
        state.files_revision += 1;
        if voice {
            self.send_voice_messages(state);
        }
    }

    fn chip_action(self: &Rc<Self>, action: ChipAction) {
        if let ChipAction::Edit(key) = action {
            let app = self.clone();
            glib::idle_add_local_once(move || app.view_draft(key));
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            match action {
                ChipAction::Remove(key) => {
                    if let Some(index) = state.files.iter().position(|file| file.key == key) {
                        let file = state.files.remove(index);
                        // An unedited picked file waits, still uploading, in
                        // case it is added again; anything else goes now.
                        match file.parkable() {
                            Some(source) => {
                                let target = (file.channel.clone(), file.thread_root_id.clone());
                                state.parked.park(target, source, file, Instant::now());
                                self.arm_parked(&state);
                            }
                            None => self.release_file(&state, file),
                        }
                    }
                    state.send_error = None;
                }
                ChipAction::Retry(key) => {
                    let (Some(token), Some(settings)) =
                        (state.token.clone(), state.uploads.clone())
                    else {
                        return;
                    };
                    if let Some(file) = state.files.iter_mut().find(|file| file.key == key)
                        && file.upload.restart().is_some()
                    {
                        self.worker.send(file.command(token, settings));
                    }
                }
                ChipAction::Spoiler(key, spoiler) => {
                    if let Some(file) = state.files.iter_mut().find(|file| file.key == key) {
                        file.spoiler = spoiler;
                    }
                }
                ChipAction::Edit(_) => {}
            }
            state.files_revision += 1;
            // A removed or re-marked file changes the synced draft (not during an edit).
            if !matches!(state.compose, Some(Compose::Edit { .. })) {
                self.sync_drafts(&mut state);
            }
        }
        self.render();
    }

    /// Stops a removed file's upload and gives its reservation back. Another
    /// device's file (a synced draft's) is only dropped, never cancelled.
    fn release_file(&self, state: &State, file: DraftFile) {
        file.stop();
        if let (Some(token), Some(attachment), false) =
            (state.token.clone(), &file.attachment, file.synced)
        {
            self.worker.send(Command::CancelAssets {
                token,
                ids: vec![attachment.id.clone()],
            });
        }
    }

    /// Waits for the next parked file's grace to end, releases every file
    /// whose grace has, and waits again while any remain. Later files are
    /// always due later, so one timer serves them all.
    fn arm_parked(self: &Rc<Self>, state: &State) {
        let Some(wait) = state.parked.next_due(Instant::now()) else {
            return;
        };
        if self.parked_ticking.replace(true) {
            return;
        }
        let app = Rc::downgrade(self);
        glib::timeout_add_local_once(wait, move || {
            let Some(app) = app.upgrade() else { return };
            app.parked_ticking.set(false);
            let mut state = app.state.borrow_mut();
            for file in state.parked.expired(Instant::now()) {
                app.release_file(&state, file);
            }
            app.arm_parked(&state);
        });
    }

    /// The attach menu: \"Upload a file\", or why it cannot add more.
    fn attach_menu(self: &Rc<Self>, thread: bool, anchor: &gtk::Widget) {
        let attached = {
            let state = self.state.borrow();
            Self::files_in(&state, Self::composer_root(&state, thread).as_deref())
        };
        let popover = gtk::Popover::new();
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
        menu.add_css_class("attach-menu");
        if let Some(hint) = (attached >= caper_client::uploads::MAX_ATTACHMENTS)
            .then_some("Remove a file to add another.")
        {
            menu.append(&label(hint, &["muted", "small"]));
        }
        let upload: gtk::Button = named("GtkButton", "Upload a file");
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.append(&self.images.icon_image(Icon::FileUp, "#f3f4f5", 16));
        line.append(&label("Upload a file", &[]));
        upload.set_child(Some(&line));
        upload.add_css_class("flat");
        upload.set_sensitive(attached < caper_client::uploads::MAX_ATTACHMENTS);
        let (app, popover_ref) = (self.clone(), popover.downgrade());
        upload.connect_clicked(move |_| {
            if let Some(popover) = popover_ref.upgrade() {
                popover.popdown();
            }
            app.pick_files(thread);
        });
        menu.append(&upload);
        let paste: gtk::Button = named("GtkButton", "Paste from clipboard");
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.append(&self.images.icon_image(Icon::Copy, "#f3f4f5", 16));
        line.append(&label("Paste from clipboard", &[]));
        paste.set_child(Some(&line));
        paste.add_css_class("flat");
        paste.set_sensitive(attached < caper_client::uploads::MAX_ATTACHMENTS);
        let (app, popover_ref) = (self.clone(), popover.downgrade());
        paste.connect_clicked(move |_| {
            if let Some(popover) = popover_ref.upgrade() {
                popover.popdown();
            }
            if !app.paste_files(thread) {
                app.state.borrow_mut().send_error =
                    Some("Nothing to paste. Copy an image or files first.".into());
                app.render();
            }
        });
        menu.append(&paste);
        let voice_note: gtk::Button = named("GtkButton", "Voice note");
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.append(&self.images.icon_image(Icon::AudioLines, "#77a659", 16));
        line.append(&label("Voice note", &[]));
        voice_note.set_child(Some(&line));
        voice_note.add_css_class("flat");
        voice_note.set_sensitive(attached < caper_client::uploads::MAX_ATTACHMENTS);
        let (app, popover_ref) = (self.clone(), popover.downgrade());
        voice_note.connect_clicked(move |_| {
            if let Some(popover) = popover_ref.upgrade() {
                popover.popdown();
            }
            app.start_voice_note(thread);
        });
        menu.append(&voice_note);
        if !thread {
            let can_schedule = self.ui.composer.schedule.is_sensitive();
            let schedule: gtk::Button = named("GtkButton", "Schedule message");
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            line.append(&self.images.icon_image(Icon::Clock, "#b9bcbe", 16));
            line.append(&label("Schedule message", &[]));
            schedule.set_child(Some(&line));
            schedule.add_css_class("flat");
            schedule.set_sensitive(can_schedule);
            schedule.set_tooltip_text(Some(if can_schedule {
                "Schedule message"
            } else {
                "Type a message to schedule"
            }));
            let (app, popover_ref) = (self.clone(), popover.downgrade());
            schedule.connect_clicked(move |_| {
                if let Some(popover) = popover_ref.upgrade() {
                    popover.popdown();
                }
                app.open_schedule(scheduling::Target::Compose, None);
            });
            menu.append(&schedule);
        }
        popover.set_child(Some(&menu));
        popup(&popover, anchor);
    }

    /// The system's file dialog for any files.
    fn pick_files(self: &Rc<Self>, thread: bool) {
        if self.chooser.borrow().is_some() {
            return;
        }
        #[allow(deprecated)]
        let dialog = gtk::FileChooserNative::new(
            Some("Upload a file"),
            Some(&self.ui.window),
            gtk::FileChooserAction::Open,
            Some("Upload"),
            Some("Cancel"),
        );
        #[allow(deprecated)]
        dialog.set_select_multiple(true);
        let app = self.clone();
        #[allow(deprecated)]
        dialog.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Accept {
                let files = dialog.files();
                let paths = (0..files.n_items())
                    .filter_map(|index| files.item(index).and_downcast::<gio::File>())
                    .filter_map(|file| file.path())
                    .map(|path| (path, None))
                    .collect();
                app.add_files(paths, thread);
            }
            dialog.destroy();
            app.chooser.replace(None);
        });
        #[allow(deprecated)]
        dialog.show();
        self.chooser.replace(Some(dialog));
    }

    /// Ctrl+V in a composer: copied files, else a copied image. Text pastes
    /// stay with the text view. Returns whether it took the paste.
    fn paste_files(self: &Rc<Self>, thread: bool) -> bool {
        if !Self::can_attach(&self.state.borrow()) {
            return false;
        }
        let clipboard = self.ui.window.clipboard();
        let formats = clipboard.formats();
        let app = self.clone();
        if formats.contains_type(gdk::FileList::static_type()) {
            clipboard.read_value_async(
                gdk::FileList::static_type(),
                glib::Priority::DEFAULT,
                gio::Cancellable::NONE,
                move |value| {
                    let paths = value
                        .ok()
                        .and_then(|value| value.get::<gdk::FileList>().ok())
                        .map(|list| {
                            list.files()
                                .iter()
                                .filter_map(|file| file.path())
                                .map(|path| (path, None))
                                .collect()
                        })
                        .unwrap_or_default();
                    app.add_files(paths, thread);
                },
            );
            return true;
        }
        if formats.contains_type(gdk::Texture::static_type())
            && !formats.contain_mime_type("text/plain")
        {
            clipboard.read_texture_async(gio::Cancellable::NONE, move |texture| {
                let Ok(Some(texture)) = texture else {
                    return;
                };
                let scratch = std::sync::Arc::new(caper_client::uploads::Scratch::new("png"));
                match texture.save_to_png(scratch.path()) {
                    Ok(()) => {
                        app.add_files(vec![(scratch.path().to_owned(), Some(scratch))], thread)
                    }
                    Err(_) => {
                        app.state.borrow_mut().send_error =
                            Some("Could not save the clipboard image.".into());
                        app.render();
                    }
                }
            });
            return true;
        }
        false
    }

    /// Files dragged onto the conversation attach to its composer, and onto
    /// the thread to the thread's ("Attach to thread"), each under its own
    /// overlay (`crate::file_drop`).
    fn connect_drop(self: &Rc<Self>) {
        for thread in [false, true] {
            let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
            let app = self.clone();
            let overlay = move |app: &Self| {
                if thread {
                    app.ui.thread_drop.clone()
                } else {
                    app.ui.drop.clone()
                }
            };
            target.connect_enter(move |_, _, _| {
                let state = app.state.borrow();
                let root = Self::composer_root(&state, thread);
                if !Self::can_attach(&state) || (thread && root.is_none()) {
                    return gdk::DragAction::empty();
                }
                let (title, detail) = caper_client::uploads::drop_text(
                    &state.channel_name,
                    state.direct.is_some(),
                    Self::files_in(&state, root.as_deref()),
                );
                let title = if thread {
                    "Attach to thread".to_owned()
                } else {
                    title
                };
                overlay(&app).show(&title, &detail);
                gdk::DragAction::COPY
            });
            let app = self.clone();
            target.connect_leave(move |_| overlay(&app).close());
            let app = self.clone();
            target.connect_drop(move |_, value, _, _| {
                overlay(&app).close();
                let Ok(list) = value.get::<gdk::FileList>() else {
                    return false;
                };
                let paths: Vec<_> = list
                    .files()
                    .iter()
                    .filter_map(|file| file.path())
                    .map(|path| (path, None))
                    .collect();
                let any = !paths.is_empty();
                app.add_files(paths, thread);
                any
            });
            if thread {
                self.ui.thread_panel.add_controller(target);
            } else {
                self.ui.conversation.add_controller(target);
            }
        }
    }

    fn render_files(self: &Rc<Self>) {
        let state = self.state.borrow();
        if self.rendered_files.replace(state.files_revision) == state.files_revision {
            return;
        }
        let handler: Rc<dyn Fn(ChipAction)> = {
            let app = Rc::downgrade(self);
            Rc::new(move |action| {
                if let Some(app) = app.upgrade() {
                    // Rebuilding the chips drops the clicked button.
                    glib::idle_add_local_once(move || app.chip_action(action));
                }
            })
        };
        for thread in [false, true] {
            let root = Self::composer_root(&state, thread);
            let files: Vec<&DraftFile> = state
                .files
                .iter()
                .filter(|file| {
                    state.channel.as_ref() == Some(&file.channel) && file.thread_root_id == root
                })
                .collect();
            let composer = if thread {
                &self.ui.thread_composer
            } else {
                &self.ui.composer
            };
            crate::uploads::chips(&composer.chips, &self.images, &files, &handler);
        }
    }

    // ---------------------------------------------------------------------
    // Sending, replies, edits, deletes, pins and reactions.

    /// Keeps a composer's text as its conversation's (or thread's) draft on
    /// every change, so quitting or updating never loses it. A message being
    /// edited is not a draft.
    fn save_draft(self: &Rc<Self>, thread: bool, buffer: &gtk::TextBuffer) {
        // A draft being put back (switching conversations, or another
        // device's) is not an edit: `set_text` passes through an empty
        // buffer, which would otherwise mark it dirty and save it again.
        if self.restoring.get() {
            return;
        }
        let Ok(mut state) = self.state.try_borrow_mut() else {
            return;
        };
        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), true);
        let state = &mut *state;
        if thread {
            if let (Some(thread), Some(channel)) = (&state.thread, &state.channel) {
                state.drafts.set_thread(channel, &thread.root, &text);
            }
        } else if !matches!(state.compose, Some(Compose::Edit { .. }))
            && let Some(channel) = &state.channel
        {
            state.drafts.set(channel, &text);
        }
        // The server copy follows a second after typing stops.
        self.sync_drafts(state);
    }

    /// Sends the draft saves that are due (`SavedDrafts::due`): after a
    /// pause in typing, or at once after a flush.
    fn send_drafts(&self, state: &mut State) {
        let Some(token) = state.token.clone() else {
            return;
        };
        // Files that finished, were removed or re-marked are edits too.
        state.drafts.note_files(&state.files);
        for save in state.drafts.due(Instant::now()) {
            self.worker.send(Command::SaveDraft {
                epoch: state.epoch,
                token: token.clone(),
                save,
            });
        }
    }

    /// Leaving a conversation or thread, closing, quitting and sending save
    /// every edited draft now.
    fn flush_drafts(&self, state: &mut State) {
        state.drafts.note_files(&state.files);
        state.drafts.flush();
        self.send_drafts(state);
    }

    /// Sends the saves due now and keeps one timer for the next.
    fn sync_drafts(self: &Rc<Self>, state: &mut State) {
        self.send_drafts(state);
        let Some(delay) = state.drafts.next_save(Instant::now()) else {
            return;
        };
        if self.draft_timer.replace(true) {
            return;
        }
        let app = Rc::downgrade(self);
        glib::timeout_add_local_once(delay, move || {
            let Some(app) = app.upgrade() else { return };
            app.draft_timer.set(false);
            match app.state.try_borrow_mut() {
                Ok(mut state) => app.sync_drafts(&mut state),
                // Busy right now: the timer comes back for it.
                Err(_) => {
                    let app = app.clone();
                    glib::idle_add_local_once(move || {
                        if let Ok(mut state) = app.state.try_borrow_mut() {
                            app.sync_drafts(&mut state);
                        }
                    });
                }
            }
        });
    }

    /// Draft sync: the profiles subscription became ready (startup and every
    /// reconnect), a server draft arrived, or a save answered.
    fn draft_event(self: &Rc<Self>, event: Event) {
        let changed = {
            let mut state = self.state.borrow_mut();
            let current = state.epoch;
            let changed: Vec<caper_client::saved_drafts::Applied> = match event {
                Event::Profiles {
                    epoch,
                    event: ProfileEvent::Ready,
                } if epoch == current => {
                    // Nothing is replayed: the open space is read again too.
                    state.admin.feed_live = true;
                    state.admin.detail_checked = None;
                    state.drafts.reconnected();
                    if let Some(token) = state.token.clone() {
                        self.worker.send(Command::LoadDrafts { epoch, token });
                    }
                    // Scheduled messages reload then too.
                    self.scheduled_ready(&mut state);
                    Vec::new()
                }
                Event::Profiles {
                    epoch,
                    event: ProfileEvent::Draft(draft),
                } if epoch == current => state.drafts.apply(draft).into_iter().collect(),
                Event::DraftsLoaded {
                    epoch,
                    result: Ok(drafts),
                } if epoch == current => state.drafts.loaded(drafts),
                Event::SignedInDrafts {
                    token,
                    result: Ok(drafts),
                } if state.token.as_ref() == Some(&token) => state.drafts.loaded(drafts),
                Event::DraftSaved {
                    epoch,
                    save,
                    result,
                } if epoch == current => state.drafts.saved(&save, result).into_iter().collect(),
                // Edit on a synced file: its copy arrived, so the editor opens.
                Event::DraftFileDownloaded { epoch, key, result } if epoch == current => {
                    if let Some(file) = state.files.iter_mut().find(|file| file.key == key) {
                        match result {
                            Ok(scratch) => {
                                file.local_path = Some(scratch.path().to_owned());
                                file.source_scratch = Some(scratch);
                                let app = self.clone();
                                glib::idle_add_local_once(move || app.view_draft(key));
                            }
                            Err(()) => file.error = Some("Failed to download.".into()),
                        }
                        state.files_revision += 1;
                    }
                    Vec::new()
                }
                _ => Vec::new(),
            };
            for applied in &changed {
                if let Some(files) = &applied.files {
                    self.adopt_files(&mut state, applied, files);
                }
            }
            self.sync_drafts(&mut state);
            changed
        };
        for applied in changed {
            if let Some(text) = &applied.text {
                self.show_draft(&applied.key, text);
            }
        }
    }

    /// A synced draft's files (rule 4): its composer shows them as ready
    /// tiles, keeps this device's files still uploading, and releases the
    /// ones the draft no longer lists, as Remove does.
    fn adopt_files(
        &self,
        state: &mut State,
        applied: &caper_client::saved_drafts::Applied,
        files: &[caper_client::model::Attachment],
    ) {
        let state = &mut *state;
        // Never overwrite an active inline message edit's files with synced drafts.
        if applied.thread_root_id.is_none()
            && state.channel.as_deref() == Some(applied.channel_id.as_str())
            && matches!(state.compose, Some(Compose::Edit { .. }))
        {
            return;
        }
        let mut added = Vec::new();
        let dropped = caper_client::drafts::adopt(
            &mut state.files,
            &applied.channel_id,
            applied.thread_root_id.as_deref(),
            files,
            |attachment| {
                state.file_keys += 1;
                added.push(state.file_keys);
                DraftFile::synced(
                    state.file_keys,
                    applied.channel_id.clone(),
                    applied.thread_root_id.clone(),
                    attachment.clone(),
                )
            },
        );
        // Dropped without cancelling: the device that sent or removed the
        // file may still be sending it, and unsent files expire anyway.
        for file in dropped {
            file.stop();
        }
        if let Some(token) = state.token.clone() {
            for file in state.files.iter().filter(|file| added.contains(&file.key)) {
                if let Some(url) = file.thumbnail_url() {
                    self.worker.send(Command::DraftThumbnail {
                        key: file.key,
                        token: token.clone(),
                        url: url.to_owned(),
                    });
                }
            }
        }
        state.files_revision += 1;
    }

    /// Another device's draft replaced `key`'s device copy: a composer on
    /// screen showing that draft takes its text, cursor at the end, without
    /// a typing indicator. A message being edited keeps its text.
    fn show_draft(&self, key: &str, text: &str) {
        let (conversation, thread) = {
            let state = self.state.borrow();
            (
                state.channel.as_deref() == Some(key)
                    && !matches!(state.compose, Some(Compose::Edit { .. })),
                state
                    .thread
                    .as_ref()
                    .is_some_and(|thread| thread_key(&thread.root) == key),
            )
        };
        for (shown, composer) in [
            (conversation, &self.ui.composer),
            (thread, &self.ui.thread_composer),
        ] {
            let buffer = composer.view.buffer();
            if !shown || buffer.text(&buffer.start_iter(), &buffer.end_iter(), true) == text {
                continue;
            }
            self.restoring.set(true);
            buffer.set_text(text);
            buffer.place_cursor(&buffer.end_iter());
            self.restoring.set(false);
        }
    }

    fn send_message(self: &Rc<Self>, thread: bool) {
        let composer = if thread {
            &self.ui.thread_composer
        } else {
            &self.ui.composer
        };
        let draft = composer.text();
        let text = draft.trim();
        let broadcast = thread && composer.broadcast.is_active();
        {
            let mut state = self.state.borrow_mut();
            let Some(chat_token) = state.session.as_ref().map(|session| session.token.clone())
            else {
                return;
            };
            let Some(channel) = state.channel.clone() else {
                return;
            };
            let editing = !thread && matches!(state.compose, Some(Compose::Edit { .. }));
            // Enter retries an unconfirmed send in this composer even when the
            // box is empty, without hijacking sends from the other composer.
            if !editing {
                let (generation, token) = (state.generation, state.token.clone());
                if let Some(pending) = state
                    .pending
                    .as_mut()
                    .filter(|pending| pending.unconfirmed && pending.thread.is_some() == thread)
                {
                    pending.unconfirmed = false;
                    pending.retry_scheduled = false;
                    self.worker
                        .send(pending.outgoing.command(generation, token, chat_token));
                    state.send_error = None;
                    drop(state);
                    self.render();
                    return;
                }
            }
            let root = thread
                .then(|| state.thread.as_ref().map(|thread| thread.root.clone()))
                .flatten();
            let files = state
                .files
                .iter()
                .any(|file| file.channel == channel && file.thread_root_id == root);
            if text.is_empty() && !files && !editing {
                return;
            }
            if files {
                let mine = state
                    .files
                    .iter()
                    .filter(|file| file.channel == channel && file.thread_root_id == root);
                let waiting = mine.clone().any(|file| file.uploading);
                let failed = mine.clone().any(|file| file.error.is_some());
                if waiting || failed {
                    state.send_error = Some(
                        if waiting {
                            "Wait for your files to finish uploading."
                        } else {
                            "Retry or remove the files that failed to upload."
                        }
                        .into(),
                    );
                    drop(state);
                    self.render();
                    return;
                }
            }
            if !thread
                && let Some(Compose::Edit {
                    original,
                    stashed_text,
                    stashed_files,
                    gif,
                    gif_share,
                    ..
                }) = state.compose.take()
            {
                let next: Vec<(String, bool)> = state
                    .files
                    .iter()
                    .filter(|file| file.channel == channel && file.thread_root_id.is_none())
                    .filter_map(|file| {
                        file.attachment
                            .as_ref()
                            .map(|a| (a.id.clone(), file.spoiler))
                    })
                    .collect();
                let kept_for_validation = next.len() + usize::from(gif.is_some());
                if !caper_client::edits::valid_edit(text, kept_for_validation) {
                    state.compose = Some(Compose::Edit {
                        original,
                        request: 0,
                        stashed_text,
                        stashed_files,
                        gif,
                        gif_share,
                    });
                    return;
                }
                let orig_files: Vec<(String, bool)> = original
                    .content
                    .attachments
                    .iter()
                    .map(|a| (a.id.clone(), a.spoiler))
                    .collect();
                let attachments = (next != orig_files).then_some(next);
                let gif_patch = (gif != original.content.gif).then_some(gif.clone());
                state.edit_request += 1;
                let request = state.edit_request;
                self.worker.send(Command::EditMessage {
                    generation: state.generation,
                    request,
                    token: state.token.clone(),
                    chat_token,
                    original: original.clone(),
                    text: text.to_owned(),
                    attachments,
                    gif: gif_patch,
                });
                state.compose = Some(Compose::Edit {
                    original,
                    request,
                    stashed_text,
                    stashed_files,
                    gif,
                    gif_share,
                });
                state.send_error = None;
                state.edit_failed = false;
                drop(state);
                self.render();
                return;
            }
            let (generation, token) = (state.generation, state.token.clone());
            let thread_root = thread
                .then(|| state.thread.as_ref().map(|thread| thread.root.clone()))
                .flatten();
            if thread && thread_root.is_none() {
                return;
            }
            let reply_quote = if thread {
                state
                    .thread
                    .as_mut()
                    .and_then(|thread| thread.reply.take())
                    .map(|quote| *quote)
            } else {
                match &state.compose {
                    Some(Compose::Reply { quote, .. }) => Some((**quote).clone()),
                    _ => None,
                }
            };
            let reply_to_id = reply_quote.as_ref().map(|quote| quote.id.clone());
            let (sent, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut state.files)
                .into_iter()
                .partition(|file| file.channel == channel && file.thread_root_id == thread_root);
            state.files = kept;
            state.files_revision += 1;
            let attachment_ids: Vec<String> = sent
                .iter()
                .filter_map(|file| file.attachment.as_ref().map(|file| file.id.clone()))
                .collect();
            let spoiler_attachment_ids: Vec<String> = sent
                .iter()
                .filter(|file| file.spoiler)
                .filter_map(|file| file.attachment.as_ref().map(|file| file.id.clone()))
                .collect();
            let outgoing = caper_client::worker::Outgoing {
                thread_root_id: thread_root.clone(),
                broadcast,
                reply_to_id,
                attachment_ids,
                spoiler_attachment_ids,
                suppress_embeds: self.link_preview_of(thread).0.borrow().removed(text),
                ..caper_client::worker::Outgoing::new(channel, text.to_owned())
            };
            let entry = Pending {
                client_id: outgoing.client_id.clone(),
                outgoing,
                unconfirmed: false,
                retry_attempts: 0,
                retry_scheduled: false,
                text: text.to_owned(),
                created_at: chrono::Local::now().to_rfc3339(),
                thread: thread_root,
                reply_quote,
                files: sent,
                gif: None,
                share: None,
            };
            if state.pending.is_some() {
                // Queue behind the in-flight send so rapid bursts and cross-pane
                // sends never block each other.
                state.queued_sends.push_back(entry);
            } else {
                self.worker
                    .send(entry.outgoing.command(generation, token, chat_token));
                state.pending = Some(entry);
            }
            if !thread {
                state.compose = None;
            }
            state.send_error = None;
            self.set_typing(&mut state, false);
        }
        if thread {
            self.thread_follow.set(true);
        } else {
            self.follow.set(true);
        }
        composer.broadcast.set_active(false);
        composer.view.buffer().set_text("");
        // The sent draft clears on the account's other devices at once.
        self.flush_drafts(&mut self.state.borrow_mut());
        self.render();
    }

    /// Sends the next queued message in FIFO order once the current in-flight
    /// send has settled.
    fn send_next_queued(&self, state: &mut State) {
        if state.pending.is_some() {
            return;
        }
        let Some(channel) = state.channel.as_deref() else {
            return;
        };
        let Some(chat_token) = state.session.as_ref().map(|session| session.token.clone()) else {
            return;
        };
        while let Some(next) = state.queued_sends.pop_front() {
            if next.outgoing.channel == channel {
                self.worker.send(next.outgoing.command(
                    state.generation,
                    state.token.clone(),
                    chat_token,
                ));
                state.pending = Some(next);
                return;
            }
        }
    }

    /// Schedules bounded automatic retries (`3s`, `10s`, `30s`) for an
    /// unconfirmed send while the gateway is live, matching web/mobile.
    fn schedule_pending_retry(self: &Rc<Self>) {
        let scheduled = {
            let mut state = self.state.borrow_mut();
            let generation = state.generation;
            state
                .pending
                .as_mut()
                .filter(|pending| pending.unconfirmed && !pending.retry_scheduled)
                .and_then(|pending| {
                    let delay_ms =
                        *caper_client::edits::SEND_RETRY_DELAYS_MS.get(pending.retry_attempts)?;
                    pending.retry_scheduled = true;
                    Some((generation, pending.client_id.clone(), delay_ms))
                })
        };
        let Some((generation, client_id, delay_ms)) = scheduled else {
            return;
        };
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(delay_ms), move || {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let retried = {
                let mut state = app.state.borrow_mut();
                let token = state.token.clone();
                if state.generation != generation || state.status != "Live" {
                    false
                } else if let Some(chat_token) =
                    state.session.as_ref().map(|session| session.token.clone())
                    && let Some(pending) = state
                        .pending
                        .as_mut()
                        .filter(|pending| pending.unconfirmed && pending.client_id == client_id)
                {
                    pending.unconfirmed = false;
                    pending.retry_scheduled = false;
                    pending.retry_attempts += 1;
                    app.worker
                        .send(pending.outgoing.command(generation, token, chat_token));
                    state.send_error = None;
                    true
                } else {
                    false
                }
            };
            if retried {
                app.render();
            }
        });
    }

    /// Closes the thread pane. Its reply box goes with it, so focus returns
    /// to the composer instead of GTK's first control, the rail.
    fn close_thread(self: &Rc<Self>) {
        {
            let mut state = self.state.borrow_mut();
            self.flush_drafts(&mut state);
            state.thread = None;
            state.focused = None;
        }
        self.render();
        self.focus_composer();
    }

    /// Puts keyboard focus in the composer (the thread's when a narrow
    /// thread covers it) after a card, menu action, dialog or pane over the
    /// conversation closes; a popover closed any way but Escape leaves it
    /// on the rail.
    pub(super) fn focus_composer(&self) {
        let ui = &self.ui;
        if ui.composer.view.is_mapped() {
            ui.composer.view.grab_focus();
        } else if ui.thread_composer.view.is_mapped() {
            ui.thread_composer.view.grab_focus();
        }
    }

    fn clear_edit_files(&self, state: &mut State, cancel_new_uploads: bool) {
        let Some(channel) = state.channel.clone() else {
            return;
        };
        let mut kept = Vec::new();
        let mut removed = Vec::new();
        for file in state.files.drain(..) {
            if file.channel == channel && file.thread_root_id.is_none() {
                removed.push(file);
            } else {
                kept.push(file);
            }
        }
        state.files = kept;
        for file in removed {
            if cancel_new_uploads {
                self.release_file(state, file);
            } else {
                file.stop();
            }
        }
        state.files_revision += 1;
    }

    fn seed_edit_files(&self, state: &mut State, message: &Message) {
        let Some(channel) = state.channel.clone() else {
            return;
        };
        let mut added = Vec::new();
        for attachment in &message.content.attachments {
            state.file_keys += 1;
            let key = state.file_keys;
            added.push(key);
            state.files.push(DraftFile::synced(
                key,
                channel.clone(),
                None,
                attachment.clone(),
            ));
        }
        if let Some(token) = state.token.clone() {
            for file in state.files.iter().filter(|file| added.contains(&file.key)) {
                if let Some(url) = file.thumbnail_url() {
                    self.worker.send(Command::DraftThumbnail {
                        key: file.key,
                        token: token.clone(),
                        url: url.to_owned(),
                    });
                }
            }
        }
        state.files_revision += 1;
    }

    fn cancel_compose(self: &Rc<Self>) {
        let restored = {
            let mut state = self.state.borrow_mut();
            match state.compose.take() {
                Some(Compose::Edit {
                    stashed_text,
                    stashed_files,
                    ..
                }) => {
                    self.clear_edit_files(&mut state, true);
                    state.files.extend(stashed_files);
                    state.files_revision += 1;
                    state.send_error = None;
                    state.edit_failed = false;
                    Some(stashed_text)
                }
                _ => None,
            }
        };
        if let Some(text) = restored {
            self.restoring.set(true);
            let buffer = self.ui.composer.view.buffer();
            buffer.set_text(&text);
            buffer.place_cursor(&buffer.end_iter());
            self.restoring.set(false);
        }
        self.render();
    }

    /// Drops the thread reply box's quote; false when it had none.
    fn cancel_thread_reply(self: &Rc<Self>) -> bool {
        let had = self
            .state
            .borrow_mut()
            .thread
            .as_mut()
            .and_then(|thread| thread.reply.take())
            .is_some();
        if had {
            self.render();
        }
        had
    }

    /// Desktop's "Discard draft and load latest": fetches the message as it
    /// is now; its text replaces the draft (`Event::EditSnapshot`).
    fn reload_edit(self: &Rc<Self>) {
        {
            let mut state = self.state.borrow_mut();
            let Some(Compose::Edit {
                original,
                stashed_text,
                stashed_files,
                gif,
                gif_share,
                ..
            }) = state.compose.take()
            else {
                return;
            };
            state.edit_request += 1;
            let request = state.edit_request;
            self.worker.send(Command::ReloadMessage {
                generation: state.generation,
                request,
                token: state.token.clone(),
                channel: original.channel_id.clone(),
                message: original.id.clone(),
            });
            state.compose = Some(Compose::Edit {
                original,
                request,
                stashed_text,
                stashed_files,
                gif,
                gif_share,
            });
            state.send_error = None;
            state.edit_failed = false;
        }
        self.ui.composer.view.grab_focus();
        self.render();
    }

    fn start_edit(self: &Rc<Self>, id: &str) {
        if matches!(self.state.borrow().compose, Some(Compose::Edit { .. })) {
            self.cancel_compose();
        }
        let stashed_text = self.ui.composer.text();
        let text = {
            let mut state = self.state.borrow_mut();
            let Some(message) = state.message(id).cloned() else {
                return;
            };
            if message.forward.is_some()
                || message.call.is_some()
                || message.is_deleted()
                || caper_client::joins::is_join(&message)
            {
                return;
            }
            let channel = state.channel.clone();
            let mut kept = Vec::new();
            let mut stashed_files = Vec::new();
            for file in state.files.drain(..) {
                if channel.as_deref() == Some(file.channel.as_str())
                    && file.thread_root_id.is_none()
                {
                    stashed_files.push(file);
                } else {
                    kept.push(file);
                }
            }
            state.files = kept;
            self.seed_edit_files(&mut state, &message);
            let text = message.content.text.clone();
            let gif = message.content.gif.clone();
            state.compose = Some(Compose::Edit {
                original: Box::new(message),
                request: 0,
                stashed_text,
                stashed_files,
                gif,
                gif_share: None,
            });
            state.send_error = None;
            state.edit_failed = false;
            text
        };
        self.restoring.set(true);
        let buffer = self.ui.composer.view.buffer();
        buffer.set_text(&text);
        buffer.place_cursor(&buffer.end_iter());
        self.restoring.set(false);
        self.ui.composer.view.grab_focus();
        let composer_view = self.ui.composer.view.clone();
        glib::idle_add_local_once(move || {
            composer_view.grab_focus();
        });
        self.render();
    }

    /// Up in an empty composer: edits your newest message in its
    /// conversation, as web's `editLast`; false when there is none, or the
    /// composer has files. Edit message's conditions apply.
    fn edit_last(self: &Rc<Self>, thread: bool) -> bool {
        // Editing happens in the main composer: never replace its unsent
        // draft, or an edit already in progress, from the thread's.
        if self.ui.composer.view.buffer().char_count() > 0 || self.state.borrow().compose.is_some()
        {
            return false;
        }
        let id = {
            let state = self.state.borrow();
            let root = Self::composer_root(&state, thread);
            let Some(author) = state
                .session
                .as_ref()
                .map(|session| &session.author)
                .filter(|author| !author.is_guest)
            else {
                return false;
            };
            if (thread && root.is_none())
                || !state.joined()
                || Self::files_in(&state, root.as_deref()) > 0
            {
                return false;
            }
            let window = state.context_window;
            // The thread's root may be outside the loaded history.
            let root_message = state
                .thread
                .as_ref()
                .and_then(|open| open.message.as_ref())
                .filter(|_| thread);
            let loaded = state
                .timeline
                .messages()
                .filter(|message| thread || window.is_none_or(|window| window.contains(message)));
            let shown = root_message.into_iter().chain(loaded);
            match last_editable(shown, &author.id, root.as_deref()) {
                Some(message) => message.id.clone(),
                None => return false,
            }
        };
        self.start_edit(&id);
        true
    }

    fn confirm_delete(self: &Rc<Self>, id: String) {
        #[allow(deprecated)]
        let dialog = gtk::MessageDialog::builder()
            .transient_for(&self.ui.window)
            .modal(true)
            .message_type(gtk::MessageType::Question)
            .text("Delete this message?")
            .secondary_text("It will be removed for everyone. This can’t be undone.")
            .build();
        dialog.add_css_class("caper");
        #[allow(deprecated)]
        {
            dialog.add_button("Cancel", gtk::ResponseType::Cancel);
            dialog.add_button("Delete", gtk::ResponseType::Accept);
            if let Some(button) = dialog.widget_for_response(gtk::ResponseType::Accept) {
                button.add_css_class("destructive-action");
            }
        }
        let app = self.clone();
        dialog.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Accept {
                let mut state = app.state.borrow_mut();
                if let (Some(session), Some(channel)) =
                    (state.session.clone(), state.channel.clone())
                {
                    state.delete_request += 1;
                    self_send_delete(&app, &state, session.token, channel, id.clone());
                }
            }
            dialog.close();
            // Focus would otherwise return to a selectable body label, which
            // selects its whole text.
            app.ui.composer.view.grab_focus();
        });
        dialog.present();
        // As web: Cancel starts focused, with its ring, so Enter never deletes.
        dialog.set_focus_visible(true);
        #[allow(deprecated)]
        if let Some(cancel) = dialog.widget_for_response(gtk::ResponseType::Cancel) {
            cancel.grab_focus();
        }
    }

    fn pin(self: &Rc<Self>, id: String, active: bool) {
        let state = self.state.borrow();
        if let (Some(session), Some(channel)) = (&state.session, &state.channel) {
            self.worker.send(Command::Pin {
                generation: state.generation,
                token: state.token.clone(),
                chat_token: session.token.clone(),
                channel: channel.clone(),
                message: id,
                active,
            });
        }
    }

    fn react(self: &Rc<Self>, id: String, emoji: String, active: bool) {
        let mut state = self.state.borrow_mut();
        // Removing your own reaction is always allowed.
        if state.session.is_none()
            || state.channel.is_none()
            || !state.joined()
            || active && !state.can_here(permissions::ADD_REACTIONS)
        {
            return;
        }
        state.reactions.set(&id, &emoji, active);
        self.send_next_reaction(&mut state, &id);
        drop(state);
        self.render();
    }

    /// Sends the message's next queued reaction unless one is in flight.
    fn send_next_reaction(&self, state: &mut State, message: &str) {
        let (Some(session), Some(channel)) = (state.session.clone(), state.channel.clone()) else {
            return;
        };
        let Some(next) = state.reactions.next(message) else {
            return;
        };
        self.worker.send(Command::React {
            generation: state.generation,
            token: state.token.clone(),
            chat_token: session.token,
            channel,
            message: next.message,
            emoji: next.emoji,
            active: next.active,
        });
    }

    fn open_thread(self: &Rc<Self>, root: String) {
        self.open_thread_at(root, None);
    }

    fn prefetch_thread(self: &Rc<Self>, id: String) {
        let mut state = self.state.borrow_mut();
        let Some(channel) = state.channel.clone() else {
            return;
        };
        let root = state
            .message(&id)
            .and_then(|message| message.thread_root_id.clone())
            .unwrap_or(id);
        if !state.thread_cache.contains_key(&root) && !state.thread_prefetch.contains_key(&root) {
            state.request += 1;
            let request = state.request;
            state.thread_prefetch.insert(root.clone(), request);
            self.worker.send(Command::LoadThread {
                generation: state.generation,
                request,
                token: state.token.clone(),
                channel: channel.clone(),
                root: root.clone(),
                before: None,
            });
        }
        if let Some(token) = state.token.clone()
            && !state.thread_subscriptions.contains_key(&root)
            && state.thread_subscription_prefetch.insert(root.clone())
        {
            self.worker.send(Command::LoadThreadSubscription {
                generation: state.generation,
                token,
                channel,
                root,
            });
        }
    }

    /// Opens `root`'s thread with `focus`, one of its replies, brought into
    /// view and highlighted.
    fn open_thread_at(self: &Rc<Self>, root: String, focus: Option<String>) {
        self.thread_follow.set(focus.is_none());
        self.reset_jump(true);
        let reply;
        let opening = self.state.borrow().thread.is_none();
        {
            let mut state = self.state.borrow_mut();
            state.focused = focus.clone();
            state.focused_at = None;
            state.files_revision += 1;
            let Some(channel) = state.channel.clone() else {
                return;
            };
            // A thread left for another saves its reply now.
            self.flush_drafts(&mut state);
            reply = state.drafts.get(&thread_key(&root)).to_owned();
            let cached = state.thread_cache.get(&root).cloned();
            let subscription = state.thread_subscriptions.get(&root).cloned();
            if let Some((cached_root, has_more)) = cached {
                state.thread = Some(Thread {
                    root: root.clone(),
                    message: Some(cached_root),
                    request: 0,
                    loading: false,
                    has_more,
                    focus,
                    reply: None,
                    subscription: subscription.clone(),
                    subscription_saving: false,
                });
            } else if let Some(&pending_request) = state.thread_prefetch.get(&root) {
                let message = state.message(&root).cloned();
                state.thread = Some(Thread {
                    root: root.clone(),
                    message,
                    request: pending_request,
                    loading: true,
                    has_more: false,
                    focus,
                    reply: None,
                    subscription: subscription.clone(),
                    subscription_saving: false,
                });
            } else {
                state.request += 1;
                let request = state.request;
                let message = state.message(&root).cloned();
                state.thread_prefetch.insert(root.clone(), request);
                state.thread = Some(Thread {
                    root: root.clone(),
                    message,
                    request,
                    loading: true,
                    has_more: false,
                    focus,
                    reply: None,
                    subscription: subscription.clone(),
                    subscription_saving: false,
                });
                self.worker.send(Command::LoadThread {
                    generation: state.generation,
                    request,
                    token: state.token.clone(),
                    channel: channel.clone(),
                    root: root.clone(),
                    before: None,
                });
            }
            if subscription.is_none()
                && let Some(token) = state.token.clone()
                && state.thread_subscription_prefetch.insert(root.clone())
            {
                self.worker.send(Command::LoadThreadSubscription {
                    generation: state.generation,
                    token,
                    channel,
                    root,
                });
            }
        }
        // The thread's own unsent reply, not another thread's.
        let buffer = self.ui.thread_composer.view.buffer();
        if buffer.text(&buffer.start_iter(), &buffer.end_iter(), true) != reply {
            self.restoring.set(true);
            buffer.set_text(&reply);
            self.restoring.set(false);
        }
        // A narrow thread takes the conversation's place, drawer and all.
        if self.is_narrow() {
            self.ui.members_toggle.set_active(false);
        } else if opening && self.ui.members_panel.is_visible() {
            // A wide thread takes the member column's place until it closes.
            self.ui.members_toggle.set_active(false);
            self.thread_hid_members.set(true);
        }
        self.render();
        self.ui.thread_composer.view.grab_focus();
    }

    fn row_action(self: &Rc<Self>, action: Action, thread: bool) {
        match action {
            Action::React { id, emoji, active } => self.react(id, emoji, active),
            Action::Pick { id, anchor } => self.reaction_picker(id, &anchor),
            Action::RetryReaction(id) => {
                let retry = self.state.borrow().reactions.retry(&id);
                if let Some((emoji, active)) = retry {
                    self.react(id, emoji, active);
                }
            }
            Action::LoadReactors(id) => self.load_reactors(&id),
            Action::History(id) => self.open_history(&id),
            Action::Quote { id, root } => self.jump_to_message(id, root),
            Action::ExpandQuote(id) => {
                {
                    let mut state = self.state.borrow_mut();
                    if !state.expanded_quotes.remove(&id) {
                        state.expanded_quotes.insert(id);
                    }
                }
                self.render();
            }
            Action::DismissReaction(id) => {
                self.state.borrow_mut().reactions.dismiss(&id);
                self.render();
            }
            Action::Reply(id) if thread => {
                {
                    let mut state = self.state.borrow_mut();
                    let quote = state
                        .message(&id)
                        .map(|message| Box::new(MessageReply::from_message(message)));
                    let (Some(quote), Some(open)) = (quote, state.thread.as_mut()) else {
                        return;
                    };
                    open.reply = Some(quote);
                }
                self.ui.thread_composer.view.grab_focus();
                self.render();
            }
            Action::Reply(id) => {
                {
                    let mut state = self.state.borrow_mut();
                    let Some(quote) = state
                        .message(&id)
                        .map(|message| Box::new(MessageReply::from_message(message)))
                    else {
                        return;
                    };
                    // Cleared by `render`: the buffer's handlers read the state.
                    if matches!(state.compose, Some(Compose::Edit { .. })) {
                        state.restore_draft = Some(String::new());
                    }
                    state.compose = Some(Compose::Reply { id, quote });
                }
                self.ui.composer.view.grab_focus();
                self.render();
            }
            Action::Thread(id) => {
                // A reply in the thread pane opens its root's thread.
                let root = self
                    .state
                    .borrow()
                    .message(&id)
                    .and_then(|message| message.thread_root_id.clone())
                    .unwrap_or(id);
                self.open_thread(root);
            }
            Action::PrefetchThread(id) => self.prefetch_thread(id),
            Action::Menu {
                id,
                anchor,
                at,
                selected,
            } => self.row_menu(&id, &anchor, at, selected),
            Action::Reveal {
                scope,
                id,
                revealed,
            } => {
                self.images.media.set_revealed(scope, id, revealed);
                self.render();
                self.refresh_forward_spoilers();
            }
            Action::View(files, index, scope) => {
                let hide = scope.map(|scope| {
                    let (weak, epoch) = (Rc::downgrade(self), self.state.borrow().epoch);
                    Rc::new(move |id: &str| {
                        if let Some(app) = weak.upgrade()
                            && app.state.borrow().epoch == epoch
                        {
                            app.row_action(
                                Action::Reveal {
                                    scope: scope.clone(),
                                    id: id.to_owned(),
                                    revealed: false,
                                },
                                false,
                            );
                        }
                    }) as crate::viewer::HideSpoiler
                });
                crate::viewer::open(&self.ui.window, &self.images, files, index, hide)
            }
            Action::Open(attachment) => self.images.media.open(&attachment),
            Action::ImageMenu { attachment, anchor } => self.image_menu(attachment, &anchor),
            Action::OpenUrl(url) => crate::media::open_uri(&url),
            Action::PlayEmbed {
                play,
                provider,
                size,
                fallback,
            } => self.play_embed(play, &provider, size, fallback),
            Action::ToggleBlocked(key) => {
                {
                    let mut state = self.state.borrow_mut();
                    if !state.shown_blocked.remove(&key) {
                        state.shown_blocked.insert(key);
                    }
                }
                self.render();
            }
            Action::Profile { id, author, anchor } => self.open_profile(id, author, &anchor),
            Action::ViewForward(id) => self.view_forward(&id),
            Action::OpenMessageLink { channel, message } => {
                self.open_message_link(channel, message)
            }
        }
    }

    /// Who wrote `id`, when the menu may block or unblock them.
    fn message_author_account(&self, id: &str) -> Option<caper_client::model::BlockedAccount> {
        let state = self.state.borrow();
        let message = state.message(id)?;
        if message.is_deleted() {
            return None;
        }
        state.blockable_author(&message.author)
    }

    fn row_menu(
        self: &Rc<Self>,
        id: &str,
        anchor: &gtk::Widget,
        at: Option<(f64, f64)>,
        selected: Option<String>,
    ) {
        let markable = self.state.borrow().can_mark_unread(id);
        let (can_pin, moderate) = {
            let state = self.state.borrow();
            (
                state.can_here(permissions::PIN_MESSAGES),
                state.can_here(permissions::MANAGE_MESSAGES),
            )
        };
        let (mine, editable, pinned, forwardable, joined, in_thread, reacted, edited) = {
            let state = self.state.borrow();
            let Some(message) = state.message(id) else {
                return;
            };
            let mine = state.session.as_ref().is_some_and(|session| {
                !session.author.is_guest && session.author.id == message.author.id
            });
            (
                mine,
                mine && !message.is_deleted()
                    && message.forward.is_none()
                    && !caper_client::joins::is_join(message),
                message.pin.is_some(),
                forward::forwardable(message),
                state.session.is_some()
                    && state.joined()
                    && state.can_here(permissions::SEND_MESSAGES)
                    && !message.is_deleted(),
                message.thread_root_id.is_some(),
                !message.is_deleted() && !state.shown_reactions(message).is_empty(),
                !message.is_deleted() && message.forward.is_none() && message.edited_at.is_some(),
            )
        };
        let block = self.message_author_account(id).map(|account| {
            let blocked = self.state.borrow().blocked(&account.id);
            let name = if account.username.is_empty() {
                account.display_name.clone()
            } else {
                format!("@{}", account.username)
            };
            (blocked, name)
        });
        let menu = gio::Menu::new();
        let item = |label: &str, action: &str, icon: Icon| {
            let item = gio::MenuItem::new(Some(label), None);
            item.set_action_and_target_value(Some(action), Some(&id.to_variant()));
            crate::images::set_menu_icon(&item, icon);
            item
        };
        if let Some(text) = selected {
            let copy = gio::MenuItem::new(Some("Copy selected text"), None);
            copy.set_action_and_target_value(Some("row.copy-selected"), Some(&text.to_variant()));
            crate::images::set_menu_icon(&copy, Icon::Copy);
            let section = gio::Menu::new();
            section.append_item(&copy);
            menu.append_section(None, &section);
        }
        let actions = gio::Menu::new();
        // In the desktop's order.
        if joined {
            actions.append_item(&item("Reply", "row.reply", Icon::Reply));
        }
        if joined && !in_thread {
            self.prefetch_thread(id.to_owned());
            actions.append_item(&item("Reply in thread", "row.thread", Icon::Thread));
        }
        if forwardable {
            actions.append_item(&item("Forward message", "row.forward", Icon::Forward));
        }
        if reacted {
            actions.append_item(&item("View reactions", "row.reactions", Icon::Users));
        }
        if editable {
            actions.append_item(&item("Edit message", "row.edit", Icon::Pencil));
        }
        if edited {
            actions.append_item(&item("Message history", "row.history", Icon::History));
        }
        if can_pin {
            actions.append_item(&if pinned {
                item("Unpin message", "row.unpin", Icon::PinOff)
            } else {
                item("Pin message", "row.pin", Icon::Pin)
            });
        }
        actions.append_item(&item("Copy text", "row.copy", Icon::Copy));
        actions.append_item(&item("Copy link", "row.copy-link", Icon::Link));
        if markable {
            actions.append_item(&item("Mark unread", "row.mark-unread", Icon::EyeOff));
        }
        menu.append_section(None, &actions);
        // Manage messages deletes anyone's message in the channel.
        let deletable = mine || moderate && joined;
        if deletable || block.is_some() {
            let danger = gio::Menu::new();
            if deletable {
                danger.append_item(&item("Delete message", "row.delete", Icon::Trash));
            }
            if let Some((blocked, name)) = block {
                danger.append_item(&if blocked {
                    item(&format!("Unblock {name}"), "row.unblock", Icon::Ban)
                } else {
                    item(&format!("Block {name}"), "row.block", Icon::Ban)
                });
            }
            menu.append_section(None, &danger);
        }
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        popup_at(&popover, anchor, at);
    }

    /// Desktop's menu on media (images, videos, GIFs, embeds): Copy image (for
    /// images), Download, Copy link and Open in browser.
    fn image_menu(
        self: &Rc<Self>,
        attachment: caper_client::model::Attachment,
        anchor: &gtk::Widget,
    ) {
        let attachment = self.images.media.resolve(&attachment);
        let is_video = attachment.kind == caper_client::model::AttachmentKind::Video;
        let popover = gtk::Popover::new();
        popover.add_css_class("menu");
        let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let status = label("", &["muted", "small", "image-menu-status"]);
        status.set_visible(false);
        let items: &[(&str, Icon, u8)] = if is_video {
            &[
                ("Download", Icon::Download, 3),
                ("Copy media link", Icon::Link, 1),
                ("Open in browser", Icon::ExternalLink, 2),
            ]
        } else {
            &[
                ("Copy image", Icon::Copy, 0),
                ("Download", Icon::Download, 3),
                ("Copy image link", Icon::Link, 1),
                ("Open image in browser", Icon::ExternalLink, 2),
            ]
        };
        for &(text, icon, item) in items {
            let button: gtk::Button = named("GtkButton", text);
            button.set_child(Some(&crate::ui::menu_line(&self.images, icon, text)));
            button.add_css_class("flat");
            button.add_css_class("menu-item");
            let (app, menu, status, attachment) = (
                self.clone(),
                popover.clone(),
                status.clone(),
                attachment.clone(),
            );
            button.connect_clicked(move |button| match item {
                0 => {
                    status.set_label("Copying image…");
                    status.set_visible(true);
                    button.set_sensitive(false);
                    let key = if attachment.content_type == "image/gif" {
                        attachment.id.clone()
                    } else {
                        crate::media::Media::full_key(&attachment.id)
                    };
                    app.images.media.retry(&key);
                    let (weak, menu, status, button, attachment, generation) = (
                        Rc::downgrade(&app),
                        menu.downgrade(),
                        status.clone(),
                        button.clone(),
                        attachment.clone(),
                        app.state.borrow().generation,
                    );
                    glib::timeout_add_local(Duration::from_millis(50), move || {
                        let Some(app) = weak.upgrade() else {
                            return glib::ControlFlow::Break;
                        };
                        // Closing the menu or signing out cancels clipboard delivery.
                        if app.state.borrow().generation != generation
                            || menu.upgrade().is_none_or(|menu| !menu.is_visible())
                        {
                            return glib::ControlFlow::Break;
                        }
                        let file = app.images.media.resolve(&attachment);
                        let url = if file.content_type == "image/gif" {
                            caper_client::attachments::inline_source(&file)
                        } else {
                            file.url.as_deref()
                        };
                        match url
                            .ok_or(())
                            .and_then(|url| app.images.media.first_frame(&key, url))
                        {
                            Ok(Some(texture)) => {
                                button.clipboard().set_texture(&texture);
                                status.set_label("Image copied");
                            }
                            Ok(None) => return glib::ControlFlow::Continue,
                            Err(()) => status.set_label("Couldn’t copy image. Try again."),
                        }
                        button.set_sensitive(true);
                        glib::ControlFlow::Break
                    });
                }
                1 => {
                    if let Some(url) = &attachment.url {
                        button.clipboard().set_text(url);
                    }
                    menu.popdown();
                }
                3 => {
                    menu.popdown();
                    #[allow(deprecated)]
                    let holder: Rc<RefCell<Option<gtk::FileChooserNative>>> = Rc::default();
                    let clear = holder.clone();
                    let parent: &gtk::Window = app.ui.window.upcast_ref();
                    if let Some(dialog) = crate::viewer::save_attachment(
                        parent,
                        &app.images,
                        attachment.clone(),
                        None,
                        None,
                        move || {
                            clear.replace(None);
                        },
                    ) {
                        holder.replace(Some(dialog));
                    }
                }
                _ => {
                    menu.popdown();
                    app.images.media.open(&attachment);
                }
            });
            list.append(&button);
        }
        list.append(&status);
        popover.set_child(Some(&list));
        popup(&popover, anchor);
    }

    fn reaction_picker(self: &Rc<Self>, id: String, anchor: &gtk::Widget) {
        let mine: HashSet<String> = {
            let state = self.state.borrow();
            let me = state
                .session
                .as_ref()
                .map(|session| session.author.id.clone())
                .or_else(|| state.account.as_ref().map(|account| account.id.clone()));
            state
                .message(&id)
                .map(|message| {
                    state
                        .reactions
                        .projected(&message.reactions, &message.id, me.as_deref())
                        .into_iter()
                        .filter(|reaction| {
                            me.as_ref()
                                .is_some_and(|me| reaction.author_ids.contains(me))
                        })
                        .map(|reaction| reaction.emoji)
                        .collect()
                })
                .unwrap_or_default()
        };
        let here = {
            let state = self.state.borrow();
            state
                .direct
                .is_none()
                .then(|| state.space.clone())
                .flatten()
        };
        let app = self.clone();
        crate::picker::show(
            &self.images,
            anchor,
            "Add a reaction",
            mine,
            Some(self.reaction_custom(here)),
            move |emoji, active| {
                app.react(id.clone(), emoji, active);
            },
        );
    }

    // ---------------------------------------------------------------------
    // Worker events.

    /// Keeps the open channel's thread dots current: marks the open thread
    /// read through its newest reply, else asks for a fresh snapshot.
    fn sync_thread_unread(&self, state: &mut State) {
        if state.thread_unread_busy || state.direct.is_some() {
            return;
        }
        let (Some(token), Some(channel)) = (state.token.clone(), state.channel.clone()) else {
            return;
        };
        let read = state
            .thread
            .as_ref()
            .filter(|thread| !thread.loading)
            // A thread marked unread this visit stays unread.
            .filter(|thread| {
                state
                    .marked
                    .as_ref()
                    .is_none_or(|(_, root, _)| root.as_ref() != Some(&thread.root))
            })
            .and_then(|thread| {
                let unread = state.thread_unread.get(&thread.root)?.parse::<u64>().ok()?;
                let newest = state
                    .timeline
                    .messages()
                    .filter(|message| message.thread_root_id.as_deref() == Some(&thread.root))
                    .filter_map(|message| message.seq.parse::<u64>().ok())
                    .max()?;
                (newest >= unread).then(|| (thread.root.clone(), newest.to_string()))
            });
        if read.is_none() && !state.thread_unread_dirty {
            return;
        }
        if read.is_none() {
            state.thread_unread_dirty = false;
        }
        state.thread_unread_revision += 1;
        state.thread_unread_busy = true;
        self.worker.send(Command::ThreadUnread {
            scope: (state.epoch, state.navigation, channel),
            revision: state.thread_unread_revision,
            token,
            read,
        });
    }

    /// Invite and message links from the OS (a launch argument or a later
    /// click handed off by `app_link`, including Caper's own message links)
    /// open once signed in with a profile, as on egui.
    fn poll_invite_links(self: &Rc<Self>) {
        if let Some(links) = &*self.invite_links.borrow() {
            // A launch without a link only brought the window back.
            while let Ok(code) = links.try_recv() {
                if code != caper_client::app_link::OPEN {
                    *self.pending_invite.borrow_mut() = Some(code);
                }
            }
        }
        let ready = {
            let state = self.state.borrow();
            state.token.is_some() && state.page() == Page::Chat && !state.needs_profile()
        };
        if !ready || self.profile_dialog.borrow().is_some() {
            return;
        }
        let code = self.pending_invite.borrow_mut().take();
        if let Some(code) = code {
            // A message link (`m/<channel>/<message>`) opens that message.
            match caper_client::app_link::message_target(&code) {
                Some((channel, message)) => self.open_message_link(channel, message),
                None => self.open_invite_link(&code),
            }
        }
    }

    fn conversation_key(&self) -> ConversationKey {
        let state = self.state.borrow();
        (
            state.space.clone(),
            state.channel.clone(),
            state.direct.clone(),
        )
    }

    /// Play on a link preview's player: raises the one already playing it,
    /// or replaces whatever plays with it. Without the web player the
    /// card's link opens in the browser.
    fn play_embed(&self, play: String, provider: &str, size: (i32, i32), fallback: String) {
        let mut playing = self.web_player.borrow_mut();
        if let Some((player, _)) = playing.as_mut().filter(|(player, _)| player.play == play) {
            player.raise();
            return;
        }
        *playing = None;
        let Some(page) = caper_web_player::play_page(&play) else {
            return crate::media::open_uri(&fallback);
        };
        let wakes = self.wakes.clone();
        let wake = move || wakes.wake();
        match crate::web_player::Player::start(&page, provider, size, fallback.clone(), wake) {
            Some(mut player) => {
                player.play = play;
                *playing = Some((player, self.conversation_key()));
            }
            None => crate::media::open_uri(&fallback),
        }
    }

    /// The player's reports; it closes when its conversation is left.
    fn poll_web_player(&self) {
        let key = self.conversation_key();
        let mut playing = self.web_player.borrow_mut();
        let Some((player, started)) = playing.as_mut() else {
            return;
        };
        if *started != key {
            *playing = None;
            return;
        }
        for notice in player.poll() {
            match notice {
                crate::web_player::Notice::Open(url) => crate::media::open_uri(&url),
                crate::web_player::Notice::Gone => {
                    *playing = None;
                    return;
                }
                crate::web_player::Notice::Failed => {
                    crate::media::open_uri(&player.fallback);
                    *playing = None;
                    return;
                }
            }
        }
    }

    /// Drains the worker's events, then updates what they changed.
    fn receive(self: &Rc<Self>) {
        // Before draining, so an event arriving meanwhile wakes again.
        self.wakes.draining();
        let mut typing = false;
        let mut presence = false;
        let mut voice_layout = false;
        // Only typing, presence, or voice roster/status arrived: no row, page
        // or modal state changed, so skip full `render()` / `render_rows()`.
        let mut ambient = None;
        let mut forwards = Vec::new();
        let mut deferred = Vec::new();
        {
            let mut state = self.state.borrow_mut();
            while let Ok(event) = self.worker.events.try_recv() {
                typing |= matches!(event, Event::Gateway(GatewayEvent::Typing { .. }));
                presence |= matches!(
                    event,
                    Event::Gateway(
                        GatewayEvent::Presence { .. } | GatewayEvent::ExtraPresence { .. }
                    )
                );
                let is_voice_ambient = matches!(
                    event,
                    Event::VoiceActivityLoaded { .. }
                        | Event::MediaStatus { .. }
                        | Event::Gateway(
                            GatewayEvent::VoiceRoster { .. }
                                | GatewayEvent::VoiceUnavailable { .. }
                                | GatewayEvent::VoiceReset { .. }
                        )
                );
                voice_layout |= is_voice_ambient;
                ambient = Some(
                    ambient.unwrap_or(true)
                        && (is_voice_ambient
                            || matches!(
                                event,
                                Event::Gateway(
                                    GatewayEvent::Typing { .. }
                                        | GatewayEvent::Presence { .. }
                                        | GatewayEvent::ExtraPresence { .. }
                                )
                            )),
                );
                match event {
                    Event::Forward {
                        generation,
                        request,
                        result,
                    } => forwards.push((generation, request, result)),
                    Event::NotificationActivity { epoch } if epoch == state.epoch => {
                        // Unread state changed somewhere; an open inbox refreshes.
                        state.inbox.refreshed = None;
                        self.refresh_unread(&mut state);
                        self.load_directs(&state);
                    }
                    Event::NotificationError { epoch, error } if epoch == state.epoch => {
                        state.error = Some(error);
                    }
                    event @ Event::InvitationLoaded {
                        epoch, navigation, ..
                    } if epoch == state.epoch && navigation == state.navigation => {
                        deferred.push(event)
                    }
                    event @ (Event::Profiled { .. }
                    | Event::AvatarHistory { .. }
                    | Event::Picture { .. }
                    | Event::Emoji { .. }
                    | Event::OpenNotification { .. }
                    | Event::ActivityRead { .. }
                    | Event::SwitcherSpace { .. }
                    | Event::SearchCompleted { .. }
                    | Event::SearchHistoryLoaded { .. }
                    | Event::SearchHistoryRecorded { .. }
                    | Event::Dictated { .. }
                    | Event::DraftsLoaded { .. }
                    | Event::SignedInDrafts { .. }
                    | Event::DraftSaved { .. }
                    | Event::DraftFileDownloaded { .. }
                    | Event::TimeZoneReported { .. }
                    | Event::ScheduledLoaded { .. }
                    | Event::SignedInScheduled { .. }
                    | Event::TimeZonesLoaded { .. }
                    | Event::Scheduled { .. }
                    | Event::ScheduledChanged { .. }
                    | Event::Profiles {
                        event:
                            ProfileEvent::Ready | ProfileEvent::Draft(_) | ProfileEvent::Scheduled(_),
                        ..
                    }) => deferred.push(event),
                    event => self.handle(&mut state, event),
                }
            }
            self.sync_thread_unread(&mut state);
            if let Some(error) = state.fading_error.take() {
                self.fade_error(error);
            }
        }
        // Who is typing, who is online, and voice sidebar state have their own
        // panels; rebuilding every message row for them is wasted work.
        if ambient == Some(true) {
            if typing {
                self.tick();
                self.render_typing();
            }
            if voice_layout {
                self.receive_voice();
                self.render_voice();
                self.render_layout();
            }
            if presence {
                self.render_members();
            }
            return;
        }
        // Non-worker wakes (voice speaking rings, timers, updates, dialogs):
        // avoid rescanning the whole timeline when no chat/worker event arrived.
        if ambient.is_none() {
            let voice_before = {
                let voice = self.voice.borrow();
                (
                    std::mem::discriminant(&voice.state.phase),
                    voice.active_space.clone(),
                    voice.state.active_channel().map(str::to_owned),
                    voice.direct,
                )
            };
            self.poll_profile_picture();
            if self.profile_dialog.borrow().is_some() {
                self.render_profile();
            }
            self.render_updates();
            self.poll_whats_new();
            self.poll_invite_links();
            self.poll_web_player();
            self.receive_voice();
            self.render_voice();
            let voice_changed = {
                let voice = self.voice.borrow();
                (
                    std::mem::discriminant(&voice.state.phase),
                    voice.active_space.clone(),
                    voice.state.active_channel().map(str::to_owned),
                    voice.direct,
                ) != voice_before
            };
            if voice_changed {
                self.render();
            }
            return;
        }
        for (generation, request, result) in forwards {
            self.forward_result(generation, request, result);
        }
        for event in deferred {
            match event {
                Event::Profiled { generation, result } => self.profiled(generation, result),
                Event::Dictated { key, result } => self.dictated(key, result),
                Event::InvitationLoaded {
                    space,
                    channel,
                    result,
                    ..
                } => self.invitation_loaded(space, channel, result),
                Event::AvatarHistory {
                    epoch,
                    request,
                    result,
                } if epoch == self.state.borrow().epoch => self.previous_pictures(request, result),
                Event::Picture {
                    epoch,
                    target,
                    result,
                } if epoch == self.state.borrow().epoch => self.picture_changed(target, result),
                Event::Emoji { epoch, outcome } if epoch == self.state.borrow().epoch => {
                    self.emoji_outcome(outcome)
                }
                Event::OpenNotification { epoch, alert } if epoch == self.state.borrow().epoch => {
                    self.open_alert(alert)
                }
                Event::SwitcherSpace { epoch, detail } if epoch == self.state.borrow().epoch => {
                    self.switcher_space(*detail)
                }
                Event::SearchCompleted {
                    epoch,
                    request,
                    append,
                    result,
                } if epoch == self.state.borrow().epoch => {
                    self.on_search_completed(request, append, result)
                }
                Event::SearchHistoryLoaded { epoch, result }
                    if epoch == self.state.borrow().epoch =>
                {
                    self.on_search_history_loaded(result)
                }
                Event::SearchHistoryRecorded { epoch, result }
                    if epoch == self.state.borrow().epoch =>
                {
                    self.on_search_history_recorded(result)
                }
                Event::ActivityRead {
                    epoch,
                    items,
                    result,
                } if epoch == self.state.borrow().epoch => self.inbox_read(items, result),
                event @ (Event::TimeZoneReported { .. }
                | Event::ScheduledLoaded { .. }
                | Event::SignedInScheduled { .. }
                | Event::TimeZonesLoaded { .. }
                | Event::Scheduled { .. }
                | Event::ScheduledChanged { .. }
                | Event::Profiles {
                    event: ProfileEvent::Scheduled(_),
                    ..
                }) => self.scheduled_event(event),
                event @ (Event::DraftsLoaded { .. }
                | Event::SignedInDrafts { .. }
                | Event::DraftSaved { .. }
                | Event::DraftFileDownloaded { .. }
                | Event::Profiles { .. }) => self.draft_event(event),
                _ => {}
            }
        }
        self.poll_profile_picture();
        self.renew_reading();
        self.schedule_pending_retry();
        let setup = std::mem::take(&mut self.state.borrow_mut().profile_setup);
        if setup {
            self.open_profile_editor();
        }
        self.follow_forward();
        let arrived = self.state.borrow_mut().arrival_ready.take();
        if let Some((message, root)) = arrived {
            self.jump_to_message(message, root);
        }
        let thread = self.state.borrow_mut().forward_thread.take();
        if let Some((root, focus)) = thread {
            self.open_thread_at(root, focus);
        }
        if typing {
            self.tick();
        }
        let jumping = self.state.borrow().jump_to.is_some();
        if jumping {
            self.render_rows();
            self.continue_jump();
        }
        self.render_pins();
        if std::mem::take(&mut self.state.borrow_mut().clear_code) {
            self.ui.code.set_text("");
        }
        let created = self.state.borrow_mut().open_created.take();
        if let Some(id) = created {
            self.close_start_direct();
            self.close_profile();
            self.open_direct(id);
            // After the card's popover has handed focus back to its anchor.
            let app = self.clone();
            glib::idle_add_local_once(move || app.focus_composer());
        }
        self.render_profile();
        self.render_updates();
        self.poll_whats_new();
        self.poll_invite_links();
        self.request_link_cards();
        self.poll_web_player();
        self.render_settings();
        let found = self.state.borrow_mut().direct_recipient.take();
        if let Some(person) = found {
            let submit = std::mem::take(&mut self.state.borrow_mut().direct_submit);
            self.add_direct_person(person);
            if submit {
                self.submit_start_direct(true);
            }
        }
        self.render_start_direct();
        self.render_group();
        self.start_membership_refresh();
        self.render_admin();
        self.render_official();
        self.receive_voice();
        // A file that finished uploading joins its synced draft.
        self.sync_drafts(&mut self.state.borrow_mut());
        self.render();
    }

    fn handle(&self, state: &mut State, event: Event) {
        match event {
            Event::Restored { generation, result } if generation == state.generation => {
                match result {
                    Ok(Some((token, account, spaces))) => {
                        self.establish(state, token, account, spaces)
                    }
                    Ok(None) => state.page = Some(Page::SignIn),
                    Err(error) => {
                        state.page = Some(Page::SignIn);
                        state.error = Some(error);
                    }
                }
            }
            Event::CodeRequested { generation, result } if generation == state.generation => {
                state.busy = false;
                state.signin_error_stale = false;
                let resend = std::mem::take(&mut state.resending);
                match result {
                    Ok(challenge) => {
                        let cooldown = challenge.resend_cooldown();
                        let resends_remaining =
                            challenge.next_resends_remaining(state.resends_remaining, resend);
                        let status = challenge.status_notice(resend, resends_remaining);
                        state.challenge = Some(challenge.challenge_id);
                        state.code_sent_at = Some(Instant::now());
                        state.resend_cooldown = cooldown;
                        state.attempts_remaining = None;
                        state.clear_code = true;
                        state.resends_remaining = resends_remaining;
                        state.signin_status = status;
                        state.error = None;
                    }
                    Err(error) => state.error = Some(error),
                }
            }
            Event::Verified {
                generation,
                result,
                attempts_remaining,
            } if generation == state.generation => {
                state.busy = false;
                state.signin_error_stale = false;
                state.attempts_remaining = attempts_remaining;
                match result {
                    Ok((token, account, spaces)) => {
                        state.challenge = None;
                        state.signin_status = None;
                        state.error = None;
                        self.worker.send(Command::PersistCredential {
                            generation: state.generation,
                            token: token.clone(),
                        });
                        self.establish(state, token, account, spaces);
                    }
                    Err(error) => state.error = Some(error),
                }
            }
            Event::Credential {
                result: Err(error), ..
            } => state.error = Some(error),
            Event::LoggedOut {
                generation,
                result: Err(error),
            } if generation == state.generation => {
                state.error = Some(format!(
                    "Logged out, but couldn\u{2019}t reach Caper to finish: {error}"
                ));
            }
            Event::DirectsLoaded {
                generation,
                result: Ok(directs),
            } if generation == state.epoch => state.set_directs(directs),
            // Fetched with the account at sign-in.
            Event::SignedInDirects {
                token,
                result: Ok(directs),
            } if state.token.as_ref() == Some(&token) => state.set_directs(directs),
            Event::DirectLookedUp {
                generation,
                request,
                username,
                result,
                ..
            } if generation == state.epoch
                && request == state.direct_lookup
                && state.direct_finding =>
            {
                state.direct_finding = false;
                let current = self
                    .direct_dialog
                    .borrow()
                    .as_ref()
                    .map(|dialog| dialog.field.text());
                if current.as_deref() == Some(username.as_str()) {
                    match result {
                        // Becomes a pill once events are handled.
                        Ok(person) => state.direct_recipient = Some(person),
                        Err(error) => {
                            state.direct_submit = false;
                            state.direct_error = Some(error);
                        }
                    }
                }
            }
            Event::DirectCreated {
                generation,
                navigation,
                result,
            } if generation == state.epoch => {
                state.direct_opening = false;
                match result {
                    Ok(direct) => {
                        state.directs.retain(|item| item.id != direct.id);
                        let id = direct.id.clone();
                        state.directs.push(direct);
                        state.layout += 1;
                        if navigation == state.navigation {
                            state.open_created = Some(id);
                        }
                    }
                    Err(error) if navigation == state.navigation => {
                        state.direct_error = Some(error);
                    }
                    Err(_) => {}
                }
            }
            Event::Account { epoch, result } if epoch == state.epoch => {
                self.account_result(state, result);
            }
            Event::ActivityLoaded {
                epoch,
                request,
                more,
                result,
            } if epoch == state.epoch => state.inbox.finish(request, more, result),
            Event::ActivitySent {
                epoch,
                send,
                result,
            } if epoch == state.epoch => {
                self.inbox_reply_sent(state, &send, result);
            }
            Event::ActivityReacted {
                epoch,
                request,
                result,
            } if epoch == state.epoch => self.inbox_reacted(state, request, result),
            Event::ProfileStatus {
                epoch,
                person,
                status,
            } if epoch == state.epoch => {
                if let Some(card) = state.card.as_mut().filter(|card| card.person == person) {
                    card.status = Some(status.clone());
                }
                if let Some(reply) = state.replies.get_mut(&person).filter(|reply| reply.sending) {
                    reply.status = Some(status);
                }
            }
            // The update review's report: it stays in the review.
            Event::ProfileSent {
                epoch,
                send,
                result,
                ..
            } if epoch == state.epoch
                && state
                    .update_report
                    .as_ref()
                    .is_some_and(|report| report.client_id == send.client_id) =>
            {
                if let Some(direct) = result.as_ref().ok().or(send.direct.as_ref()) {
                    state.directs.retain(|item| item.id != direct.id);
                    state.directs.push(direct.clone());
                    state.layout += 1;
                }
                if let Some(report) = state.update_report.as_mut() {
                    report.state = result.map(|_| true).map_err(|error| error.message);
                }
            }
            Event::WhatsNew(result) => self.whats_new_loaded(result),
            Event::ProfileSent {
                epoch,
                person,
                send,
                result,
            } if epoch == state.epoch => {
                if let Some(direct) = result.as_ref().ok().or(send.direct.as_ref()) {
                    state.directs.retain(|item| item.id != direct.id);
                    state.directs.push(direct.clone());
                    state.layout += 1;
                }
                if let Some(card) = state.card.as_mut().filter(|card| card.person == person) {
                    card.sending = false;
                    card.status = None;
                    let share = card.share.take();
                    match result {
                        Ok(direct) => {
                            if let Some(share) = share {
                                share.send();
                            }
                            state.card = None;
                            state.open_created = Some(direct.id);
                        }
                        Err(error) => {
                            // A GIF isn't retried as the card's next text.
                            if !send.open_only && send.gif.is_none() {
                                card.retry_id = error.uncertain.then_some(send.client_id);
                            }
                            card.error = Some(error.message);
                        }
                    }
                }
            }
            // A failed refresh keeps the previous list (or the peer fallback).
            Event::PeopleLoaded {
                generation,
                result: Ok(people),
            } if generation == state.epoch => state.people = Some(people),
            Event::UnreadLoaded {
                epoch,
                visit: Some(visit),
                result,
                ..
            } if epoch == state.epoch => {
                if matches!(&state.unread_snapshot, Some((navigation, None)) if *navigation == visit)
                {
                    // Its visit takes it once the history is in; after a
                    // failure the visit asks again.
                    state.unread_snapshot = result.ok().map(|unread| (visit, Some(unread)));
                } else if visit == state.navigation && state.unread_visit_pending {
                    state.unread_visit_pending = false;
                    if let (Ok(unread), Some(channel)) = (&result, &state.channel) {
                        state.unread_boundary = unread.boundary(channel);
                    }
                    if state.joined() {
                        self.mark_seen(state);
                    }
                }
            }
            Event::UnreadLoaded {
                epoch,
                revision,
                result: Ok(unread),
                ..
            } if epoch == state.epoch && revision == state.unread_revision => {
                let mut reads = HashMap::new();
                let counts: HashMap<_, _> = unread
                    .spaces
                    .into_iter()
                    .map(|space| {
                        let channels = space
                            .channels
                            .into_iter()
                            .map(|channel| {
                                let read = channel
                                    .read_seq
                                    .as_deref()
                                    .and_then(|seq| seq.parse::<u64>().ok())
                                    .unwrap_or(0);
                                let last = channel.last_seq.parse::<u64>().unwrap_or(0);
                                reads.insert(channel.id.clone(), (read, last));
                                let count = channel.unread_count.unwrap_or(u64::from(last > read));
                                (channel.id, (count, channel.mention_count.unwrap_or(0)))
                            })
                            .collect();
                        (space.id, channels)
                    })
                    .collect();
                // Each poll usually matches what the sidebar already shows.
                // `reads` only feeds the switcher's Mark as read, never the
                // sidebar, so a moved `last_seq` alone rebuilds nothing.
                let changed =
                    state.unread != counts || state.feedback_waiting != unread.feedback_waiting;
                state.unread = counts;
                state.reads = reads;
                // A closed inbox loads ahead when its count changes, so it
                // opens on these notifications.
                if let Some(count) = unread.badge_count
                    && state.inbox.count_changed(count)
                {
                    self.load_inbox(state, false, true);
                }
                state.feedback_waiting = unread.feedback_waiting;
                if changed {
                    state.layout += 1;
                }
                self.clear_open_unread(state);
            }
            Event::MarkedUnread {
                epoch,
                target,
                result,
            } if epoch == state.epoch => match result {
                Ok(()) => {
                    use caper_client::api::UnreadTarget;
                    // Unread counts, thread dots, the DM list and the inbox
                    // follow the server.
                    match &target {
                        UnreadTarget::Channel { channel, .. } => {
                            state.reads.remove(channel);
                        }
                        UnreadTarget::Direct { .. } => self.load_directs(state),
                        UnreadTarget::Thread { .. } => state.thread_unread_dirty = true,
                    }
                    self.refresh_unread(state);
                    self.load_inbox(state, false, true);
                }
                Err(_) => {
                    state.marked = None;
                    state.error = Some("Couldn’t mark unread. Try again.".into());
                }
            },
            Event::MessageLinkResolved {
                epoch,
                message,
                open: false,
                result,
                ..
            } if epoch == state.epoch => {
                state
                    .link_cards
                    .resolved(&message, result.map(|source| source.map(|source| *source)));
            }
            Event::MessageLinkResolved { epoch, result, .. } if epoch == state.epoch => {
                match result {
                    Ok(Some(source)) if source.message.is_deleted() => {
                        state.error = Some("That message was deleted.".into());
                    }
                    Ok(Some(source)) => {
                        let message = source.message;
                        let channel = message.channel_id.clone();
                        let root = message.thread_root_id.clone();
                        if state.channel.as_deref() == Some(&channel) {
                            state.arrival_ready = Some((message.id, root));
                        } else {
                            match source.space_id {
                                Some(space) => {
                                    self.navigate(state, Some(space), Some(channel.clone()));
                                }
                                None => self.enter_direct(state, channel.clone()),
                            }
                            state.arrival = Some((state.navigation, channel, message.id, root));
                        }
                    }
                    Ok(None) => state.error = Some("You can’t view that message.".into()),
                    Err(_) => {
                        state.error = Some("Couldn’t open that message. Try again.".into());
                    }
                }
            }
            Event::ChannelRead {
                epoch,
                space,
                channel,
                result: Ok(()),
                ..
            } if epoch == state.epoch => state.channel_read(&space, &channel),
            Event::SpaceRead {
                epoch,
                space,
                result: Ok(channels),
            } if epoch == state.epoch => {
                state.space_read(&space);
                for (channel, seq) in channels {
                    let through = seq.parse::<u64>().unwrap_or(0);
                    let entry = state.read_through.entry(channel).or_insert(0);
                    if through > *entry {
                        *entry = through;
                    }
                }
            }
            Event::ThreadSubscription {
                generation,
                channel,
                root,
                result,
            } if generation == state.generation
                && state.channel.as_deref() == Some(channel.as_str()) =>
            {
                state.thread_subscription_prefetch.remove(&root);
                if let Ok(sub) = &result {
                    if state.thread_subscriptions.len() >= 64
                        && !state.thread_subscriptions.contains_key(&root)
                    {
                        state.thread_subscriptions.clear();
                    }
                    state.thread_subscriptions.insert(root.clone(), sub.clone());
                }
                if let Some(thread) = state.thread.as_mut().filter(|t| t.root == root) {
                    thread.subscription_saving = false;
                    if let Ok(sub) = result {
                        thread.subscription = Some(sub);
                    }
                }
            }
            Event::NavigationPrepared {
                generation,
                navigation,
                result,
            } if generation == state.generation && navigation == state.navigation => {
                self.navigation_prepared(state, result)
            }
            Event::OlderLoaded {
                generation,
                request,
                channel,
                result,
            } if generation == state.generation
                && request == state.request
                && state.channel.as_deref() == Some(&channel) =>
            {
                state.loading_older = false;
                match result {
                    Ok(history) => {
                        state.has_more = history.has_more;
                        if let (Some(window), Some(first)) =
                            (&mut state.context_window, history.messages.first())
                        {
                            window.start = first.seq.parse().unwrap_or(window.start);
                        }
                        if state.timeline.prepend(history.messages).is_err() {
                            state.error = Some("Couldn\u{2019}t load messages. Try again.".into());
                        }
                    }
                    Err(_) => {
                        state.error = Some("Couldn’t load older messages.".into());
                        state.retry = Some(Retry::Older);
                    }
                }
            }
            Event::ThreadUnread {
                scope,
                revision,
                read,
                result,
            } if scope
                == (
                    state.epoch,
                    state.navigation,
                    state.channel.clone().unwrap_or_default(),
                )
                && revision == state.thread_unread_revision =>
            {
                state.thread_unread_busy = false;
                match result {
                    Ok(threads) => {
                        if let Some((root, seq)) = read {
                            if state.thread_unread.get(&root).is_some_and(|unread| {
                                unread.parse::<u64>().unwrap_or(0)
                                    <= seq.parse::<u64>().unwrap_or(0)
                            }) {
                                state.thread_unread.remove(&root);
                            }
                            state.thread_unread_dirty = true;
                        } else {
                            state.thread_unread = threads;
                        }
                    }
                    // Tried again with the next change or visit.
                    Err(_) => state.thread_unread_dirty = true,
                }
            }
            Event::VoiceActivityLoaded { epoch, result } if epoch == state.epoch => {
                state.voice_activity_loading = false;
                // A failed read keeps the last badges.
                if let Ok(spaces) = result {
                    let spaces = spaces.into_iter().collect();
                    if spaces != state.voice_activity {
                        state.voice_activity = spaces;
                        state.layout += 1;
                    }
                }
            }
            Event::SessionCreated { generation, result } if generation == state.generation => {
                match result {
                    Ok(session) => {
                        state.session = Some(session);
                        state.session_error = None;
                    }
                    Err(error) => {
                        state.session_error = Some(error);
                        state.retry = Some(Retry::Session);
                    }
                }
                state.layout += 1;
            }
            Event::ThreadLoaded {
                generation,
                request,
                channel,
                root,
                result,
            } if generation == state.generation && state.channel.as_deref() == Some(&channel) => {
                let was_prefetch = state
                    .thread_prefetch
                    .get(&root)
                    .is_some_and(|&pending| pending == request);
                if was_prefetch {
                    state.thread_prefetch.remove(&root);
                }
                let is_open = state
                    .thread
                    .as_ref()
                    .is_some_and(|thread| thread.root == root && thread.request == request);
                if is_open || was_prefetch {
                    match result {
                        Ok(history)
                            if history.root.channel_id == channel
                                && history
                                    .messages
                                    .iter()
                                    .all(|message| message.channel_id == channel) =>
                        {
                            if state.thread_cache.len() >= 24
                                && !state.thread_cache.contains_key(&root)
                            {
                                state.thread_cache.clear();
                            }
                            state
                                .thread_cache
                                .insert(root.clone(), (history.root.clone(), history.has_more));
                            if is_open && let Some(thread) = &mut state.thread {
                                thread.loading = false;
                                thread.message = Some(history.root);
                                thread.has_more = history.has_more;
                            }
                            if state.timeline.prepend(history.messages).is_err() && is_open {
                                state.error =
                                    Some("Couldn\u{2019}t load messages. Try again.".into());
                            }
                        }
                        Ok(_) if is_open => {
                            state.error =
                                Some("Couldn\u{2019}t load this thread. Try again.".into())
                        }
                        Err(error) if is_open => {
                            state.thread = None;
                            state.error = Some(error.message);
                        }
                        Ok(_) | Err(_) => {}
                    }
                }
            }
            Event::Sent {
                generation,
                channel,
                client_id,
                result,
            } if current(
                generation,
                state.generation,
                Some(&channel),
                state.channel.as_deref(),
            ) && state
                .pending
                .as_ref()
                .is_some_and(|pending| pending.client_id == client_id) =>
            {
                let pending = state.pending.take();
                match result {
                    Ok(message) => {
                        state.send_error = None;
                        if state.timeline.merge_sent(message).is_err() {
                            state.send_error = Some(
                                "Your message may not have sent. Check the conversation \
                                 before sending again."
                                    .into(),
                            );
                        } else if let Some(share) = pending.and_then(|pending| pending.share) {
                            // Best effort, once KLIPY's GIF is really sent.
                            share.send();
                        }
                        self.mark_read(state);
                        // A reply can answer a report.
                        self.sent_in_visit(state);
                    }
                    // A network drop or server error may have stored it:
                    // it stays pending and goes again unchanged (same
                    // client message ID) on retry or once the gateway is live.
                    Err(failure) if !failure.rejected() && pending.is_some() => {
                        state.send_error = Some(format!(
                            "{} It will be sent again automatically, or press Enter to retry now.",
                            failure.message
                        ));
                        state.pending = pending.map(|pending| Pending {
                            unconfirmed: true,
                            retry_scheduled: false,
                            ..pending
                        });
                    }
                    Err(failure) => {
                        state.send_error = Some(failure.message);
                        if let Some(pending) = pending {
                            state.files.extend(pending.files);
                            state.files_revision += 1;
                            if let Some(quote) = pending.reply_quote {
                                if let Some(root) = pending.thread.as_deref() {
                                    if let Some(thread) = state.thread.as_mut().filter(|thread| {
                                        thread.root == root && thread.reply.is_none()
                                    }) {
                                        thread.reply = Some(Box::new(quote));
                                    }
                                } else if state.compose.is_none() {
                                    state.compose = Some(Compose::Reply {
                                        id: quote.id.clone(),
                                        quote: Box::new(quote),
                                    });
                                }
                            }
                            state.returned_draft = Some((pending.text, pending.thread.is_some()));
                        }
                    }
                }
                // Send the next queued message (or waiting voice message) in FIFO order.
                self.send_next_queued(state);
                self.send_voice_messages(state);
            }
            Event::Reacted {
                generation,
                channel,
                message,
                emoji,
                active,
                result,
                ..
            } if current(
                generation,
                state.generation,
                Some(&channel),
                state.channel.as_deref(),
            ) =>
            {
                match state
                    .reactions
                    .reacted(&channel, &message, &emoji, active, result)
                {
                    Reacted::Acknowledged(update) => {
                        if state.timeline.merge_reaction_ack(update).is_err() {
                            self.reload(state);
                        }
                        self.send_next_reaction(state, &message);
                    }
                    Reacted::Reload => self.reload(state),
                    Reacted::ClearChannel(error) => {
                        self.reload(state);
                        state.error = Some(error);
                    }
                    Reacted::Failed => self.send_next_reaction(state, &message),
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
            } if generation == state.generation
                && request == state.request
                && state.channel.as_deref() == Some(&channel) =>
            {
                self.accept_context(state, &anchor, newer, result);
                if !newer {
                    self.report_context_loaded(state, &anchor);
                }
            }
            Event::FeedbackLoaded {
                epoch,
                request,
                result,
            } if epoch == state.epoch => state.feedback.finish(request, result),
            // Successful writes leave the other rows and older pages be.
            Event::FeedbackArchived {
                epoch,
                result: Err(error),
            } if epoch == state.epoch => self.feedback_archive_failed(state, error),
            Event::MessageVersions {
                generation,
                request,
                channel,
                message,
                result,
            } if current(
                generation,
                state.generation,
                Some(&channel),
                state.channel.as_deref(),
            ) =>
            {
                self.accept_versions(state, request, &message, result)
            }
            Event::Reactors {
                generation,
                channel,
                message,
                revision,
                result,
            } if current(
                generation,
                state.generation,
                Some(&channel),
                state.channel.as_deref(),
            ) =>
            {
                if let Some(cached) = state.reactors.get_mut(&message) {
                    cached.loaded(&message, &revision, result);
                }
            }
            Event::Pinned {
                generation,
                channel,
                message,
                result,
                ..
            } if current(
                generation,
                state.generation,
                Some(&channel),
                state.channel.as_deref(),
            ) =>
            {
                match result {
                    Ok(update) if update.channel_id == channel && update.message.id == message => {
                        if state.timeline.merge_pin_ack(update).is_err() {
                            self.reload(state);
                        }
                    }
                    Ok(_) => self.reload(state),
                    Err(error) => state.send_error = Some(error.message),
                }
            }
            Event::EditSnapshot {
                generation,
                request,
                channel,
                message,
                reloaded,
                result,
            } if current(
                generation,
                state.generation,
                Some(&channel),
                state.channel.as_deref(),
            ) =>
            {
                let ours = matches!(&state.compose, Some(Compose::Edit { original, request: sent, .. })
                    if original.id == message && *sent == request);
                match result {
                    // The latest version replaces the draft, and the next
                    // save expects its revision.
                    Ok(snapshot) if ours && reloaded => {
                        let text = snapshot.content.text.clone();
                        let (stashed_text, stashed_files) = match state.compose.take() {
                            Some(Compose::Edit {
                                stashed_text,
                                stashed_files,
                                ..
                            }) => (stashed_text, stashed_files),
                            _ => (String::new(), Vec::new()),
                        };
                        let gif = snapshot.content.gif.clone();
                        self.clear_edit_files(state, true);
                        self.seed_edit_files(state, &snapshot);
                        state.compose = Some(Compose::Edit {
                            original: snapshot.clone(),
                            request: 0,
                            stashed_text,
                            stashed_files,
                            gif,
                            gif_share: None,
                        });
                        state.send_error = None;
                        state.edit_failed = false;
                        // Written by `render`, outside this borrow.
                        state.restore_draft = Some(text);
                        if state.timeline.merge_edit_ack(*snapshot).is_err() {
                            self.reload(state);
                        }
                    }
                    Ok(snapshot) => {
                        if ours {
                            if let Some(Compose::Edit {
                                stashed_text,
                                stashed_files,
                                gif_share,
                                ..
                            }) = state.compose.take()
                            {
                                if let Some(share) = gif_share {
                                    share.send();
                                }
                                self.clear_edit_files(state, false);
                                state.files.extend(stashed_files);
                                state.files_revision += 1;
                                state.restore_draft = Some(stashed_text);
                            } else {
                                state.restore_draft = Some(String::new());
                            }
                            state.returned_draft = None;
                            state.send_error = None;
                            state.edit_failed = false;
                        }
                        if state.timeline.merge_edit_ack(*snapshot).is_err() {
                            self.reload(state);
                        }
                    }
                    Err(error) if ours => {
                        state.send_error = Some(error);
                        state.edit_failed = true;
                    }
                    Err(_) => {}
                }
            }
            Event::Deleted {
                generation,
                channel,
                result,
                ..
            } if current(
                generation,
                state.generation,
                Some(&channel),
                state.channel.as_deref(),
            ) =>
            {
                match result {
                    Ok(snapshot) => {
                        if state.timeline.merge_edit_ack(*snapshot).is_err() {
                            self.reload(state);
                        }
                    }
                    Err(error) => {
                        state.send_error = Some(if error.trim().is_empty() {
                            "Couldn’t delete the message. Try again.".into()
                        } else {
                            error
                        })
                    }
                }
            }
            // A dialog's change answers even after a navigation.
            Event::Admin { generation, result }
                if generation == state.generation || state.admin.busy =>
            {
                self.admin_result(state, result);
            }
            Event::MembershipRefreshed {
                epoch,
                request,
                revision,
                navigation,
                result,
            } if epoch == state.epoch => {
                self.membership_refreshed(state, request, revision, navigation, result);
            }
            Event::Klipy { token, config } if state.token.as_ref() == Some(&token) => {
                state.klipy = config;
            }
            // Toolbars pick these up the next time one is shown.
            Event::QuickReactions { token, quick } if state.token.as_ref() == Some(&token) => {
                crate::rows::set_quick_reactions(quick);
            }
            Event::AssetUsage { token, settings } if state.token.as_ref() == Some(&token) => {
                state.uploads = settings;
                state.uploads_checked = true;
            }
            Event::Upload { key, token, update } => self.upload_update(state, key, token, update),
            Event::AttachmentUrls { token, ids, result }
                if state.token.as_ref() == Some(&token) =>
            {
                if let Some(url) = self
                    .images
                    .media
                    .refreshed(&ids, result.unwrap_or_default())
                {
                    crate::media::open_uri(&url);
                }
            }
            Event::Gateway(event) => {
                if let Some(event) = self.voice_gateway(state, event) {
                    self.gateway(state, event);
                }
            }
            Event::MediaStatus {
                generation,
                root,
                enabled,
            } if generation == state.epoch => self.media_status(state, root, enabled),
            Event::VoiceChecked {
                request,
                voice_generation,
                space,
                channel,
                result,
            } => self.voice_checked(state, request, voice_generation, &space, &channel, result),
            // Account notification settings (Do Not Disturb, level, voice
            // starts) another device, or this one, saved.
            // Roles, overwrites or grants changed: fresh bits for the
            // spaces list and the open space.
            Event::Profiles {
                epoch,
                event: ProfileEvent::Permissions(_),
            } if epoch == state.epoch => self.permissions_changed(state),
            Event::Profiles {
                epoch,
                event: ProfileEvent::DirectUpdated(_),
            } if epoch == state.epoch => self.load_directs(state),
            Event::Profiles {
                epoch,
                event: ProfileEvent::ReadUpdated { channel_id, .. },
            } if epoch == state.epoch => {
                state.read_through.remove(&channel_id);
                self.load_directs(state);
                self.refresh_unread(state);
            }
            Event::Profiles {
                epoch,
                event: ProfileEvent::Lost,
            } if epoch == state.epoch => {
                state.admin.feed_live = false;
                state.admin.detail_checked = None;
            }
            Event::Roles {
                epoch,
                request,
                space,
                result,
            } if epoch == state.epoch => self.roles_result(state, request, &space, result),
            Event::Profiles {
                epoch,
                event: caper_client::gateway::ProfileEvent::NotificationSettings(settings),
            } if epoch == state.epoch => {
                state.settings.notifications.apply_account(settings);
                state.layout += 1;
            }
            Event::IncomingCall { epoch, alert } if epoch == state.epoch => {
                self.incoming_call(state, &alert)
            }
            _ => {}
        }
    }

    fn navigation_prepared(
        &self,
        state: &mut State,
        result: Result<caper_client::worker::PreparedNavigation, caper_client::worker::LoadError>,
    ) {
        // `navigate` drops a visit for any other conversation.
        let visit_request = state.visit_request.take();
        let report_focus = state
            .report_focus
            .take()
            .filter(|(navigation, _)| *navigation == state.navigation)
            .map(|(_, target)| target);
        if let Some(space_id) = state.pending_space.take() {
            self.reset_conversation(state, false);
            state.space = Some(space_id);
            state.detail = None;
            state.channel = None;
            state.presence.clear();
            state.unread_boundary = None;
            state.unread_visit_pending = false;
            state.thread_unread.clear();
            state.thread_unread_dirty = true;
            if let Ok(prepared) = &result {
                let target_channel = prepared
                    .conversation
                    .as_ref()
                    .map(|(history, _)| history.channel.id.as_str());
                state.restore_draft = Some(
                    target_channel
                        .map(|channel| state.drafts.get(channel).to_owned())
                        .unwrap_or_default(),
                );
            }
        }
        match result {
            Ok(prepared) => {
                if let Some((history, _)) = &prepared.conversation
                    && !self.visit_prepared(state, visit_request.clone(), history)
                {
                    return;
                }
                if let Some(mut detail) = prepared.detail {
                    if let Some(previous) = &state.detail {
                        detail.keep_permissions(previous);
                    }
                    state.detail = Some(detail);
                }
                match prepared.conversation {
                    Some((history, session)) => {
                        // Launch and a space opened without a channel learn the
                        // landing channel only now: its saved draft comes back,
                        // and text typed while it loaded becomes its draft.
                        if !matches!(state.compose, Some(Compose::Edit { .. })) {
                            let buffer = self.ui.composer.view.buffer();
                            let typed = if state.restore_draft.is_some() {
                                String::new()
                            } else {
                                buffer
                                    .text(&buffer.start_iter(), &buffer.end_iter(), true)
                                    .to_string()
                            };
                            if typed.trim().is_empty() {
                                state.restore_draft =
                                    Some(state.drafts.get(&history.channel.id).to_owned());
                            } else {
                                state.drafts.set(&history.channel.id, &typed);
                            }
                        }
                        state.channel = Some(history.channel.id.clone());
                        if state.direct.is_none()
                            && let Some(detail) = &state.detail
                            && detail
                                .channels
                                .iter()
                                .find(|entry| entry.id == history.channel.id)
                                .is_none_or(|entry| entry.joined)
                        {
                            state
                                .last_channel
                                .insert(detail.space.id.clone(), history.channel.id.clone());
                            if let Some(account) = &state.account {
                                self.save_landing(
                                    &account.id,
                                    &detail.space.id,
                                    &history.channel.id,
                                );
                            }
                        }
                        if state.direct.is_none() || state.channel_name.is_empty() {
                            state.channel_name = history.channel.name.clone();
                        }
                        state.markup.clear();
                        state.thread_cache.clear();
                        state.thread_prefetch.clear();
                        state.thread_subscriptions.clear();
                        state.thread_subscription_prefetch.clear();
                        state.reactors.clear();
                        if state
                            .timeline
                            .reset(history.messages, &history.cursor)
                            .and_then(|()| state.timeline.reset_pins(history.pinned_messages))
                            .is_err()
                        {
                            state.error = Some("Couldn\u{2019}t load messages. Try again.".into());
                        }
                        state.has_more = history.has_more;
                        match session {
                            Ok(session) => state.session = Some(session),
                            Err(error) => {
                                state.session_error = Some(error);
                                state.retry = Some(Retry::Session);
                            }
                        }
                        self.follow.set(true);
                        self.reset_jump(false);
                        self.connect_gateway(state, history.channel.id);
                        self.worker.showing(state.channel.as_deref());
                        let snapshot = state.unread_snapshot.take();
                        if state.direct.is_none()
                            && let Some(token) = state.token.clone()
                        {
                            state.unread_visit_pending = true;
                            match snapshot {
                                // Asked for beside the history.
                                Some((navigation, Some(unread)))
                                    if navigation == state.navigation =>
                                {
                                    state.unread_boundary = state
                                        .channel
                                        .as_deref()
                                        .and_then(|channel| unread.boundary(channel));
                                    state.unread_visit_pending = false;
                                }
                                // Still on its way: it lands through the visit fence.
                                Some((navigation, None)) if navigation == state.navigation => {}
                                _ => self.worker.send(Command::LoadUnread {
                                    epoch: state.epoch,
                                    revision: state.unread_revision,
                                    visit: Some(state.navigation),
                                    token,
                                }),
                            }
                        }
                        if state.joined() {
                            self.mark_seen(state);
                        }
                        self.clear_open_unread(state);
                        if let Some((navigation, channel, message, root)) = state.arrival.take()
                            && navigation == state.navigation
                            && state.channel.as_deref() == Some(&channel)
                        {
                            state.arrival_ready = Some((message, root));
                        }
                        if let Some((navigation, channel, root, focus)) = state.forward_focus.take()
                            && navigation == state.navigation
                            && state.channel.as_deref() == Some(&channel)
                        {
                            state.forward_thread = Some((root, focus));
                        }
                        if let Some(target) = report_focus
                            .or(visit_request.map(|request| request.target))
                            .filter(|target| state.channel.as_ref() == Some(&target.channel))
                        {
                            self.focus_report(state, &target);
                        }
                    }
                    None => {
                        state.channel = None;
                        state.channel_name.clear();
                        state.timeline = Timeline::default();
                        state.status.clear();
                    }
                }
                state.layout += 1;
            }
            Err(error) => {
                // A report that can't open shows why, not the inbox.
                if visit_request.is_some() {
                    state.feedback_open = false;
                }
                // The last conversation's messages don't stay under the new title.
                state.timeline = Timeline::default();
                state.markup.clear();
                state.status.clear();
                state.error = Some(error.message);
                state.retry = Some(Retry::Reload);
                state.layout += 1;
            }
        }
        if state.page.is_none() {
            state.page = Some(Page::Chat);
        }
    }

    /// Browse channels: the space's channels outside your sidebar, searched
    /// by name. Choosing one opens its preview with Join.
    fn open_browse(self: &Rc<Self>) {
        let popover = gtk::Popover::new();
        popover.add_css_class("browse");
        let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
        content.set_size_request(280, -1);
        let search: gtk::SearchEntry = named("GtkSearchEntry", "Search channels");
        search.set_placeholder_text(Some("Search channels"));
        content.append(&search);
        let list: gtk::ListBox = named("GtkListBox", "Channels to browse");
        list.add_css_class("channels");
        content.append(&list);
        let empty = label("", &["browse-empty"]);
        empty.set_xalign(0.0);
        empty.set_wrap(true);
        content.append(&empty);
        popover.set_child(Some(&content));
        let ids: Rc<RefCell<Vec<String>>> = Rc::default();
        let fill = {
            let (app, list, empty, ids) = (self.clone(), list.clone(), empty.clone(), ids.clone());
            move |query: &str| {
                let state = app.state.borrow();
                // People often type the name as shown, with its `#`.
                let query = query.trim().trim_start_matches('#').trim().to_lowercase();
                let channels = state
                    .detail
                    .as_ref()
                    .map_or(&[][..], |detail| &detail.channels);
                clear_list(&list);
                let mut found = Vec::new();
                for channel in channels.iter().filter(|channel| {
                    !channel.joined && channel.name.to_lowercase().contains(&query)
                }) {
                    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                    line.append(&app.images.icon_image(
                        if channel.private {
                            Icon::Lock
                        } else {
                            Icon::Hash
                        },
                        "#b9bcbe",
                        14,
                    ));
                    let name = label(&channel.name, &[]);
                    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    line.append(&name);
                    list.append(&line);
                    found.push(channel.id.clone());
                }
                let message = if !found.is_empty() {
                    ""
                } else if !query.is_empty() {
                    "No channels match your search."
                } else if !channels.is_empty() {
                    "You’ve joined every channel in this space."
                } else {
                    "This space has no channels yet."
                };
                empty.set_label(message);
                empty.set_visible(!message.is_empty());
                list.set_visible(!found.is_empty());
                *ids.borrow_mut() = found;
            }
        };
        fill("");
        search.connect_search_changed(move |entry| fill(&entry.text()));
        let (app, popover_ref) = (self.clone(), popover.downgrade());
        list.connect_row_activated(move |_, row| {
            let id = usize::try_from(row.index())
                .ok()
                .and_then(|index| ids.borrow().get(index).cloned());
            if let Some(popover) = popover_ref.upgrade() {
                popover.popdown();
            }
            if let Some(id) = id {
                let app = app.clone();
                glib::idle_add_local_once(move || {
                    {
                        let mut state = app.state.borrow_mut();
                        let space = state.space.clone();
                        app.navigate(&mut state, space, Some(id));
                    }
                    app.render();
                });
            }
        });
        // Enter opens the first match.
        let list_ref = list.downgrade();
        search.connect_activate(move |_| {
            if let Some(row) = list_ref.upgrade().and_then(|list| list.row_at_index(0)) {
                row.emit_activate();
            }
        });
        let popover_ref = popover.downgrade();
        search.connect_stop_search(move |_| {
            if let Some(popover) = popover_ref.upgrade() {
                popover.popdown();
            }
        });
        popup(&popover, self.ui.space_header.upcast_ref());
        search.grab_focus();
    }

    /// A composer's link preview, the link its shown card is for, and the
    /// composer itself: the thread's reply composer or the main one.
    fn link_preview_of(
        &self,
        thread: bool,
    ) -> (
        &RefCell<caper_client::embeds::ComposerPreview>,
        &RefCell<Option<String>>,
        &crate::ui::Composer,
    ) {
        if thread {
            (
                &self.thread_link_preview,
                &self.shown_thread_preview,
                &self.ui.thread_composer,
            )
        } else {
            (&self.link_preview, &self.shown_preview, &self.ui.composer)
        }
    }

    /// Tracks a draft's first link (the main composer's, or the thread
    /// reply's): asks for its card once the link settles, then shows it
    /// above the composer's text.
    fn update_link_preview(self: &Rc<Self>, thread: bool) {
        let (link_preview, _, composer) = self.link_preview_of(thread);
        let draft = composer.text();
        let token = self.state.borrow().token.clone();
        let (url, wait) = link_preview
            .borrow_mut()
            .due(&draft, token.is_some(), Instant::now());
        if let (Some(url), Some(token)) = (url, token) {
            let api = self.api.clone();
            let (sender, receiver) = async_channel::bounded(1);
            std::thread::spawn(move || {
                let embed = api.embed_preview(&token, &url);
                let _ = sender.send_blocking((url, embed));
            });
            let weak = Rc::downgrade(self);
            glib::spawn_future_local(async move {
                if let (Ok((url, embed)), Some(app)) = (receiver.recv().await, weak.upgrade()) {
                    app.link_preview_of(thread)
                        .0
                        .borrow_mut()
                        .answer(url, embed);
                    app.render_link_preview(thread);
                }
            });
        } else if let Some(wait) = wait {
            let weak = Rc::downgrade(self);
            glib::timeout_add_local_once(wait, move || {
                if let Some(app) = weak.upgrade() {
                    app.update_link_preview(thread);
                }
            });
        }
        self.render_link_preview(thread);
    }

    fn render_link_preview(self: &Rc<Self>, thread: bool) {
        let (link_preview, shown_preview, composer) = self.link_preview_of(thread);
        let preview = &composer.preview;
        let card = link_preview.borrow().card().cloned();
        let url = card.as_ref().map(|card| card.url.clone());
        if *shown_preview.borrow() == url {
            return;
        }
        *shown_preview.borrow_mut() = url;
        clear(preview);
        preview.set_visible(card.is_some());
        let Some(card) = card else {
            return;
        };
        let remove: gtk::Button = named("GtkButton", "Remove link preview");
        remove.set_child(Some(&self.images.icon_image(Icon::Close, "#b9bcbe", 14)));
        remove.set_tooltip_text(Some("Remove link preview"));
        remove.add_css_class("flat");
        remove.set_valign(gtk::Align::Start);
        let weak = Rc::downgrade(self);
        remove.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.link_preview_of(thread).0.borrow_mut().remove();
                // The button goes with the card it belongs to.
                glib::idle_add_local_once(move || app.render_link_preview(thread));
            }
        });
        preview.append(&crate::content::composer_card(&self.images, &card, &remove));
    }

    /// The desktop's empty conversation and empty channel stages.
    fn render_empty(&self, state: &State) {
        let ui = &self.ui;
        // "Loading…" until the conversation arrives; then "Connecting…" or "Live".
        let settled = state.status != "Loading…" && state.error.is_none();
        let (title, note, stage) = if state.channel.is_none() {
            if !settled || state.space.is_some() && state.detail.is_none() {
                (String::new(), String::new(), false)
            } else if state.space.is_none() {
                (
                    "Select a direct message".to_owned(),
                    "Open a conversation from Direct messages.".to_owned(),
                    true,
                )
            } else if state
                .detail
                .as_ref()
                .is_some_and(|detail| detail.has_no_channels())
            {
                // Nothing to browse: point people at whoever can add channels (web).
                let note = if state.can(permissions::MANAGE_CHANNELS) {
                    "Create a channel to start a conversation.".to_owned()
                } else {
                    let owner = state.space_owner().map(|owner| owner.display_name.as_str());
                    format!("Ask {} to create one.", owner.unwrap_or("the space owner"))
                };
                ("No channels yet".to_owned(), note, true)
            } else {
                let note = if state.can(permissions::MANAGE_CHANNELS) {
                    "Create a channel to start a conversation."
                } else {
                    "Browse public channels or accept a private invitation."
                };
                ("No joined channels".to_owned(), note.to_owned(), true)
            }
        } else if settled
            && state.pending.is_none()
            && !state
                .timeline
                .messages()
                .any(|message| message.is_channel_message())
        {
            let direct = state
                .direct
                .as_ref()
                .and_then(|id| state.directs.iter().find(|direct| &direct.id == id));
            let me = state.account.as_ref().map(|account| account.id.as_str());
            match direct {
                Some(direct) if me.is_some_and(|me| direct.is_with(me)) => (
                    String::new(),
                    "You can message yourself here to keep notes, reminders, and ideas.".to_owned(),
                    false,
                ),
                Some(direct) => ("No messages yet.".to_owned(), direct.empty_note(), false),
                None if state.direct.is_some() => (
                    "No messages yet.".to_owned(),
                    "Only you and this person can read this conversation.".to_owned(),
                    false,
                ),
                None => (
                    "No messages yet.".to_owned(),
                    format!("Start the conversation in #{}.", state.channel_name),
                    false,
                ),
            }
        } else {
            (String::new(), String::new(), false)
        };
        let empty_visible = !title.is_empty() || !note.is_empty();
        ui.empty.set_visible(empty_visible);
        ui.empty_caper.set_visible(empty_visible);
        ui.empty_title.set_label(&title);
        ui.empty_title.set_visible(!title.is_empty());
        ui.empty_note.set_label(&note);
        ui.empty_icon.set_visible(false);
        if stage {
            ui.empty.add_css_class("stage");
        } else {
            ui.empty.remove_css_class("stage");
        }
        let create = stage && state.space.is_some() && state.can(permissions::MANAGE_CHANNELS);
        ui.empty_action.set_visible(create);
        ui.empty_action.set_sensitive(state.can_create_channel());
        ui.empty_action
            .set_tooltip_text(Some(&state.create_channel_tooltip()));
        let owner = state
            .detail
            .as_ref()
            .filter(|detail| stage && !create && detail.has_no_channels())
            .and_then(|_| state.space_owner());
        ui.empty_message.set_visible(owner.is_some());
        if let Some(owner) = owner {
            ui.empty_message_label
                .set_label(&format!("Message {}", owner.display_name));
        }
        let invite = empty_visible
            && !stage
            && state.direct.is_none()
            && state.detail.as_ref().is_some_and(|detail| {
                !detail.space.demo
                    && detail.member_count.unwrap_or(detail.members.len() as i64) <= 1
            })
            && state.can(permissions::CREATE_INVITES);
        ui.empty_invite.set_visible(invite);
    }

    /// The empty stage's Message button: opens your DM with the space's
    /// owner, or creates it. A loaded DM opens as it is, so a pending
    /// request is previewed rather than accepted.
    fn message_space_owner(self: &Rc<Self>) {
        let mut state = self.state.borrow_mut();
        let Some(owner) = state.space_owner().cloned() else {
            return;
        };
        let existing = state
            .directs
            .iter()
            .find(|direct| {
                direct.group.is_none()
                    && direct.peer.as_ref().is_some_and(|peer| peer.id == owner.id)
            })
            .map(|direct| direct.id.clone());
        if let Some(id) = existing {
            drop(state);
            return self.open_direct(id);
        }
        let Some(token) = state.token.clone() else {
            return;
        };
        if state.direct_opening {
            return;
        }
        state.direct_opening = true;
        self.worker.send(Command::CreateDirect {
            generation: state.epoch,
            navigation: state.navigation,
            token,
            username: owner.username,
        });
    }

    pub(super) fn squish_reporter(self: &Rc<Self>) -> Rc<dyn Fn(u32, u32)> {
        let weak = Rc::downgrade(self);
        Rc::new(move |squishes, flings| {
            if squishes == 0 && flings == 0 {
                return;
            }
            let Some(app) = weak.upgrade() else { return };
            let token = app.state.borrow().token.clone();
            let api = app.api.clone();
            std::thread::spawn(move || {
                api.report_squishes(token.as_deref(), squishes, flings, "linux");
            });
        })
    }

    /// The error banner's button.
    fn retry(self: &Rc<Self>) {
        {
            let mut state = self.state.borrow_mut();
            let Some(retry) = state.retry.take() else {
                return;
            };
            state.error = None;
            match retry {
                Retry::Reload => self.reload(&mut state),
                Retry::Older => {}
                Retry::Session => {
                    let name = state
                        .account
                        .as_ref()
                        .and_then(|account| account.display_name.clone())
                        .filter(|name| !name.trim().is_empty())
                        .unwrap_or_else(|| "Guest".into());
                    state.session_error = None;
                    self.worker.send(Command::CreateSession {
                        generation: state.generation,
                        token: state.token.clone(),
                        name,
                    });
                }
            }
            if retry == Retry::Older {
                drop(state);
                self.load_older();
            }
        }
        self.render();
    }

    /// The open conversation shows no unread badge while you read it.
    fn clear_open_unread(&self, state: &mut State) {
        // What you read here no longer counts as new when you come back,
        // unless you marked it unread.
        if state.marked_here() {
            return;
        }
        if let Some(channel) = &state.channel
            && let Some((read, last)) = state.reads.get_mut(channel)
        {
            *read = (*read).max(*last);
        }
        if let (Some(space), Some(channel)) = (&state.space, &state.channel)
            && state.direct.is_none()
            && let Some(entry) = state
                .unread
                .get_mut(space)
                .and_then(|channels| channels.get_mut(channel))
            && *entry != (0, 0)
        {
            *entry = (0, 0);
            state.layout += 1;
        }
    }

    fn gateway(&self, state: &mut State, event: GatewayEvent) {
        let selected = state.channel.clone();
        let fresh = |generation: u64, channel: &str| {
            current(
                generation,
                state.generation,
                Some(channel),
                selected.as_deref(),
            )
        };
        let applied = match event {
            GatewayEvent::Status {
                generation,
                channel,
                online,
                detail,
            } if fresh(generation, &channel) => {
                state.status = if online { "Live".into() } else { detail };
                if !online {
                    state.typers.clear();
                }
                // Back online: an unconfirmed send goes again unchanged.
                if online
                    && let Some(chat_token) =
                        state.session.as_ref().map(|session| session.token.clone())
                    && let Some(pending) =
                        state.pending.as_mut().filter(|pending| pending.unconfirmed)
                {
                    pending.unconfirmed = false;
                    pending.retry_scheduled = false;
                    self.worker.send(pending.outgoing.command(
                        state.generation,
                        state.token.clone(),
                        chat_token,
                    ));
                    state.send_error = None;
                }
                Ok(Apply::Applied)
            }
            GatewayEvent::Message {
                generation,
                channel,
                message,
            } if fresh(generation, &channel) => {
                let mine = state.session.as_ref().map(|session| &session.author.id);
                if state.pending.as_ref().is_some_and(|pending| {
                    pending.client_id == message.client_message_id
                        && Some(&message.author.id) == mine
                }) {
                    // Best effort, once KLIPY's GIF is really sent.
                    if let Some(share) = state.pending.take().and_then(|pending| pending.share) {
                        share.send();
                    }
                    state.send_error = None;
                    // A reply can answer a report.
                    self.sent_in_visit(state);
                    // Flush any queued text/file send or voice message waiting behind this send.
                    self.send_next_queued(state);
                    self.send_voice_messages(state);
                }
                // Their message ends their typing.
                state.typers.remove(&message.author.id);
                // Others' messages count toward Jump to latest; blocked authors don't.
                let remote = state
                    .session
                    .as_ref()
                    .is_some_and(|session| session.author.id != message.author.id)
                    && !state.blocked(&message.author.id)
                    && state.open_request().is_none();
                if message.thread_root_id.is_some() {
                    state.thread_unread_dirty = true;
                }
                let lands = (
                    message.is_channel_message(),
                    message.thread_root_id.is_some()
                        && message.thread_root_id.as_deref()
                            == state.thread.as_ref().map(|thread| thread.root.as_str()),
                );
                let applied = state.timeline.apply(*message);
                if matches!(applied, Ok(Apply::Applied)) {
                    if remote {
                        // Counted by Jump to latest while it shows; a
                        // detached window never shows it.
                        if lands.0 && !state.has_newer {
                            self.jump_arrived(false);
                        }
                        if lands.1 {
                            self.jump_arrived(true);
                        }
                    }
                    if self.follow.get() {
                        self.mark_seen(state);
                    }
                }
                applied
            }
            GatewayEvent::Reactions {
                generation,
                channel,
                update,
            } if fresh(generation, &channel) => state.timeline.apply_reactions(update),
            GatewayEvent::Attachments {
                generation,
                channel,
                update,
            } if fresh(generation, &channel) => state.timeline.apply_attachments(update),
            GatewayEvent::AttachmentProgress {
                generation,
                channel,
                attachment,
                percent,
            } if fresh(generation, &channel) => {
                if state
                    .timeline
                    .apply_attachment_progress(&attachment, percent)
                    .is_some()
                {
                    Ok(Apply::Applied)
                } else {
                    Ok(Apply::Duplicate)
                }
            }
            GatewayEvent::Call {
                generation,
                channel,
                update,
            } if fresh(generation, &channel) => state.timeline.apply_call(update),
            GatewayEvent::Embeds {
                generation,
                channel,
                update,
            } if fresh(generation, &channel) => {
                state.timeline.apply_embeds(*update);
                Ok(Apply::Applied)
            }
            GatewayEvent::Pin {
                generation,
                channel,
                update,
            } if fresh(generation, &channel) => state.timeline.apply_pin(*update),
            GatewayEvent::Forward {
                generation,
                channel,
                update,
            } if fresh(generation, &channel) => state.timeline.apply_forward(*update),
            GatewayEvent::Edit {
                generation,
                channel,
                update,
            } if fresh(generation, &channel) => state.timeline.apply_edit(*update),
            GatewayEvent::Typing {
                generation,
                channel,
                author,
                typing,
                revision,
                status,
            } if fresh(generation, &channel) => {
                let revision = revision.parse::<u64>().unwrap_or(0);
                let me = state
                    .session
                    .as_ref()
                    .map(|session| session.author.id.as_str());
                if Some(author.id.as_str()) != me
                    && !state.blocked(&author.id)
                    && state
                        .typers
                        .get(&author.id)
                        .is_none_or(|typer| revision > typer.revision)
                    && (state.typers.contains_key(&author.id) || state.typers.len() < 64)
                {
                    if typing {
                        state.typers.insert(
                            author.id.clone(),
                            Typer {
                                name: author.name,
                                status,
                                revision,
                                expires: Instant::now() + TYPING_SHOWN,
                            },
                        );
                    } else {
                        state.typers.remove(&author.id);
                    }
                }
                Ok(Apply::Duplicate)
            }
            GatewayEvent::Presence {
                generation,
                space,
                members,
            } if generation == state.generation && state.space.as_deref() == Some(&space) => {
                let next: HashMap<String, String> = members
                    .into_iter()
                    .map(|presence| (presence.user_id, presence.status))
                    .collect();
                if state.presence != next {
                    state.presence = next;
                    state.members_revision = state.members_revision.wrapping_add(1);
                }
                Ok(Apply::Duplicate)
            }
            GatewayEvent::ExtraPresence {
                generation,
                space,
                members,
            } if generation == state.generation => {
                if let Some(pages) = state.member_pages.as_mut().filter(|p| p.space == space) {
                    pages.presence(members);
                    state.members_revision = state.members_revision.wrapping_add(1);
                }
                Ok(Apply::Duplicate)
            }
            GatewayEvent::Resync {
                generation,
                channel,
            } if fresh(generation, &channel) => Ok(Apply::Resync),
            GatewayEvent::AccessDenied {
                generation,
                channel,
                detail,
            } if fresh(generation, &channel) => {
                state.session = None;
                state.session_error = Some(detail);
                Ok(Apply::Applied)
            }
            _ => Ok(Apply::Duplicate),
        };
        if matches!(applied, Ok(Apply::Resync) | Err(_)) {
            self.reload(state);
        }
    }

    // ---------------------------------------------------------------------
    // Rendering: each part updates only when its content changed.

    fn render(self: &Rc<Self>) {
        let draft = self
            .state
            .try_borrow_mut()
            .ok()
            .and_then(|mut state| state.restore_draft.take());
        if let Some(draft) = draft {
            self.restoring.set(true);
            self.ui.composer.view.buffer().set_text(&draft);
            self.restoring.set(false);
        }
        // However the thread that hid the member list closed, the list
        // comes back, or in a narrow window comes back with the width.
        if self.thread_hid_members.get() && self.state.borrow().thread.is_none() {
            self.thread_hid_members.set(false);
            if self.narrow.get() {
                self.wide_members.set(true);
            } else if !self.ui.members_toggle.is_active() {
                // Toggling renders again.
                self.ui.members_toggle.set_active(true);
                return;
            }
        }
        self.run_rail_action();
        self.render_rows();
        self.sync_unread_banner();
        self.render_voice();
        self.render_layout();
        self.render_files();
        self.render_members();
        self.render_typing();
        self.render_reactors();
        self.render_history();
        self.render_recording();
        // The sidebar's unread count follows each unread poll, not only an open inbox.
        self.render_inbox();
        let ui = &self.ui;
        let mut state = self.state.borrow_mut();
        let first_space = state.page() == Page::Chat && state.needs_first_space();
        let page = match state.page() {
            Page::Loading => "loading",
            Page::SignIn => "signin",
            Page::Chat if first_space => "first-space",
            Page::Chat => "chat",
        };
        let step = if state.challenge.is_some() {
            "code"
        } else {
            "email"
        };
        // As desktop: arriving at a step puts the caret in its field.
        let arrived = page == "signin"
            && (ui.pages.visible_child_name().as_deref() != Some(page)
                || ui.steps.visible_child_name().as_deref() != Some(step));
        ui.pages.set_visible_child_name(page);
        if first_space {
            self.render_first_space(&state);
        }
        if page == "signin" {
            ui.steps.set_visible_child_name(step);
            if arrived {
                if state.challenge.is_some() {
                    ui.code.grab_focus();
                } else {
                    ui.email.grab_focus();
                }
            }
            ui.code_hint.set_label(&format!(
                "We sent a 6-character code to {}. It expires in 10 minutes.",
                state.email
            ));
            ui.signin_actions
                .set_visible_child_name(if state.challenge.is_some() {
                    "code"
                } else {
                    "email"
                });
            // As desktop: each action waits for something it can send.
            ui.email_button.set(
                "Email me a code",
                state.busy.then_some("Sending…"),
                !state.busy && ui.email.text().contains('@'),
            );
            let exhausted = state.attempts_remaining == Some(0);
            ui.code.set_sensitive(!exhausted);
            // `render_resend` shows or hides the button while resends wait.
            if exhausted {
                ui.code_button.set(
                    "Email me a new code",
                    state.busy.then_some("Sending…"),
                    !state.busy,
                );
            } else {
                let mut code = ui.code.text().to_string();
                caper_client::sign_in::clean_sign_in_code(&mut code);
                ui.code_button.set(
                    "Continue",
                    (state.busy && !state.resending).then_some("Checking…"),
                    !state.busy && code.len() == 6,
                );
            }
            ui.last_attempt
                .set_visible(state.challenge.is_some() && state.attempts_remaining == Some(1));
            self.render_resend(&state);
            let error = state.error.as_deref().unwrap_or_default();
            ui.signin_error.set_label(error);
            ui.signin_error.set_visible(!error.is_empty());
            // Outdated or awaiting a new result: dimmed in place.
            ui.signin_error
                .set_opacity(if state.signin_error_stale || state.busy {
                    0.55
                } else {
                    1.0
                });
            // Desktop shows one of the two: the error, else the status.
            let status = state
                .signin_status
                .filter(|_| error.is_empty() && state.challenge.is_some())
                .unwrap_or_default();
            ui.signin_status.set_label(status);
            ui.signin_status.set_visible(!status.is_empty());
        }
        let error = state.error.as_deref().unwrap_or_default();
        // A missing session shows in the banner when nothing else does. A
        // preview has none by design: its Join bar says so.
        let session = (error.is_empty() && state.retry == Some(Retry::Session) && state.joined())
            .then(|| state.session_error.clone())
            .flatten()
            .unwrap_or_default();
        let shown = if error.is_empty() { &session } else { error };
        ui.error.set_label(shown);
        ui.error.set_visible(!shown.is_empty());
        let retry = state.retry.filter(|_| !shown.is_empty());
        ui.error_retry.set_visible(retry.is_some());
        ui.error_retry.set_label(match retry {
            Some(Retry::Reload) => "Try again",
            Some(Retry::Session) => "Reconnect",
            _ => "Retry",
        });

        // A visit is titled "#plans · Studio", or "Alice & Bob" for a DM.
        let visit = state.visiting();
        let direct = state.direct.is_some() && visit.is_none_or(|visit| visit.direct);
        let person = state
            .direct
            .as_ref()
            .filter(|_| visit.is_none())
            .and_then(|id| state.directs.iter().find(|item| &item.id == id));
        let me = state.account.as_ref().map(|account| account.id.as_str());
        let group = person.and_then(|direct| direct.group.as_ref());
        match (person, group) {
            (_, Some(group)) => ui.channel_group.set(&self.images, group, me),
            (Some(person), None) => ui.channel_avatar.set(&self.images, &peer_avatar(person)),
            _ => {}
        }
        ui.channel_avatar
            .root
            .set_visible(person.is_some() && group.is_none());
        ui.channel_group.root.set_visible(group.is_some());
        ui.group_settings.set_visible(group.is_some());
        let header_title = if let Some(visit) = visit {
            visit.title.clone()
        } else if state.channel_name.is_empty() {
            String::new()
        } else if direct {
            state.channel_name.clone()
        } else {
            format!("# {}", state.channel_name)
        };
        let dm_menu = state.dm_header_has_menu();
        ui.channel_title.set_label(&header_title);
        ui.channel_title.set_visible(!dm_menu);
        ui.channel_title_menu_label.set_label(&header_title);
        ui.channel_title_button.set_visible(dm_menu);
        let search_hint = if direct {
            "Search direct messages".to_string()
        } else if let Some(space) = state
            .detail
            .as_ref()
            .map(|d| d.space.name.trim())
            .filter(|n| !n.is_empty())
        {
            format!("Search {space}")
        } else {
            "Search".to_string()
        };
        ui.search_placeholder.set_label(&search_hint);
        // As desktop: a live connection says nothing; only its absence shows.
        ui.status.set_label(if state.status == "Live" {
            ""
        } else {
            &state.status
        });
        // DMs are named after the other person, without a channel `#`.
        let destination = if direct {
            state.channel_name.clone()
        } else {
            format!("#{}", state.channel_name)
        };
        if self.thread_broadcast_dest.borrow().as_deref() != Some(destination.as_str()) {
            if let Some(label) = ui
                .thread_composer
                .broadcast
                .child()
                .and_downcast::<gtk::Label>()
            {
                label.set_markup(&format!(
                    "Also send to <b>{}</b>",
                    glib::markup_escape_text(&destination)
                ));
            }
            *self.thread_broadcast_dest.borrow_mut() = Some(destination.clone());
        }
        let narrow = self.is_narrow();
        ui.thread_close.set_visible(!narrow);
        if let Some(following) = state
            .thread
            .as_ref()
            .filter(|_| state.account.is_some())
            .and_then(Thread::is_following)
        {
            let saving = state
                .thread
                .as_ref()
                .is_some_and(|thread| thread.subscription_saving);
            let theme = crate::settings::active_theme();
            let icon = if following { Icon::Bell } else { Icon::BellOff };
            let want_texture = self.images.icon(icon, &theme.text.muted);
            let same_icon = ui
                .thread_sub
                .child()
                .and_downcast::<gtk::Image>()
                .is_some_and(|image| {
                    image.paintable().as_ref()
                        == want_texture
                            .as_ref()
                            .map(|t| t.upcast_ref::<gdk::Paintable>())
                });
            if !same_icon {
                ui.thread_sub
                    .set_child(Some(&self.images.icon_image(icon, &theme.text.muted, 18)));
            }
            let label = if following {
                "Mute thread"
            } else {
                "Follow thread"
            };
            if ui.thread_sub.tooltip_text().as_deref() != Some(label) {
                ui.thread_sub.set_tooltip_text(Some(label));
            }
            ui.thread_sub.set_visible(true);
            ui.thread_sub.set_sensitive(!saving);
        } else {
            ui.thread_sub.set_visible(false);
        }
        ui.thread_back[0].set_visible(narrow && !direct);
        ui.thread_back[1].set_visible(narrow && direct);
        ui.thread_place.set_label(&format!(
            "{} {destination}",
            if direct { "with" } else { "in" }
        ));
        self.render_empty(&state);
        self.render_context_bar(&state);
        self.render_gifs(&state);
        self.place_thread_mic();
        let joined = state.joined();
        // Without Send messages a muted line replaces the composer.
        let send_denied =
            joined && state.channel.is_some() && !state.can_here(permissions::SEND_MESSAGES);
        let denied_line = permissions::send_denied(
            state
                .account
                .as_ref()
                .is_some_and(|account| account.review_account),
        );
        let can_send = state.session.is_some() && !send_denied;
        let replaced = self.render_request_bar(&state);
        ui.composer
            .root
            .set_visible(joined && !send_denied && state.channel.is_some());
        ui.composer.view.set_sensitive(can_send);
        self.render_scheduled(&state, joined && can_send && state.channel.is_some());
        let attach = Self::can_attach(&state);
        ui.composer.attach.set_sensitive(attach);
        ui.thread_composer.attach.set_sensitive(attach);
        let attach_allowed = state.can_here(permissions::ATTACH_FILES);
        ui.composer.attach.set_visible(attach_allowed);
        ui.thread_composer.attach.set_visible(attach_allowed);
        let why = if attach {
            "Attach files"
        } else if !state.can_here(permissions::ATTACH_FILES) {
            "You don’t have permission to attach files in this channel."
        } else if state.token.is_some() && state.uploads_checked && state.uploads.is_none()
            || !state.joined()
        {
            "File uploads are unavailable"
        } else {
            "Checking file uploads…"
        };
        if ui.composer.attach.tooltip_text().as_deref() != Some(why) {
            ui.composer.attach.set_tooltip_text(Some(why));
        }
        if ui.thread_composer.attach.tooltip_text().as_deref() != Some(why) {
            ui.thread_composer.attach.set_tooltip_text(Some(why));
        }
        ui.join_bar.set_visible(
            (!joined || send_denied)
                && !replaced
                && state.channel.is_some()
                && state.page() == Page::Chat,
        );
        ui.join.set_visible(!joined);
        ui.join_label.set_label(&if joined {
            denied_line.to_owned()
        } else {
            format!(
                "You’re previewing #{}. Join to send messages and react.",
                state.channel_name
            )
        });
        ui.join.set_sensitive(!state.joining);
        ui.join.set_label(if state.joining {
            "Joining…"
        } else {
            "Join channel"
        });
        let prompt = match &state.session_error {
            Some(error) => error.clone(),
            None if direct => format!("Message {}", state.channel_name),
            None => format!("Message #{}", state.channel_name),
        };
        ui.composer.placeholder.set_label(&prompt);
        match &state.compose {
            Some(Compose::Reply { quote, .. }) => {
                *self.edit_gif_chip.borrow_mut() = None;
                ui.compose_arrow.set_visible(true);
                if quote.is_join() {
                    let tail = if quote.text.is_empty() {
                        "joined the space."
                    } else {
                        quote.text.as_str()
                    };
                    ui.compose_label.set_markup(&format!(
                        "<b>{}</b> {}",
                        glib::markup_escape_text(&quote.author.name),
                        glib::markup_escape_text(tail),
                    ));
                    ui.compose_excerpt.set_visible(false);
                } else {
                    ui.compose_label.set_markup(&format!(
                        "Replying to <b>{}</b>",
                        glib::markup_escape_text(&quote.author.name)
                    ));
                    ui.compose_excerpt.set_markup(&reply_excerpt(quote));
                    ui.compose_excerpt.set_visible(true);
                }
                self.render_reply_shelf(0, &ui.compose_shelf, quote, &ui.window);
                ui.compose_bar.set_visible(true);
            }
            Some(Compose::Edit { original, gif, .. }) => {
                ui.compose_arrow.set_visible(false);
                ui.compose_label
                    .set_markup("<b>Editing message</b> · Previous versions remain visible");
                if let Some(quote) = original.reply_to.as_ref() {
                    let excerpt = reply_excerpt(quote);
                    ui.compose_excerpt.set_markup(&format!(
                        "Replying to <b>{}</b> · {}",
                        glib::markup_escape_text(&quote.author.name),
                        excerpt,
                    ));
                    ui.compose_excerpt.set_visible(true);
                } else {
                    ui.compose_excerpt.set_visible(false);
                }
                self.reply_shelves.borrow_mut()[0] = None;
                let next_title = gif.as_ref().map(|gif| {
                    let kind_label = if gif.kind == caper_client::klipy::Kind::Sticker {
                        "Sticker"
                    } else {
                        "GIF"
                    };
                    if gif.title.trim().is_empty() {
                        kind_label.to_owned()
                    } else {
                        format!("{kind_label}: {}", gif.title.trim())
                    }
                });
                if *self.edit_gif_chip.borrow() != next_title
                    || (next_title.is_some() && ui.compose_shelf.first_child().is_none())
                {
                    while let Some(child) = ui.compose_shelf.first_child() {
                        ui.compose_shelf.remove(&child);
                    }
                    if let Some(title) = &next_title {
                        let chip = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                        chip.add_css_class("reply-file-chip");
                        let name = gtk::Label::new(Some(title));
                        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
                        name.set_max_width_chars(32);
                        let remove = gtk::Button::with_label("×");
                        remove.set_tooltip_text(Some("Remove GIF"));
                        remove.add_css_class("flat");
                        let app = self.clone();
                        remove.connect_clicked(move |_| {
                            if let Some(Compose::Edit { gif, gif_share, .. }) =
                                &mut app.state.borrow_mut().compose
                            {
                                *gif = None;
                                *gif_share = None;
                            }
                            app.render();
                        });
                        chip.append(&name);
                        chip.append(&remove);
                        ui.compose_shelf.append(&chip);
                    }
                    *self.edit_gif_chip.borrow_mut() = next_title.clone();
                }
                ui.compose_shelf.set_visible(next_title.is_some());
                ui.compose_bar.set_visible(true);
            }
            None => {
                self.reply_shelves.borrow_mut()[0] = None;
                *self.edit_gif_chip.borrow_mut() = None;
                ui.compose_shelf.set_visible(false);
                ui.compose_bar.set_visible(false);
            }
        }
        ui.compose_reload.set_visible(
            state.edit_failed
                && state.send_error.is_some()
                && matches!(state.compose, Some(Compose::Edit { .. })),
        );
        // The feedback inbox takes the conversation's place, and its panes.
        let thread_open = state.thread.is_some() && !state.feedback_open;
        ui.thread_panel.set_visible(thread_open);
        ui.members_panel.set_visible(
            !state.feedback_open && ui.members_toggle.is_active() && ui.members_toggle.is_visible(),
        );
        ui.thread_composer.view.set_sensitive(can_send && joined);
        if let Some(send) = &ui.thread_composer.send {
            send.set_sensitive(can_send && joined);
        }
        ui.thread_composer
            .set_unconfirmed(state.pending.as_ref().is_some_and(|pending| {
                pending.unconfirmed
                    && pending.thread.is_some()
                    && pending.thread.as_ref() == state.thread.as_ref().map(|thread| &thread.root)
            }));
        // A box that takes no reply says why, as web: a previewed channel
        // must be joined, a DM request or block takes none.
        ui.thread_composer.placeholder.set_label(if !joined {
            if state.direct.is_some() {
                "You can\u{2019}t reply in this conversation."
            } else {
                "Join the channel to reply."
            }
        } else if send_denied {
            denied_line
        } else {
            "Reply to thread…"
        });
        match state
            .thread
            .as_ref()
            .and_then(|thread| thread.reply.as_ref())
        {
            Some(quote) => {
                ui.thread_reply_arrow.set_visible(true);
                if quote.is_join() {
                    let tail = if quote.text.is_empty() {
                        "joined the space."
                    } else {
                        quote.text.as_str()
                    };
                    ui.thread_reply_label.set_markup(&format!(
                        "<b>{}</b> {}",
                        glib::markup_escape_text(&quote.author.name),
                        glib::markup_escape_text(tail),
                    ));
                    ui.thread_reply_excerpt.set_visible(false);
                } else {
                    ui.thread_reply_label.set_markup(&format!(
                        "Replying to <b>{}</b>",
                        glib::markup_escape_text(&quote.author.name)
                    ));
                    ui.thread_reply_excerpt.set_markup(&reply_excerpt(quote));
                    ui.thread_reply_excerpt.set_visible(true);
                }
                self.render_reply_shelf(1, &ui.thread_reply_shelf, quote, &ui.window);
                ui.thread_reply_bar.set_visible(true);
            }
            None => {
                self.reply_shelves.borrow_mut()[1] = None;
                ui.thread_reply_shelf.set_visible(false);
                ui.thread_reply_bar.set_visible(false);
            }
        }
        let send_error = state.send_error.as_deref().unwrap_or_default();
        let in_thread = state
            .pending
            .as_ref()
            .is_some_and(|pending| pending.thread.is_some());
        ui.composer_error.set_label(send_error);
        ui.composer_error.set_visible(!send_error.is_empty());
        ui.thread_error.set_label(send_error);
        ui.thread_error
            .set_visible(!send_error.is_empty() && thread_open && in_thread);
        let returned = state.returned_draft.take();
        let shown = (state.channel.is_some() || state.feedback_open, thread_open);
        self.render_feedback(&state);
        drop(state);
        if let Some((draft, thread)) = returned {
            let buffer = if thread {
                ui.thread_composer.view.buffer()
            } else {
                ui.composer.view.buffer()
            };
            if buffer.char_count() == 0 {
                buffer.set_text(&draft);
            }
        }
        self.render_narrow(shown);
    }

    /// "Resend code" and its countdown, or, once no resends remain, the
    /// spam-folder hint until the server allows another code; then the
    /// new-code actions return and the server decides.
    fn render_resend(self: &Rc<Self>, state: &State) {
        let ui = &self.ui;
        let exhausted = state.attempts_remaining == Some(0);
        let elapsed = state.code_sent_at.map(|sent| sent.elapsed());
        let limited = elapsed.and_then(|elapsed| {
            limit_wait(state.resends_remaining, state.resend_cooldown, elapsed)
        });
        ui.code_button
            .button
            .set_visible(!exhausted || limited.is_none());
        ui.resend.set_visible(!exhausted && limited.is_none());
        ui.spam_hint.set_visible(limited.is_some());
        let next = if let Some(wait) = limited {
            let (hint, next) = limit_hint(wait);
            ui.spam_hint.set_label(&hint);
            Some(next)
        } else if let Some(wait) =
            elapsed.and_then(|elapsed| resend_wait_for(state.resend_cooldown, elapsed))
        {
            let (label, next) = resend_countdown(wait);
            ui.resend.set_label(&label);
            ui.resend.set_sensitive(false);
            Some(next)
        } else {
            ui.resend.set_label("Resend code");
            ui.resend.set_sensitive(!state.busy);
            None
        };
        if let Some(next) = next
            && state.challenge.is_some()
            && !self.countdown.replace(true)
        {
            let app = Rc::downgrade(self);
            glib::timeout_add_local_once(next, move || {
                if let Some(app) = app.upgrade() {
                    app.countdown.set(false);
                    let state = app.state.borrow();
                    app.render_resend(&state);
                }
            });
        }
    }

    /// The row under the conversation (`caper_client::typing_status`): a
    /// lone typist's status emoji, bouncing in turn (style.css's
    /// `.typing-emojis`), then the words.
    fn render_typing(&self) {
        let state = self.state.borrow();
        let mut typists: Vec<_> = state
            .typers
            .values()
            .map(|typer| (typer.name.as_str(), typer.status.as_ref()))
            .collect();
        typists.sort_unstable_by_key(|(name, _)| *name);
        let shown = caper_client::typing_status::indicator(&typists);
        let emojis = &self.ui.typing_emojis;
        if *self.typing_emojis_shown.borrow() != shown.emojis {
            while let Some(child) = emojis.first_child() {
                emojis.remove(&child);
            }
            for emoji in &shown.emojis {
                match caper_client::emoji::find(emoji) {
                    Some(entry) => emojis.append(&self.images.emoji_image(entry, 14)),
                    None => emojis.append(&label(emoji, &[])),
                }
            }
            emojis.set_visible(!shown.emojis.is_empty());
            *self.typing_emojis_shown.borrow_mut() = shown.emojis;
        }
        if self.ui.typing.label() != shown.label {
            self.ui.typing.set_label(&shown.label);
        }
    }

    /// Scrolls to the newest row, again on each frame while rows near it
    /// are measured (heights start as estimates), until it stays at the end.
    fn pin_tail(self: &Rc<Self>) {
        if self.settling.replace(true) {
            return;
        }
        let app = self.clone();
        let frames = Cell::new(0);
        self.ui.list.view.add_tick_callback(move |list, _| {
            let frames = frames.replace(frames.get() + 1) + 1;
            let count = app.ui.list.store.n_items();
            let adjustment = app.ui.list.scroller.vadjustment();
            let settled = frames > 2
                && adjustment.value() >= adjustment.upper() - adjustment.page_size() - 1.0;
            if count == 0 || settled || frames > 60 {
                app.settling.set(false);
                app.sync_jump(false, None);
                return glib::ControlFlow::Break;
            }
            // Moving the adjustment alone leaves the list anchored where it was.
            let _ = list.activate_action("list.scroll-to-item", Some(&(count - 1).to_variant()));
            glib::ControlFlow::Continue
        });
    }

    /// The thread's `pin_tail`: to its newest reply, again on each frame
    /// until it stays at the end.
    fn pin_thread_tail(self: &Rc<Self>) {
        if self.thread_settling.replace(true) {
            return;
        }
        let (app, frames) = (self.clone(), Cell::new(0));
        self.ui.thread_list.view.add_tick_callback(move |view, _| {
            let frames = frames.replace(frames.get() + 1) + 1;
            let count = app.ui.thread_list.store.n_items();
            let adjustment = app.ui.thread_list.scroller.vadjustment();
            let settled = frames > 2
                && adjustment.value() >= adjustment.upper() - adjustment.page_size() - 1.0;
            if count == 0 || settled || frames > 60 {
                app.thread_settling.set(false);
                return glib::ControlFlow::Break;
            }
            let _ = view.activate_action("list.scroll-to-item", Some(&(count - 1).to_variant()));
            glib::ControlFlow::Continue
        });
    }

    /// Applies the row diffs to the lists' models: only new or changed rows
    /// get new items, so only they are bound again.
    fn render_rows(self: &Rc<Self>) {
        let (changed, thread_changed) = {
            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            let me = state.account.as_ref().map(|account| account.id.clone());
            let author = state
                .session
                .as_ref()
                .map(|session| session.author.id.clone());
            let joined = state.session.is_some() && state.joined();
            let revealed = self.images.media.revealed.borrow();
            let blocked = state.blocked_ids();
            let bits = state.channel_bits();
            let editing_id = match &state.compose {
                Some(Compose::Edit { original, .. }) => Some(original.id.as_str()),
                _ => None,
            };
            let viewer = |in_thread| rows::Viewer {
                thread_unread: &state.thread_unread,
                reactors: &state.reactors,
                expanded_quotes: &state.expanded_quotes,
                link_cards: &state.link_cards,
                revealed: &revealed,
                blocked: &blocked,
                shown_blocked: &state.shown_blocked,
                me: me.as_deref(),
                author: author.as_deref(),
                joined,
                bits,
                in_thread,
                surface: if in_thread { "thread" } else { "channel" },
                images: &self.images,
                reactions: &state.reactions,
                editing_id,
            };
            let draft = |thread: Option<&str>| {
                state
                    .pending
                    .as_ref()
                    .filter(|pending| pending.thread.as_deref() == thread)
                    .zip(state.session.as_ref())
                    .map(|(pending, session)| rows::Draft {
                        id: &pending.client_id,
                        author: &session.author,
                        created_at: &pending.created_at,
                        text: &pending.text,
                        content: crate::content::Content {
                            attachments: pending
                                .files
                                .iter()
                                .filter_map(|file| file.send_attachment())
                                .map(|attachment| (attachment, false))
                                .collect(),
                            gif: pending.gif.clone(),
                            ..Default::default()
                        },
                    })
            };
            let (window, has_newer) = (state.context_window, state.has_newer);
            let main = rows::build(
                state.timeline.messages().filter(|message| {
                    message.is_channel_message()
                        && window.is_none_or(|window| window.contains(message))
                }),
                // A pending send shows at the live end only.
                draft(None).filter(|_| !has_newer),
                &mut state.markup,
                &mut state.row_cache,
                &viewer(false),
            );
            let mut main = main;
            // Mark unread puts it above the message you chose, DMs included.
            let marked = state
                .marked
                .as_ref()
                .filter(|_| state.marked_here())
                .and_then(|(_, _, id)| main.iter().position(|row| row.id == *id));
            // Hidden while older history could still hold earlier unread messages.
            if let Some(index) = marked {
                let row = Rc::make_mut(&mut main[index]);
                row.unread = true;
                row.grouped = false;
                if let Some(above) = index.checked_sub(1)
                    && main[above].continued
                {
                    Rc::make_mut(&mut main[above]).continued = false;
                }
            } else if let Some((read, last, _)) =
                state.unread_boundary.filter(|_| state.direct.is_none())
                && (!state.has_more
                    || state.timeline.messages().next().is_some_and(|message| {
                        message.seq.parse::<u64>().is_ok_and(|seq| seq <= read + 1)
                    }))
                && let Some(first) = state
                    .timeline
                    .messages()
                    .filter(|message| message.is_channel_message())
                    .find(|message| {
                        message
                            .seq
                            .parse::<u64>()
                            .is_ok_and(|seq| seq > read && seq <= last)
                            && author.as_deref() != Some(message.author.id.as_str())
                            && me.as_deref() != Some(message.author.id.as_str())
                            && !blocked.contains(&message.author.id)
                            && !caper_client::joins::is_join(message)
                    })
                && let Some(index) = main.iter().position(|row| row.id == first.id)
            {
                // As web: the first unread message starts its own group, so
                // it keeps its avatar and name under the divider.
                let row = Rc::make_mut(&mut main[index]);
                row.unread = true;
                row.grouped = false;
                if let Some(above) = index.checked_sub(1)
                    && main[above].continued
                {
                    Rc::make_mut(&mut main[above]).continued = false;
                }
            }
            if !state.has_more
                && let Some(first) = main.first_mut()
                && !first.beginning
            {
                Rc::make_mut(first).beginning = true;
            }
            // A jump's target stays the target until you move on; its
            // highlight fades from when it first shows (`rows::Flash`).
            if let Some(focused) = &state.focused
                && main.iter().any(|row| row.id == *focused)
            {
                let at = *state.focused_at.get_or_insert_with(glib::monotonic_time);
                for row in &mut main {
                    let next = (row.id == *focused).then_some(at);
                    if row.focused != next {
                        Rc::make_mut(row).focused = next;
                    }
                }
            }
            let timeline = &state.timeline;
            let sent = |id: &str| {
                timeline
                    .get(id)
                    .map(|message| message.client_message_id.clone())
            };
            rows::mark_arrivals(
                &mut state.arrived,
                &state.rows,
                &mut main,
                self.follow.get() && !has_newer,
                sent,
            );
            let changed = rows::apply(&self.ui.list.store, &state.rows, &main);
            state.rows = main;
            let thread = match &state.thread {
                Some(thread) => {
                    let root = state.timeline.get(&thread.root).or(thread.message.as_ref());
                    rows::build(
                        root.into_iter()
                            .chain(state.timeline.messages().filter(|message| {
                                message.thread_root_id.as_deref() == Some(thread.root.as_str())
                            })),
                        draft(Some(&thread.root)),
                        &mut state.markup,
                        &mut state.thread_row_cache,
                        &viewer(true),
                    )
                }
                None => {
                    state.thread_row_cache = rows::Cache::default();
                    Vec::new()
                }
            };
            let mut thread = thread;
            if let Some(focused) = &state.focused
                && thread.iter().any(|row| row.id == *focused)
            {
                let at = *state.focused_at.get_or_insert_with(glib::monotonic_time);
                for row in &mut thread {
                    let next = (row.id == *focused).then_some(at);
                    if row.focused != next {
                        Rc::make_mut(row).focused = next;
                    }
                }
            }
            // As desktop, an empty thread invites the first reply under its
            // root.
            let answerable =
                state.joined() && state.open_request().is_none() && !state.open_blocked();
            if state.thread.as_ref().is_some_and(|thread| !thread.loading)
                && let [root] = thread.as_mut_slice()
            {
                let footer = if answerable {
                    "No replies yet. Start the thread."
                } else {
                    "No replies yet."
                };
                if root.footer.as_deref() != Some(footer) {
                    Rc::make_mut(root).footer = Some(footer.into());
                }
            }
            rows::mark_arrivals(
                &mut state.arrived,
                &state.thread_rows,
                &mut thread,
                self.thread_follow.get(),
                sent,
            );
            let thread_changed =
                rows::apply(&self.ui.thread_list.store, &state.thread_rows, &thread);
            state.thread_rows = thread;
            (changed, thread_changed)
        };
        if changed && self.follow.get() {
            self.pin_tail();
        }
        // Arrived rows drop their entrance once it is over, so a row bound
        // again later (scrolled back into view) never replays it.
        if !self.state.borrow().arrived.is_empty() && !self.landing.replace(true) {
            let app = Rc::downgrade(self);
            glib::timeout_add_local_once(rows::ARRIVAL, move || {
                if let Some(app) = app.upgrade() {
                    app.landing.set(false);
                    app.render_rows();
                }
            });
        }
        // A reply to focus scrolls into view once its page is here;
        // otherwise the thread follows its newest reply.
        let (focus, more) = {
            let state = self.state.borrow();
            match state.thread.as_ref() {
                Some(thread) if !thread.loading => (
                    thread
                        .focus
                        .as_ref()
                        .map(|focus| state.thread_rows.iter().position(|row| &row.id == focus)),
                    thread.has_more,
                ),
                _ => (None, false),
            }
        };
        match focus {
            Some(Some(position)) => {
                if let Some(thread) = &mut self.state.borrow_mut().thread {
                    thread.focus = None;
                }
                let _ = self.ui.thread_list.view.activate_action(
                    "list.scroll-to-item",
                    Some(&u32::try_from(position).unwrap_or_default().to_variant()),
                );
            }
            Some(None) if more => {
                let app = self.clone();
                glib::idle_add_local_once(move || app.load_older_replies());
            }
            Some(None) => {
                if let Some(thread) = &mut self.state.borrow_mut().thread {
                    thread.focus = None;
                }
            }
            None => {
                let count = self.ui.thread_list.store.n_items();
                if thread_changed && count > 0 && self.thread_follow.get() {
                    self.pin_thread_tail();
                }
            }
        }
    }

    /// The thread's next older page of replies.
    fn load_older_replies(self: &Rc<Self>) {
        let Ok(mut state) = self.state.try_borrow_mut() else {
            return;
        };
        let (generation, token) = (state.generation, state.token.clone());
        let Some(channel) = state.channel.clone() else {
            return;
        };
        state.request += 1;
        let request = state.request;
        let Some(root) = state.thread.as_ref().map(|thread| thread.root.clone()) else {
            return;
        };
        // Pages before the oldest reply loaded, as the main list does.
        let Some(before) = state
            .timeline
            .messages()
            .find(|message| message.thread_root_id.as_deref() == Some(root.as_str()))
            .map(|message| message.seq.clone())
        else {
            return;
        };
        let Some(thread) = state.thread.as_mut() else {
            return;
        };
        if thread.loading || !thread.has_more {
            return;
        }
        thread.loading = true;
        thread.request = request;
        self.worker.send(Command::LoadThread {
            generation,
            request,
            token,
            channel,
            root: thread.root.clone(),
            before: Some(before),
        });
    }

    /// A muted row's bell-slash, its tooltip saying until when.
    fn muted_icon(&self, label: &str) -> gtk::Image {
        let icon = self.images.icon_image(Icon::BellOff, "#b9bcbe", 13);
        icon.set_tooltip_text(Some(label));
        icon
    }

    /// A category's sidebar heading, as web's: the chevron, emoji, name and
    /// count fold or unfold it; owners also get Create channel in it and
    /// Edit category. Not a channel, so it can't be selected or activated.
    fn category_heading(
        self: &Rc<Self>,
        state: &State,
        category: &caper_client::model::ChannelCategory,
        count: usize,
        open: bool,
    ) -> gtk::ListBoxRow {
        let name = category.name.as_str();
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        let toggle: gtk::Button = named(
            "GtkButton",
            &format!(
                "{name}, {count} {}, {}",
                if count == 1 { "channel" } else { "channels" },
                if open { "expanded" } else { "collapsed" }
            ),
        );
        toggle.add_css_class("flat");
        toggle.add_css_class("section-toggle");
        toggle.add_css_class("category-toggle");
        if !open {
            toggle.add_css_class("collapsed");
        }
        toggle.set_tooltip_text(Some(name));
        toggle.set_hexpand(true);
        let inner = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        inner.append(&self.images.icon_image(Icon::ChevronDown, "#b9bcbe", 12));
        if let Some(emoji) = &category.emoji {
            match caper_client::emoji::find(emoji) {
                Some(entry) => inner.append(&self.images.emoji_image(entry, 16)),
                None => inner.append(&label(emoji, &[])),
            }
        }
        let title = label(name, &["category-name"]);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        inner.append(&title);
        inner.append(&label(&count.to_string(), &["section-count"]));
        toggle.set_child(Some(&inner));
        let (weak, id) = (Rc::downgrade(self), category.id.clone());
        toggle.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let mut folded: Vec<String> = app.prefs.get(COLLAPSED_CATEGORIES).unwrap_or_default();
            {
                let mut state = app.state.borrow_mut();
                // A folded section unfolds with this category open.
                if state.channels_collapsed {
                    state.channels_collapsed = false;
                    folded.retain(|item| *item != id);
                } else if let Some(index) = folded.iter().position(|item| *item == id) {
                    folded.remove(index);
                } else {
                    folded.push(id.clone());
                }
                state.layout += 1;
            }
            app.prefs.set(COLLAPSED_CATEGORIES, folded);
            // The list rebuilds after this button's click finishes.
            glib::idle_add_local_once(move || app.render());
        });
        line.append(&toggle);
        if state.can(permissions::MANAGE_CHANNELS) {
            let can_create = state.can_create_channel();
            let create: gtk::Button = named("GtkButton", &format!("Create channel in {name}"));
            create.set_child(Some(&self.images.icon_image(Icon::Plus, "#b9bcbe", 14)));
            create.set_tooltip_text(Some(&if can_create {
                format!("Create channel in {name}")
            } else {
                state.create_channel_tooltip()
            }));
            create.set_sensitive(can_create);
            let edit: gtk::Button = named("GtkButton", &format!("Edit {name}"));
            edit.set_child(Some(&self.images.icon_image(Icon::Settings, "#b9bcbe", 14)));
            edit.set_tooltip_text(Some("Edit category"));
            for (index, button) in [&create, &edit].into_iter().enumerate() {
                button.add_css_class("flat");
                button.add_css_class("row-action");
                button.add_css_class("row-options");
                button.set_valign(gtk::Align::Center);
                let (weak, id) = (Rc::downgrade(self), category.id.clone());
                button.connect_clicked(move |_| {
                    if let Some(app) = weak.upgrade() {
                        if index == 0 {
                            app.open_create_channel_in(Some(id.clone()));
                        } else {
                            app.open_category(Some(id.clone()));
                        }
                    }
                });
                line.append(button);
            }
        }
        let row: gtk::ListBoxRow = named("GtkListBoxRow", &format!("{name} category"));
        row.add_css_class("category-heading");
        row.set_selectable(false);
        row.set_activatable(false);
        row.set_child(Some(&line));
        row
    }

    fn render_layout(self: &Rc<Self>) {
        let state = self.state.borrow();
        if self.rendered_layout.replace(state.layout) == state.layout {
            return;
        }
        let expiring = state
            .settings
            .notifications
            .next_expiry(chrono::Utc::now())
            .is_some();
        if expiring {
            let app = self.clone();
            glib::idle_add_local_once(move || app.schedule_mute_expiry());
        }
        let ui = &self.ui;
        let space_unread = |space: &str| {
            state
                .unread
                .get(space)
                .is_some_and(|channels| channels.values().any(|(count, _)| *count > 0))
        };
        let voice_state = |space: &str| {
            let connected = {
                let voice = self.voice.borrow();
                voice.active_space.as_deref() == Some(space)
                    && matches!(voice.state.phase, caper_client::state::Phase::Connected(_))
            };
            if connected {
                2u8
            } else if state.voice_activity.contains(space) {
                1u8
            } else {
                0u8
            }
        };
        let edge = (40 * ui.rail.scale_factor()).max(0) as u32;
        let next_rail_key = RailKey {
            spaces: state
                .spaces
                .iter()
                .map(|space| {
                    let icon_asset = space.icon().and_then(|icon| {
                        let avatar = crate::images::Avatar {
                            name: space.name.clone(),
                            mascot: None,
                            picture: Some((
                                icon.asset.to_owned(),
                                icon.url.unwrap_or_default().to_owned(),
                            )),
                        };
                        self.images
                            .space_icon(&avatar, edge)
                            .map(|_| icon.asset.to_owned())
                    });
                    RailSpaceKey {
                        id: space.id.clone(),
                        name: space.name.clone(),
                        icon_asset,
                        unread: space_unread(&space.id),
                        voice: voice_state(&space.id),
                        official: space.official,
                    }
                })
                .collect(),
            invitations: state
                .admin
                .invitations
                .iter()
                .map(|space| (space.id.clone(), space.name.clone()))
                .collect(),
            can_create_space: state.can_create_space(),
            create_tooltip: state.create_space_tooltip(),
        };
        let selected_space = if state.direct.is_none() {
            state.pending_space.as_deref().or(state.space.as_deref())
        } else {
            None
        };
        let rail_changed = self.rail_key.borrow().as_ref() != Some(&next_rail_key);
        // A lifted tile keeps its rail until it drops (`rail_drag`).
        let rail_held = rail_changed && self.rail_drag_defers();
        if rail_held {
            self.sync_rail_selection(selected_space);
        } else if rail_changed {
            *self.rail_key.borrow_mut() = Some(next_rail_key);
            clear(&ui.rail_spaces);
            let mut buttons = Vec::with_capacity(state.spaces.len());
            for space in &state.spaces {
                let connected = voice_state(&space.id) == 2;
                let voice = (voice_state(&space.id) > 0).then_some(if connected {
                    "Connected to voice in this space"
                } else {
                    "Voice active in this space"
                });
                let mut name = space.name.clone();
                if space.official {
                    name.push_str(", official");
                }
                if let Some(voice) = voice {
                    name.push_str(&format!(", {}", voice.to_lowercase()));
                }
                if space_unread(&space.id) {
                    name.push_str(" (unread)");
                }
                let button: gtk::Button = named("GtkButton", &name);
                // A ready icon fills the tile; the initials show while it loads
                // or when it fails.
                let icon = space.icon().map(|icon| crate::images::Avatar {
                    name: space.name.clone(),
                    mascot: None,
                    picture: Some((
                        icon.asset.to_owned(),
                        icon.url.unwrap_or_default().to_owned(),
                    )),
                });
                match icon.filter(|icon| self.images.avatar(icon, edge).is_some()) {
                    Some(icon) => {
                        let view = crate::images::AvatarView::new(40, false);
                        view.root.add_css_class("space-icon");
                        view.set(&self.images, &icon);
                        button.set_child(Some(&view.root));
                        button.add_css_class("icon");
                    }
                    None => show_text(&button, &caper_client::space_initial(&space.name)),
                }
                button.set_tooltip_text(Some(&space.name));
                if selected_space == Some(space.id.as_str()) {
                    button.add_css_class("selected");
                }
                let overlay = gtk::Overlay::new();
                overlay.add_css_class("rail-item");
                overlay.set_child(Some(&button));
                if space_unread(&space.id) {
                    let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                    dot.add_css_class("unread-dot");
                    dot.set_halign(gtk::Align::Start);
                    dot.set_valign(gtk::Align::Center);
                    dot.set_can_target(false);
                    overlay.add_overlay(&dot);
                }
                // The official Caper space's check, on the free bottom-left
                // corner, as web.
                if space.official {
                    let badge = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                    badge.add_css_class("rail-official");
                    badge.append(
                        &self
                            .images
                            .icon_image(Icon::BadgeCheck, official::ACCENT, 14),
                    );
                    badge.set_halign(gtk::Align::Start);
                    badge.set_valign(gtk::Align::End);
                    badge.set_can_target(false);
                    overlay.add_overlay(&badge);
                }
                if let Some(voice) = voice {
                    let badge = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                    badge.add_css_class("rail-voice");
                    if connected {
                        badge.add_css_class("connected");
                    }
                    badge.append(&self.images.icon_image(Icon::Volume, "#f3f4f5", 12));
                    badge.set_halign(gtk::Align::End);
                    badge.set_valign(gtk::Align::Start);
                    badge.set_can_target(false);
                    overlay.add_overlay(&badge);
                    button.set_tooltip_text(Some(&format!("{}\n{voice}", space.name)));
                }
                let app = self.clone();
                let id = space.id.clone();
                button.connect_clicked(move |_| {
                    app.rail_action.borrow_mut().take();
                    app.select_space(id.clone());
                });
                self.rail_menu_on(&button, space);
                ui.rail_spaces.append(&overlay);
                buttons.push((space.id.clone(), button));
            }
            *self.rail_buttons.borrow_mut() = buttons;
            self.render_rail_actions(&state);
        } else {
            self.sync_rail_selection(selected_space);
        }
        self.render_admin_sidebar(&state);

        let detail = state.detail.as_ref();
        ui.space_name
            .set_label(detail.map_or("", |detail| detail.space.name.as_str()));
        ui.space_official
            .set_visible(detail.is_some_and(|detail| detail.space.official));
        let unread = detail.and_then(|detail| state.unread.get(&detail.space.id));
        let joined = detail.map_or(0, |detail| {
            detail
                .channels
                .iter()
                .filter(|channel| channel.joined)
                .count()
        });
        ui.channels_count.set_label(&joined.to_string());
        if state.channels_collapsed {
            ui.channels_toggle.add_css_class("collapsed");
        } else {
            ui.channels_toggle.remove_css_class("collapsed");
        }
        // As web: channels outside any category, then each category under
        // its heading (channel managers also see empty ones, to fill them).
        let owner = state.can(permissions::MANAGE_CHANNELS);
        let folded: Vec<String> = self.prefs.get(COLLAPSED_CATEGORIES).unwrap_or_default();
        let is_open = |channel: &caper_client::model::Channel| {
            state.direct.is_none() && state.channel.as_deref() == Some(&channel.id)
        };
        let voice_channel = self
            .voice
            .borrow()
            .state
            .active_channel()
            .map(str::to_owned);
        let now = chrono::Utc::now();
        let groups = detail.map(|detail| {
            detail
                .channel_groups(owner)
                .into_iter()
                .map(|(category, channels)| match category {
                    // A channel you're previewing stays while it's open.
                    None => (
                        None,
                        detail
                            .channels
                            .iter()
                            .filter(|channel| {
                                channels.iter().any(|item| std::ptr::eq(*item, *channel))
                                    || !channel.joined && is_open(channel)
                            })
                            .collect(),
                    ),
                    Some(category) => (Some(category), channels),
                })
                // "Hide muted channels" leaves out channels muted on their
                // own, but never the open one or your voice channel; a
                // category it empties goes too.
                .filter_map(|(category, channels)| {
                    let shown: Vec<_> = channels
                        .iter()
                        .copied()
                        .filter(|channel| {
                            !notify::hidden_channel(
                                &state.settings.notifications,
                                &detail.space.id,
                                &channel.id,
                                is_open(channel) || voice_channel.as_deref() == Some(&channel.id),
                                now,
                            )
                        })
                        .collect();
                    (shown.len() == channels.len() || !shown.is_empty())
                        .then_some((category, shown))
                })
                .collect::<Vec<(Option<&caper_client::model::ChannelCategory>, Vec<_>)>>()
        });
        let space_id_str = detail.map_or("", |detail| detail.space.id.as_str());
        let mut channel_entries = Vec::new();
        for (category, channels) in groups.iter().flatten() {
            let category_folded = state.channels_collapsed
                || category.is_some_and(|category| folded.contains(&category.id));
            if let Some(category) = category {
                channel_entries.push(ChannelEntryKey::Category {
                    id: category.id.clone(),
                    name: category.name.clone(),
                    emoji: category.emoji.clone(),
                    count: channels.len(),
                    open: !category_folded,
                });
            }
            for &channel in channels {
                let open = is_open(channel);
                let voice = self.channel_voice_key(&state, &channel.id);
                if !channel.joined && !open || category_folded && !open && voice.is_none() {
                    continue;
                }
                let unread_pair = unread
                    .and_then(|channels| channels.get(&channel.id))
                    .copied()
                    .unwrap_or_default();
                let scope = Scope::Channel {
                    space: space_id_str.to_owned(),
                    channel: channel.id.clone(),
                };
                let join = if voice.is_none() && channel.joined {
                    self.row_join_key(&state, &channel.id)
                } else {
                    None
                };
                channel_entries.push(ChannelEntryKey::Channel {
                    id: channel.id.clone(),
                    name: channel.name.clone(),
                    private: channel.private,
                    joined: channel.joined,
                    open,
                    unread: unread_pair,
                    muted: state.muted_label(&scope),
                    join,
                    voice,
                });
            }
        }
        let next_channels_key = ChannelsKey {
            space_id: detail.map(|detail| detail.space.id.clone()),
            manage_channels: owner,
            can_create_channel: state.can_create_channel(),
            channels_per_space: state
                .admin
                .limits
                .as_ref()
                .map(|limits| limits.channels_per_space),
            channels_collapsed: state.channels_collapsed,
            has_direct: state.direct.is_some(),
            entries: channel_entries,
        };
        let channels_changed = self.channels_key.borrow().as_ref() != Some(&next_channels_key);
        if channels_changed {
            *self.channels_key.borrow_mut() = Some(next_channels_key);
            clear_list(&ui.channels);
            self.room_timers.borrow_mut().clear();
            let mut ids = Vec::new();
            for (category, channels) in groups.iter().flatten() {
                let category_folded = state.channels_collapsed
                    || category.is_some_and(|category| folded.contains(&category.id));
                if let Some(category) = category {
                    ui.channels.append(&self.category_heading(
                        &state,
                        category,
                        channels.len(),
                        !category_folded,
                    ));
                    // Headings aren't channels: activation finds no id.
                    ids.push(String::new());
                }
                for &channel in channels {
                    let open = is_open(channel);
                    let roster = self.channel_voice(&state, &channel.id);
                    // As web's `joinedChannels`: Browse finds the rest. A folded
                    // category or section keeps the open channel and its live
                    // voice rooms.
                    if !channel.joined && !open || category_folded && !open && roster.is_none() {
                        continue;
                    }
                    let (count, mentions) = unread
                        .and_then(|channels| channels.get(&channel.id))
                        .copied()
                        .unwrap_or_default();
                    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                    let (own_call, pending_call) = roster
                        .as_ref()
                        .map_or((false, false), |card| (card.own, card.pending));
                    line.append(&self.images.icon_image(
                        if channel.private {
                            Icon::Lock
                        } else {
                            Icon::Hash
                        },
                        // Your call's mark is voice green (amber while it
                        // connects); as desktop, the open channel's is
                        // terracotta.
                        if pending_call {
                            "#d8a64f"
                        } else if own_call {
                            "#4cc970"
                        } else if open {
                            "#db6849"
                        } else {
                            "#b9bcbe"
                        },
                        14,
                    ));
                    let name = label(&channel.name, &[]);
                    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    name.set_hexpand(true);
                    if !channel.joined {
                        name.add_css_class("muted");
                    } else if count > 0 {
                        name.add_css_class("unread");
                    }
                    line.append(&name);
                    let scope = Scope::Channel {
                        space: detail
                            .map(|detail| detail.space.id.clone())
                            .unwrap_or_default(),
                        channel: channel.id.clone(),
                    };
                    // What the row says to assistive technologies: what it shows.
                    let mut spoken = vec![channel.name.clone()];
                    if channel.private {
                        spoken.push("private".into());
                    }
                    if !channel.joined {
                        spoken.push("not joined".into());
                    }
                    if let Some(muted) = state.muted_label(&scope) {
                        name.add_css_class("muted");
                        line.append(&self.muted_icon(&muted));
                        spoken.push("muted".into());
                    }
                    if count > 0 {
                        line.append(&badge(count, mentions > 0));
                        spoken.push(format!("{count} unread"));
                        if mentions > 0 {
                            spoken.push("mentions you".into());
                        }
                    }
                    if let Some(card) = &roster {
                        spoken.push(format!("{} in voice", card.people));
                    }
                    // A live channel is one card: its session timer ends this
                    // first row, and its faces, names and Join/Switch follow
                    // below; quiet rows keep the headphones shortcut.
                    if let Some(timer) = roster.as_ref().and_then(|card| card.timer.as_ref()) {
                        line.append(timer);
                    }
                    if roster.is_none()
                        && channel.joined
                        && let Some(join) = self.row_join(&state, &channel.id, &channel.name)
                    {
                        line.append(&join);
                    }
                    // As egui and web: "Channel options for general".
                    line.append(
                        &self.options_button(
                            &format!("Channel options for {}", channel.name),
                            &scope,
                        ),
                    );
                    self.scope_menu_on(&line, scope);
                    let row: gtk::ListBoxRow = named("GtkListBoxRow", &spoken.join(", "));
                    match roster {
                        Some(card) => {
                            let entry = gtk::Box::new(gtk::Orientation::Vertical, 5);
                            entry.add_css_class("channel-card");
                            if card.own {
                                entry.add_css_class("own");
                            }
                            if card.pending {
                                entry.add_css_class("pending");
                            }
                            entry.append(&line);
                            entry.append(&card.body);
                            row.add_css_class("live-card");
                            row.set_child(Some(&entry));
                        }
                        None => row.set_child(Some(&line)),
                    }
                    ui.channels.append(&row);
                    if open && let Some(row) = ui.channels.row_at_index(ids.len() as i32) {
                        ui.channels.select_row(Some(&row));
                    }
                    ids.push(channel.id.clone());
                }
            }
            if state.direct.is_some() || state.feedback_open || state.visiting().is_some() {
                ui.channels.unselect_all();
            }
            *self.channel_ids.borrow_mut() = ids;
        } else if state.direct.is_some() || state.feedback_open || state.visiting().is_some() {
            ui.channels.unselect_all();
        } else if let Some(open) = state.channel.as_deref()
            && let Some(index) = self.channel_ids.borrow().iter().position(|id| id == open)
            && let Some(row) = ui.channels.row_at_index(index as i32)
        {
            ui.channels.select_row(Some(&row));
        }

        self.render_request_navigation(&state);
        let me = state.account.as_ref().map(|account| account.id.as_str());
        let next_directs_key = DirectsKey {
            account: state.account.as_ref().map(|account| {
                let own = state
                    .directs
                    .iter()
                    .find(|direct| me.is_some_and(|me| direct.is_with(me)));
                let display = account
                    .display_name
                    .clone()
                    .filter(|name| !name.trim().is_empty())
                    .or_else(|| account.username.clone())
                    .unwrap_or_else(|| "You".into());
                let ready = self.images.picture_ready_asset(
                    account
                        .avatar_asset
                        .as_deref()
                        .filter(|_| account.avatar_url.is_some()),
                );
                DirectAccountKey {
                    display,
                    avatar_id: account.avatar_id,
                    avatar_asset: account.avatar_asset.clone(),
                    avatar_url: account.avatar_url.clone(),
                    ready,
                    unread: own.is_some_and(|direct| direct.has_unread()),
                    own_id: own.map(|direct| direct.id.clone()),
                }
            }),
            rows: state
                .directs
                .iter()
                .filter(|direct| {
                    direct.status != DirectStatus::Incoming
                        && !me.is_some_and(|me| direct.is_with(me))
                })
                .map(|direct| {
                    let title = direct.title().to_owned();
                    let avatars = if let Some(group) = &direct.group {
                        group
                            .faces(me)
                            .into_iter()
                            .take(2)
                            .map(|peer| {
                                let ready = self.images.picture_ready_asset(
                                    peer.avatar_asset
                                        .as_deref()
                                        .filter(|_| peer.avatar_url.is_some()),
                                );
                                DirectAvatarKey {
                                    name: peer.display_name.clone(),
                                    avatar_id: peer.avatar_id,
                                    avatar_asset: peer.avatar_asset.clone(),
                                    avatar_url: peer.avatar_url.clone(),
                                    ready,
                                }
                            })
                            .collect()
                    } else {
                        match direct.people().next() {
                            Some(peer) => vec![DirectAvatarKey {
                                name: peer.display_name.clone(),
                                avatar_id: peer.avatar_id,
                                avatar_asset: peer.avatar_asset.clone(),
                                avatar_url: peer.avatar_url.clone(),
                                ready: self.images.picture_ready_asset(
                                    peer.avatar_asset
                                        .as_deref()
                                        .filter(|_| peer.avatar_url.is_some()),
                                ),
                            }],
                            None => vec![DirectAvatarKey {
                                name: title.clone(),
                                avatar_id: None,
                                avatar_asset: None,
                                avatar_url: None,
                                ready: false,
                            }],
                        }
                    };
                    let blocked =
                        direct.blocked || direct.peer_id().is_some_and(|id| state.blocked(id));
                    let unread = direct.unread_count.unwrap_or(0) * u64::from(!blocked);
                    DirectRowKey {
                        id: direct.id.clone(),
                        title,
                        avatars,
                        unread,
                        blocked,
                        outgoing: direct.status == DirectStatus::Outgoing,
                        muted: state.muted_label(&Scope::Direct(direct.id.clone())),
                    }
                })
                .collect(),
            selected: state.direct.clone(),
        };
        let directs_changed = self.directs_key.borrow().as_ref() != Some(&next_directs_key);
        if directs_changed {
            *self.directs_key.borrow_mut() = Some(next_directs_key);
            clear_list(&ui.directs);
            let mut ids = Vec::new();
            // As desktop: your own notes come first, whether or not that DM
            // exists yet (choosing it creates it).
            if let Some(account) = &state.account {
                let own = state
                    .directs
                    .iter()
                    .find(|direct| me.is_some_and(|me| direct.is_with(me)));
                let display = account
                    .display_name
                    .clone()
                    .filter(|name| !name.trim().is_empty())
                    .or_else(|| account.username.clone())
                    .unwrap_or_else(|| "You".into());
                let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                let avatar = AvatarView::new(22, false);
                avatar.set(
                    &self.images,
                    &Avatar::new(
                        &display,
                        account.avatar_id,
                        &account.avatar_asset,
                        &account.avatar_url,
                    ),
                );
                line.append(&avatar.root);
                let name = label(&display, &[]);
                name.set_ellipsize(gtk::pango::EllipsizeMode::End);
                let unread = own.is_some_and(|direct| direct.has_unread());
                if unread {
                    name.add_css_class("unread");
                }
                line.append(&name);
                let you = label("you", &["muted", "direct-suffix"]);
                you.set_hexpand(true);
                you.set_xalign(0.0);
                line.append(&you);
                if unread {
                    let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                    dot.add_css_class("self-unread");
                    dot.set_valign(gtk::Align::Center);
                    line.append(&dot);
                }
                let row: gtk::ListBoxRow = named("GtkListBoxRow", &format!("{display} you"));
                row.set_child(Some(&line));
                ui.directs.append(&row);
                match own {
                    Some(own) => {
                        if state.direct.as_deref() == Some(&own.id) {
                            ui.directs.select_row(Some(&row));
                        }
                        ids.push(own.id.clone());
                    }
                    None => ids.push(SELF_NOTES.into()),
                }
            }
            // Requests live under "Message requests".
            for direct in state.directs.iter().filter(|direct| {
                direct.status != DirectStatus::Incoming && !me.is_some_and(|me| direct.is_with(me))
            }) {
                let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                // As web: a group shows two of its other members overlapping.
                if let Some(group) = &direct.group {
                    let faces = GroupAvatarView::new(22);
                    faces.set(&self.images, group, me);
                    line.append(&faces.root);
                } else {
                    let avatar = AvatarView::new(22, false);
                    avatar.set(&self.images, &peer_avatar(direct));
                    line.append(&avatar.root);
                }
                let title = direct.title();
                let name = label(title, &[]);
                name.set_ellipsize(gtk::pango::EllipsizeMode::End);
                name.set_hexpand(true);
                let blocked =
                    direct.blocked || direct.peer_id().is_some_and(|id| state.blocked(id));
                let count = direct.unread_count.unwrap_or(0) * u64::from(!blocked);
                if count > 0 {
                    name.add_css_class("unread");
                }
                line.append(&name);
                // As on web: you blocked them, or they haven't accepted yet.
                let suffix = if blocked {
                    Some("Blocked")
                } else if direct.status == DirectStatus::Outgoing {
                    Some("Request sent")
                } else {
                    None
                };
                if let Some(suffix) = suffix {
                    line.append(&label(suffix, &["muted", "direct-suffix"]));
                }
                let mut spoken = vec![title.to_owned()];
                spoken.extend(suffix.map(str::to_owned));
                let scope = Scope::Direct(direct.id.clone());
                if let Some(muted) = state.muted_label(&scope) {
                    name.add_css_class("muted");
                    line.append(&self.muted_icon(&muted));
                    spoken.push("muted".into());
                }
                if count > 0 {
                    line.append(&badge(count, true));
                    spoken.push(format!("{count} unread"));
                }
                // As egui and web: "Conversation options for Maya".
                line.append(
                    &self.options_button(&format!("Conversation options for {title}"), &scope),
                );
                self.scope_menu_on(&line, scope);
                let row: gtk::ListBoxRow = named("GtkListBoxRow", &spoken.join(", "));
                row.set_child(Some(&line));
                ui.directs.append(&row);
                if state.direct.as_deref() == Some(&direct.id)
                    && let Some(row) = ui.directs.row_at_index(ids.len() as i32)
                {
                    ui.directs.select_row(Some(&row));
                }
                ids.push(direct.id.clone());
            }
            // As desktop: a quiet "New message" row ends the list.
            if state.account.is_some() {
                let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                // The + centred in the 22px avatar column, so the label starts
                // on the names' edge.
                let plus = self.images.icon_image(Icon::Plus, "#b9bcbe", 14);
                plus.set_size_request(22, -1);
                line.append(&plus);
                line.append(&label("New message", &["muted"]));
                // An action, not a place: choosing it keeps the open DM selected.
                let row: gtk::ListBoxRow = named("GtkListBoxRow", "New message");
                row.set_selectable(false);
                row.set_child(Some(&line));
                ui.directs.append(&row);
                ids.push(NEW_MESSAGE.into());
            }
            if state.direct.is_none() || state.feedback_open || state.visiting().is_some() {
                ui.directs.unselect_all();
            }
            *self.direct_ids.borrow_mut() = ids;
        } else if state.direct.is_none() || state.feedback_open || state.visiting().is_some() {
            ui.directs.unselect_all();
        } else if let Some(open) = state.direct.as_deref()
            && let Some(index) = self.direct_ids.borrow().iter().position(|id| id == open)
            && let Some(row) = ui.directs.row_at_index(index as i32)
        {
            ui.directs.select_row(Some(&row));
        } else {
            ui.directs.unselect_all();
        }
        if !rail_held {
            self.sync_rail_glow(&state, selected_space);
        }

        if let Some(account) = &state.account {
            ui.account_name.set_label(&state.name());
            let paused = state
                .settings
                .notifications
                .paused(chrono::Utc::now())
                .map(|pause| {
                    caper_client::notifications::pause_label(pause, &chrono::Local::now())
                });
            // The status you chose, shown at once rather than when the
            // server echoes it: invisible beats Do Not Disturb.
            let status = state.settings.notifications.status(chrono::Utc::now());
            ui.account_status.set_label(status.label());
            ui.account_status.set_visible(status != Status::Online);
            ui.account_moon.set_visible(status == Status::DoNotDisturb);
            ui.account_avatar.set_presence(match status {
                Status::Invisible => "offline",
                Status::Idle => "idle",
                _ => "online",
            });
            ui.account_avatar.quiet_presence();
            // Also the profile button's accessible description (GTK 4.8 has no
            // other way to set one after building). The status label inside
            // keeps no tooltip of its own: GTK would describe the button by it.
            ui.account_profile.set_tooltip_text(Some(&match &paused {
                Some(until) if status == Status::DoNotDisturb => {
                    format!("Do Not Disturb · {until}")
                }
                _ => "Set status or edit profile".into(),
            }));
            let (bell_icon, bell_color) = if paused.is_some() {
                (Icon::BellOff, "#d8a64f")
            } else {
                (Icon::Bell, "#b9bcbe")
            };
            ui.inbox
                .set_child(Some(&self.images.icon_image(bell_icon, bell_color, 18)));
            if paused.is_some() {
                ui.inbox.add_css_class("dnd");
            } else {
                ui.inbox.remove_css_class("dnd");
            }
            ui.inbox.set_tooltip_text(Some(&match &paused {
                Some(until) => format!("Notifications · Do Not Disturb ({until})"),
                None => "Notifications".into(),
            }));
            ui.account_avatar.set(
                &self.images,
                &Avatar::new(
                    &state.name(),
                    account.avatar_id,
                    &account.avatar_asset,
                    &account.avatar_url,
                ),
            );
        }
    }
}

/// The message Up in an empty composer edits, as web's
/// `lastEditableMessage`: the newest in `messages` (oldest first) that
/// `author` wrote and could edit, among those the main list shows, or
/// `thread`'s root and replies.
fn last_editable<'a>(
    messages: impl IntoIterator<Item = &'a Message>,
    author: &str,
    thread: Option<&str>,
) -> Option<&'a Message> {
    caper_client::edits::last_editable(messages, author, thread)
}

/// Sends the delete once the dialog is confirmed.
fn self_send_delete(app: &App, state: &State, chat_token: String, channel: String, id: String) {
    app.worker.send(Command::DeleteMessage {
        generation: state.generation,
        request: state.delete_request,
        token: state.token.clone(),
        chat_token,
        channel,
        message: id,
    });
}

/// A DM's other person (a group's first member, where no group view fits).
fn peer_avatar(direct: &DirectConversation) -> Avatar {
    match direct.people().next() {
        Some(peer) => Avatar::new(
            &peer.display_name,
            peer.avatar_id,
            &peer.avatar_asset,
            &peer.avatar_url,
        ),
        None => Avatar::new(direct.title(), None, &None, &None),
    }
}

/// An unread count; terracotta when it mentions you (or in a DM).
fn badge(count: u64, mention: bool) -> gtk::Label {
    let text = if count > 99 {
        "99+".to_owned()
    } else {
        count.to_string()
    };
    let badge = label(&text, &["count"]);
    if mention {
        badge.add_css_class("mention");
    }
    badge.set_tooltip_text(Some(&format!(
        "{count} unread message{}",
        if count == 1 { "" } else { "s" }
    )));
    badge
}

/// The zoom Ctrl+= / Ctrl+− / Ctrl+0 (main or keypad) asks for, from `zoom`.
fn zoom_key(zoom: f64, key: gdk::Key, modifiers: gdk::ModifierType) -> Option<f64> {
    if !modifiers.contains(gdk::ModifierType::CONTROL_MASK)
        || modifiers.intersects(gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK)
    {
        return None;
    }
    match key {
        gdk::Key::equal | gdk::Key::plus | gdk::Key::KP_Add => Some(crate::zoom::zoom_in(zoom)),
        gdk::Key::minus | gdk::Key::underscore | gdk::Key::KP_Subtract => {
            Some(crate::zoom::zoom_out(zoom))
        }
        gdk::Key::_0 | gdk::Key::KP_0 => Some(1.0),
        _ => None,
    }
}

/// Shows `popover` from `anchor`, and detaches it once it closes.
/// Escape closes a dialog window, as desktop's modals, unless the window
/// can't be closed (a required first-run step).
pub fn close_on_escape(window: &gtk::Window) {
    let keys = gtk::EventControllerKey::new();
    let weak = window.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape
            && let Some(window) = weak.upgrade()
            && window.is_deletable()
        {
            window.close();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);
}

/// Whether a label inside `root` has text selected.
fn selects_text(root: &gtk::Widget) -> bool {
    let mut stack = vec![root.clone()];
    while let Some(widget) = stack.pop() {
        if widget
            .downcast_ref::<gtk::Label>()
            .is_some_and(|label| label.selection_bounds().is_some())
        {
            return true;
        }
        stack.extend(std::iter::successors(
            widget.first_child(),
            gtk::Widget::next_sibling,
        ));
    }
    false
}

pub fn popup(popover: &impl IsA<gtk::Popover>, anchor: &gtk::Widget) {
    popup_at(popover, anchor, None);
}

/// `popup`, pointing at `at` in the anchor (a right click) when given.
pub fn popup_at(popover: &impl IsA<gtk::Popover>, anchor: &gtk::Widget, at: Option<(f64, f64)>) {
    let popover = popover.as_ref();
    crate::ui::hands(popover);
    crate::ui::arrive(popover);
    crate::ui::quiet_tooltip(popover, anchor);
    if let Some(menu) = popover.downcast_ref::<gtk::PopoverMenu>() {
        crate::ui::menu_icons(menu);
    }
    popover.set_has_arrow(false);
    // Parented to the chat page, pointing at the anchor: list rows
    // are recycled and rebuilt, and a popover whose parent goes away keeps
    // its pointer grab on GTK 4.8, freezing every click.
    let stage = std::iter::successors(anchor.parent(), gtk::Widget::parent)
        .find(|widget| widget.has_css_class("popover-host"));
    match stage.as_ref().and_then(|stage| {
        anchor.compute_bounds(stage).map(|bounds| {
            let bounds = match at {
                Some((x, y)) => {
                    gtk::graphene::Rect::new(bounds.x() + x as f32, bounds.y() + y as f32, 1.0, 1.0)
                }
                None => bounds,
            };
            (stage.clone(), bounds)
        })
    }) {
        Some((stage, bounds)) => {
            popover.set_parent(&stage);
            popover.set_pointing_to(Some(&gdk::Rectangle::new(
                bounds.x() as i32,
                bounds.y() as i32,
                (bounds.width() as i32).max(1),
                (bounds.height() as i32).max(1),
            )));
            // X11 clips rather than flips a popover at the screen edge, so
            // open toward whichever half of the window has room.
            let low = bounds.y() + bounds.height() / 2.0 > stage.height() as f32 / 2.0;
            popover.set_position(if low {
                gtk::PositionType::Top
            } else {
                gtk::PositionType::Bottom
            });
        }
        None => {
            popover.set_parent(anchor);
            if let Some((x, y)) = at {
                popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            }
        }
    }
    // Escape gives focus back to what had it (the row or button that opened
    // the popover). Left to GTK it lands on the chat page's first control,
    // the rail, because the popover's parent is the page.
    let previous = anchor
        .root()
        .and_then(|root| root.focus())
        .map(|widget| widget.downgrade());
    let stale: Vec<gtk::EventController> = popover
        .observe_controllers()
        .iter::<glib::Object>()
        .flatten()
        .filter_map(|object| object.downcast::<gtk::EventController>().ok())
        .filter(|controller| controller.name().as_deref() == Some("restore-focus"))
        .collect();
    for controller in stale {
        popover.remove_controller(&controller);
    }
    // Only notes the key: a field inside may still take Escape for itself.
    let escaped = Rc::new(std::cell::Cell::new(false));
    let keys = gtk::EventControllerKey::new();
    keys.set_name(Some("restore-focus"));
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let pressed = escaped.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        pressed.set(key == gdk::Key::Escape);
        glib::Propagation::Proceed
    });
    popover.add_controller(keys);
    let message_row = std::iter::successors(Some(anchor.clone()), gtk::Widget::parent)
        .find(|widget| widget.has_css_class("message"))
        .map(|widget| {
            widget.add_css_class("menu-open");
            widget.downgrade()
        });
    let handler: Rc<RefCell<Option<glib::SignalHandlerId>>> = Rc::default();
    let once = handler.clone();
    let id = popover.connect_closed(move |popover| {
        if let Some(id) = once.borrow_mut().take() {
            popover.disconnect(id);
        }
        if let Some(widget) = message_row.as_ref().and_then(|widget| widget.upgrade()) {
            widget.remove_css_class("menu-open");
        }
        if let Some(widget) = previous
            .as_ref()
            .and_then(|widget| widget.upgrade())
            .filter(|_| escaped.get())
        {
            glib::idle_add_local_once(move || {
                if widget.is_mapped() {
                    widget.grab_focus();
                }
            });
        }
    });
    *handler.borrow_mut() = Some(id);
    popover.connect_closed(|popover| {
        let popover = popover.clone();
        glib::idle_add_local_once(move || popover.unparent());
    });
    popover.popup();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: &str, author: &str, extra: serde_json::Value) -> Message {
        let mut json = serde_json::json!({
            "id": id, "channelId": "channel", "seq": "1",
            "createdAt": "2026-11-24T09:00:00Z", "clientMessageId": format!("client-{id}"),
            "author": {"id": author, "name": author, "isGuest": false},
            "content": {"version": 1, "type": "text", "text": id}
        });
        if let (Some(json), Some(extra)) = (json.as_object_mut(), extra.as_object()) {
            json.extend(extra.clone());
        }
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn up_edits_your_newest_editable_message_where_the_composer_is() {
        let none = serde_json::Value::Null;
        let messages = [
            message("root", "me", none.clone()),
            message(
                "shown",
                "me",
                serde_json::json!({"threadRootId": "root", "broadcast": true}),
            ),
            message("hidden", "me", serde_json::json!({"threadRootId": "root"})),
            message(
                "deleted",
                "me",
                serde_json::json!({"deletedAt": "2026-11-24T09:01:00Z"}),
            ),
            message(
                "forwarded",
                "me",
                serde_json::json!({"forward": {"message": null, "seq": "1"}}),
            ),
            message("theirs", "maya", none),
        ];
        let id = |author, thread| last_editable(&messages, author, thread).map(|m| m.id.as_str());
        // The main list skips the hidden reply, your deleted and forwarded
        // messages, and Maya's newer one.
        assert_eq!(id("me", None), Some("shown"));
        assert_eq!(id("me", Some("root")), Some("hidden"));
        assert_eq!(id("maya", None), Some("theirs"));
        assert_eq!(id("maya", Some("root")), None);
        assert_eq!(id("me", Some("other")), None);
    }

    #[test]
    fn reading_rebuilds_the_sidebar_only_when_it_showed_unread() {
        let direct = |id: &str, read: &str, count: Option<u64>| {
            serde_json::from_value::<DirectConversation>(serde_json::json!({
                "id": id, "lastSeq": "9", "readSeq": read, "unreadCount": count
            }))
            .unwrap()
        };
        let mut state = State {
            directs: vec![
                direct("counted", "4", Some(3)),
                direct("notes", "4", None),
                direct("read", "9", Some(0)),
            ],
            unread: HashMap::from([(
                "space".into(),
                HashMap::from([("shown".into(), (2, 1)), ("clear".into(), (0, 0))]),
            )]),
            ..State::default()
        };
        // A count, or your notes' dot (no count, cursor behind), clears.
        for id in ["counted", "notes"] {
            let layout = state.layout;
            state.direct_read(id, "9");
            assert_eq!(state.layout, layout + 1, "{id} showed unread");
            let entry = state.directs.iter().find(|entry| entry.id == id).unwrap();
            assert!(!entry.has_unread());
            assert_eq!(
                (entry.unread_count, entry.read_seq.as_str()),
                (Some(0), "9")
            );
        }
        // Already read: each new message read in front leaves the sidebar be.
        let layout = state.layout;
        state.direct_read("counted", "10");
        state.direct_read("read", "9");
        state.channel_read("space", "clear");
        state.channel_read("space", "missing");
        assert_eq!(state.layout, layout);
        state.channel_read("space", "shown");
        assert_eq!(state.layout, layout + 1);
        assert_eq!(state.unread["space"]["shown"], (0, 0));
    }
}
