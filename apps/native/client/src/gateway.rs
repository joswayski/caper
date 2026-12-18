use crate::media_gateway::{CATCHUP_DEADLINE, Connection, ConnectionAttempt, Failure};
use crate::model::{
    AttachmentUpdate, Author, CallUpdate, EditUpdate, EmbedsUpdate, ForwardUpdate, Message,
    PinUpdate, Presence, ReactionUpdate, VoiceOccupant, sequence,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::Sender,
};
use std::thread;
use std::time::{Duration, Instant};

/// How long a connection waits for its first member presence snapshot.
const PRESENCE_DEADLINE: Duration = Duration::from_secs(10);
/// Most frames a catching-up replacement reads in a row before the old
/// connection is read again.
const CATCHUP_BURST: usize = 32;
/// Short read slice while the user is actively interacting so multiplexed
/// `switch_channel` requests wake in ~25 ms instead of waiting for `IDLE_POLL`.
const ACTIVE_POLL: Duration = Duration::from_millis(50);
/// Window after recent user input before returning to `IDLE_POLL` (1 s).
const ACTIVE_WINDOW: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaChannel {
    pub id: String,
    pub demo: bool,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct MediaWatch {
    pub epoch: u64,
    pub channels: Vec<MediaChannel>,
}

pub const MAX_MEDIA_CHANNELS: usize = 24;

#[derive(Debug)]
pub enum GatewayEvent {
    Status {
        generation: u64,
        channel: String,
        online: bool,
        detail: String,
    },
    Message {
        generation: u64,
        channel: String,
        message: Box<Message>,
    },
    Reactions {
        generation: u64,
        channel: String,
        update: ReactionUpdate,
    },
    Attachments {
        generation: u64,
        channel: String,
        update: AttachmentUpdate,
    },
    /// A DM call record's final state (`message.call`), sequenced.
    Call {
        generation: u64,
        channel: String,
        update: CallUpdate,
    },
    /// Ephemeral media-worker progress for a processing attachment.
    AttachmentProgress {
        generation: u64,
        channel: String,
        attachment: String,
        percent: u8,
    },
    /// Unsequenced link previews for one message revision.
    Embeds {
        generation: u64,
        channel: String,
        update: Box<EmbedsUpdate>,
    },
    Pin {
        generation: u64,
        channel: String,
        update: Box<PinUpdate>,
    },
    Forward {
        generation: u64,
        channel: String,
        update: Box<ForwardUpdate>,
    },
    Edit {
        generation: u64,
        channel: String,
        update: Box<EditUpdate>,
    },
    Typing {
        generation: u64,
        channel: String,
        author: Author,
        typing: bool,
        revision: String,
        /// `author.typingStatus`, when the typist has set one; a malformed
        /// one reads as none.
        status: Option<crate::model::TypingStatus>,
    },
    Presence {
        generation: u64,
        space: String,
        members: Vec<Presence>,
    },
    /// A snapshot of one subscription by id (`GatewayControl::watch_extra`):
    /// members past the space's first page (`member_pages`).
    ExtraPresence {
        generation: u64,
        space: String,
        members: Vec<Presence>,
    },
    VoiceRoster {
        generation: u64,
        channel: String,
        participants: Vec<VoiceOccupant>,
        session_started_at: Option<u64>,
    },
    VoiceUnavailable {
        generation: u64,
        channel: String,
        revoked: bool,
    },
    VoiceReset {
        generation: u64,
    },
    Resync {
        generation: u64,
        channel: String,
    },
    AccessDenied {
        generation: u64,
        channel: String,
        detail: String,
    },
}

/// The account-wide `profiles` subscription: saved profiles and space
/// changes pushed live (no replay; a reconnect's refetches are the repair).
/// It rides the account feed (`os_notifications`), which lives as long as
/// the sign-in rather than one conversation.
pub const PROFILES: &str = "profiles";

/// Sent once per socket, after each `hello`.
pub fn profiles_subscription() -> Value {
    json!({"type":"subscribe", "id":PROFILES, "kind":"profiles"})
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileEvent {
    /// `profile.updated`: anyone you share a space or DM with, or you.
    Person(crate::model::Person),
    /// `space.updated`: a space you belong to was renamed or got a new icon.
    Space(crate::model::Space),
    /// `space.permissions`: something this space shows its members changed
    /// (channels, categories, members, roles, overwrites or grants; its id).
    /// Clients reload the space and the spaces list.
    Permissions(String),
    /// `direct.updated`: a group DM was created, renamed, or changed members.
    DirectUpdated(String),
    /// `read.updated`: another device marked a channel, DM, or thread read/unread.
    ReadUpdated {
        space_id: Option<String>,
        channel_id: String,
        thread_root_id: Option<String>,
    },
    /// `notification.retracted`: this message (id) was deleted, so the
    /// notification shown for it is taken back. The account feed handles it.
    NotificationRetracted(String),
    /// `notifications.updated`: this account's settings changed on another
    /// device (or this one): level, voice starts and Do Not Disturb, with no
    /// overrides.
    NotificationSettings(crate::model::NotificationSettings),
    /// `draft.updated`: one of this account's drafts was saved, on any of
    /// its devices (this one too). `saved_drafts` decides whether it applies.
    Draft(crate::saved_drafts::ServerDraft),
    /// `scheduled.updated`: one of this account's scheduled messages was
    /// scheduled, moved, canceled, sent or failed, on any device.
    Scheduled(crate::scheduled::ScheduledMessage),
    /// The subscription is ready, at startup and after every reconnect.
    /// Nothing is replayed, so clients reload what it carries (drafts and
    /// scheduled messages).
    Ready,
    /// The socket that reported `Ready` closed: changes are not live until
    /// the next `Ready`, so clients poll what they otherwise skip.
    Lost,
}

/// A `profiles` event frame, or `None` for other frames, unknown event types
/// and malformed payloads (which are ignored rather than dropping the socket).
pub fn profiles_event(frame: &Value) -> Option<ProfileEvent> {
    if frame["type"] != "event" || frame["id"] != PROFILES {
        return None;
    }
    let event = &frame["event"];
    match event["type"].as_str()? {
        "profile.updated" => {
            <crate::model::Person as serde::Deserialize>::deserialize(&event["person"])
                .ok()
                .filter(|person| !person.id.is_empty())
                .map(ProfileEvent::Person)
        }
        "space.updated" => {
            <crate::model::Space as serde::Deserialize>::deserialize(&event["space"])
                .ok()
                .filter(|space| !space.id.is_empty())
                .map(ProfileEvent::Space)
        }
        "space.permissions" => event["spaceId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .map(|id| ProfileEvent::Permissions(id.to_owned())),
        "direct.updated" => event["conversationId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .map(|id| ProfileEvent::DirectUpdated(id.to_owned())),
        "read.updated" => {
            event["channelId"]
                .as_str()
                .filter(|id| !id.is_empty())
                .map(|channel_id| ProfileEvent::ReadUpdated {
                    space_id: event["spaceId"]
                        .as_str()
                        .filter(|id| !id.is_empty())
                        .map(str::to_owned),
                    channel_id: channel_id.to_owned(),
                    thread_root_id: event["threadRootId"]
                        .as_str()
                        .filter(|id| !id.is_empty())
                        .map(str::to_owned),
                })
        }
        "notification.retracted" => event["messageId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .map(|id| ProfileEvent::NotificationRetracted(id.to_owned())),
        "notifications.updated" => {
            <crate::model::NotificationSettings as serde::Deserialize>::deserialize(
                &event["settings"],
            )
            .ok()
            .map(ProfileEvent::NotificationSettings)
        }
        "draft.updated" => {
            <crate::saved_drafts::ServerDraft as serde::Deserialize>::deserialize(&event["draft"])
                .ok()
                .filter(|draft| !draft.channel_id.is_empty() && !draft.updated_at.is_empty())
                .map(ProfileEvent::Draft)
        }
        "scheduled.updated" => {
            <crate::scheduled::ScheduledMessage as serde::Deserialize>::deserialize(
                &event["scheduled"],
            )
            .ok()
            .filter(|item| !item.id.is_empty() && !item.channel_id.is_empty())
            .map(ProfileEvent::Scheduled)
        }
        "resync_required" => Some(ProfileEvent::Ready),
        _ => None,
    }
}

/// Members watched by id (`member_pages::watched`), with a version that
/// changes with them.
#[derive(Default)]
struct ExtraWatch {
    version: u64,
    ids: Vec<String>,
}

/// At least this long between changes to the subscriptions by id: the
/// gateway reads at most 60 frames per 10 seconds and closes past that, and
/// each change can unsubscribe and subscribe four.
const EXTRA_EVERY: Duration = Duration::from_secs(2);

struct ChannelSwitch {
    generation: u64,
    channel: String,
    cursor: String,
}

pub struct GatewayControl {
    stop: Arc<AtomicBool>,
    activity: Arc<Mutex<Instant>>,
    extra: Arc<Mutex<ExtraWatch>>,
    switch: Arc<Mutex<Option<ChannelSwitch>>>,
    /// The socket's thread, unparked from a reconnect wait by `stop` or `switch_channel`.
    thread: thread::Thread,
}

impl GatewayControl {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.unpark();
    }
    /// Switches the active chat subscription to another channel on the same
    /// multiplexed WebSocket without tearing down TLS, presence, or voice.
    pub fn switch_channel(&self, generation: u64, channel: String, cursor: String) {
        self.activity();
        if let Ok(mut pending) = self.switch.lock() {
            *pending = Some(ChannelSwitch {
                generation,
                channel,
                cursor,
            });
        }
        self.thread.unpark();
    }
    /// Watches `ids` by id in the presence space, besides its first page
    /// (at most `member_pages::EXTRA_WATCHED`); empty stops. Kept through
    /// reconnects.
    pub fn watch_extra(&self, ids: Vec<String>) {
        if let Ok(mut extra) = self.extra.lock()
            && extra.ids != ids
        {
            extra.version += 1;
            extra.ids = ids;
        }
    }
    pub fn activity(&self) {
        if let Ok(mut activity) = self.activity.lock() {
            *activity = Instant::now();
        }
    }
}

struct EventSink(Box<dyn Fn(GatewayEvent) + Send>);

impl EventSink {
    fn send(&self, event: GatewayEvent) {
        (self.0)(event);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn spawn(
    base: &url::Url,
    account_token: Option<String>,
    generation: u64,
    channel: String,
    cursor: String,
    presence: Option<(String, Vec<String>)>,
    media: MediaWatch,
    events: Sender<GatewayEvent>,
) -> GatewayControl {
    spawn_with(
        base,
        account_token,
        generation,
        channel,
        cursor,
        presence,
        media,
        move |event| {
            let _ = events.send(event);
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_with(
    base: &url::Url,
    account_token: Option<String>,
    generation: u64,
    channel: String,
    cursor: String,
    presence: Option<(String, Vec<String>)>,
    media: MediaWatch,
    on_event: impl Fn(GatewayEvent) + Send + 'static,
) -> GatewayControl {
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let activity = Arc::new(Mutex::new(Instant::now()));
    let thread_activity = activity.clone();
    let extra = Arc::new(Mutex::new(ExtraWatch::default()));
    let thread_extra = extra.clone();
    let switch = Arc::new(Mutex::new(None));
    let thread_switch = switch.clone();
    let mut url = base.join("api/chat/events").expect("constant gateway path");
    url.set_scheme(if base.scheme() == "https" {
        "wss"
    } else {
        "ws"
    })
    .expect("compatible scheme");
    let events = EventSink(Box::new(on_event));
    let thread = thread::spawn(move || {
        run(
            url,
            account_token,
            generation,
            channel,
            cursor,
            presence,
            media,
            events,
            stopped,
            thread_activity,
            thread_extra,
            thread_switch,
        )
    })
    .thread()
    .clone();
    GatewayControl {
        stop,
        activity,
        extra,
        switch,
        thread,
    }
}

struct ChatStream {
    connection: Connection,
    subscribed: BTreeSet<String>,
    cursor: String,
    ready: bool,
    media_revisions: BTreeMap<String, u64>,
    presence: Option<Vec<Presence>>,
    /// A replacement's snapshots by id, sent once it takes over.
    extra_presence: BTreeMap<String, Vec<Presence>>,
}

impl ChatStream {
    fn new(connection: Connection, cursor: &str) -> Self {
        Self {
            connection,
            subscribed: BTreeSet::new(),
            cursor: cursor.into(),
            ready: false,
            media_revisions: BTreeMap::new(),
            presence: None,
            extra_presence: BTreeMap::new(),
        }
    }
}

/// Subscriptions by id: each one's id and the members it watches.
type Extras = Vec<(String, Vec<String>)>;

/// The subscriptions by id for `ids`, in `member_pages::chunks`: a chunk
/// that didn't change keeps its subscription. Also the ids to unsubscribe
/// and the positions in the result to subscribe.
fn rechunk(current: &[(String, Vec<String>)], ids: &[String]) -> (Extras, Vec<String>, Vec<usize>) {
    let mut next = Vec::new();
    let mut unsubscribe = Vec::new();
    let mut subscribe = Vec::new();
    for (k, chunk) in crate::member_pages::chunks(ids).into_iter().enumerate() {
        match current.get(k) {
            Some((id, watched)) if *watched == chunk => next.push((id.clone(), chunk)),
            old => {
                unsubscribe.extend(old.map(|(id, _)| id.clone()));
                subscribe.push(next.len());
                next.push((uuid::Uuid::new_v4().to_string(), chunk));
            }
        }
    }
    unsubscribe.extend(current.iter().skip(next.len()).map(|(id, _)| id.clone()));
    (next, unsubscribe, subscribe)
}

fn extra_subscription(id: &str, space: &str, ids: &[String]) -> Value {
    json!({"type":"subscribe", "id":id, "kind":"presence", "spaceId":space, "userIds":ids})
}

#[allow(clippy::too_many_arguments)]
fn run(
    url: url::Url,
    token: Option<String>,
    mut generation: u64,
    mut channel: String,
    mut cursor: String,
    presence: Option<(String, Vec<String>)>,
    media: MediaWatch,
    events: EventSink,
    stop: Arc<AtomicBool>,
    activity: Arc<Mutex<Instant>>,
    extra: Arc<Mutex<ExtraWatch>>,
    switch: Arc<Mutex<Option<ChannelSwitch>>>,
) {
    let mut attempt = 0_u32;
    while !stop.load(Ordering::Relaxed) {
        if let Some(next) = switch.lock().ok().and_then(|mut s| s.take()) {
            generation = next.generation;
            channel = next.channel;
            cursor = next.cursor;
            attempt = 0;
        }
        events.send(GatewayEvent::Status {
            generation,
            channel: channel.clone(),
            online: false,
            detail: if attempt == 0 {
                "Connecting…"
            } else {
                "Reconnecting…"
            }
            .into(),
        });
        let mut live = false;
        let result = connect_once(
            &url,
            &token,
            &mut generation,
            &mut channel,
            &mut cursor,
            presence.as_ref(),
            &media,
            &events,
            &stop,
            &activity,
            &extra,
            &switch,
            &mut live,
        );
        // A connection that went live starts the backoff over: a drop after
        // hours online reconnects as quickly as the first one.
        if live {
            attempt = 0;
        }
        events.send(GatewayEvent::VoiceReset {
            generation: media.epoch,
        });
        match result {
            Ok(()) if stop.load(Ordering::Relaxed) => break,
            Ok(()) => {}
            Err(Failure::Denied(detail)) => {
                events.send(GatewayEvent::AccessDenied {
                    generation,
                    channel: channel.clone(),
                    detail,
                });
                break;
            }
            // Why it dropped (a bad frame, a replay gap) is for developers;
            // the header only says what happens next, as web's does.
            Err(Failure::Retry(_)) => {
                events.send(GatewayEvent::Status {
                    generation,
                    channel: channel.clone(),
                    online: false,
                    detail: "Reconnecting\u{2026}".into(),
                });
            }
        }
        attempt = attempt.saturating_add(1);
        let delay = backoff_delay(attempt);
        // Parked rather than polled, so an offline wait sleeps until it ends
        // or `stop` unparks it.
        let deadline = Instant::now() + delay;
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            if stop.load(Ordering::Relaxed)
                || switch.lock().ok().is_some_and(|pending| pending.is_some())
            {
                break;
            }
            thread::park_timeout(left);
        }
    }
}

/// Exponential reconnect backoff up to 30 seconds with ±25% jitter so offline
/// clients do not spin in lockstep or stampede a restarting gateway.
pub(crate) fn backoff_delay(attempt: u32) -> Duration {
    let base_ms = (250_u64 << attempt.min(7)).min(30_000);
    let jitter = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::from(d.subsec_nanos()) % 500);
    Duration::from_millis(base_ms * (750 + jitter) / 1000)
}

#[allow(clippy::too_many_arguments)]
fn connect_once(
    url: &url::Url,
    token: &Option<String>,
    generation: &mut u64,
    channel: &mut String,
    cursor: &mut String,
    presence: Option<&(String, Vec<String>)>,
    media: &MediaWatch,
    events: &EventSink,
    stop: &Arc<AtomicBool>,
    activity: &Mutex<Instant>,
    extra: &Mutex<ExtraWatch>,
    switch: &Mutex<Option<ChannelSwitch>>,
    live: &mut bool,
) -> Result<(), Failure> {
    let mut active = ChatStream::new(Connection::open(url, token.as_deref(), stop)?, cursor);
    let mut candidate: Option<ChatStream> = None;
    let mut opening: Option<ConnectionAttempt> = None;
    let mut migrating = false;
    let mut retry_at = Instant::now();
    let mut subscription = uuid::Uuid::new_v4().to_string();
    let presence_subscription = presence.map(|_| uuid::Uuid::new_v4().to_string());
    let mut media_subscriptions: BTreeMap<_, _> = media
        .channels
        .iter()
        .take(MAX_MEDIA_CHANNELS)
        .map(|channel| (uuid::Uuid::new_v4().to_string(), (channel, None::<u64>)))
        .collect();
    // Members past the first page, watched by id in the presence space:
    // subscribed after each `hello`, then kept in step with `extra`.
    let (mut extra_version, mut extras) = match (presence, extra.lock()) {
        (Some(_), Ok(watch)) => (watch.version, rechunk(&[], &watch.ids).0),
        _ => (0, Vec::new()),
    };
    let mut extra_at = Instant::now();
    loop {
        if stop.load(Ordering::Relaxed) {
            active.connection.close();
            if let Some(candidate) = &mut candidate {
                candidate.connection.close();
            }
            return Ok(());
        }
        if let Some(next) = switch.lock().ok().and_then(|mut s| s.take()) {
            let old_sub = std::mem::replace(&mut subscription, uuid::Uuid::new_v4().to_string());
            *generation = next.generation;
            *channel = next.channel;
            *cursor = next.cursor;
            events.send(GatewayEvent::Status {
                generation: *generation,
                channel: channel.clone(),
                online: false,
                detail: "Connecting…".into(),
            });
            let resub_chat = |stream: &mut ChatStream| -> Result<(), Failure> {
                stream.subscribed.remove(&old_sub);
                stream.cursor = cursor.clone();
                stream.ready = false;
                if stream.connection.hello {
                    stream
                        .connection
                        .send(json!({"type":"unsubscribe", "id":old_sub}))?;
                    stream.connection.send(json!({
                        "type":"subscribe",
                        "id":subscription,
                        "kind":"chat",
                        "channelId":channel,
                        "after":cursor,
                        "embeds":true
                    }))?;
                }
                Ok(())
            };
            resub_chat(&mut active)?;
            if let Some(stream) = &mut candidate
                && resub_chat(stream).is_err()
            {
                if let Some(mut failed) = candidate.take() {
                    failed.connection.close();
                }
                retry_at = Instant::now() + Duration::from_millis(250);
            }
        }
        // Watched members changed: only the chunks that changed subscribe
        // again, at most every EXTRA_EVERY.
        if let Some((space, _)) = presence
            && extra_at.elapsed() >= EXTRA_EVERY
            && let Some(ids) = extra
                .lock()
                .ok()
                .filter(|watch| watch.version != extra_version)
                .map(|watch| {
                    extra_version = watch.version;
                    watch.ids.clone()
                })
        {
            extra_at = Instant::now();
            let (next, unsubscribe, subscribe) = rechunk(&extras, &ids);
            let resubscribe = |stream: &mut ChatStream| -> Result<(), Failure> {
                for id in &unsubscribe {
                    stream.subscribed.remove(id);
                    stream.extra_presence.remove(id);
                }
                if !stream.connection.hello {
                    return Ok(());
                }
                for id in &unsubscribe {
                    stream
                        .connection
                        .send(json!({"type":"unsubscribe", "id":id}))?;
                }
                for &k in &subscribe {
                    let (id, ids) = &next[k];
                    stream.connection.send(extra_subscription(id, space, ids))?;
                }
                Ok(())
            };
            resubscribe(&mut active)?;
            if let Some(stream) = &mut candidate
                && resubscribe(stream).is_err()
            {
                if let Some(mut failed) = candidate.take() {
                    failed.connection.close();
                }
                retry_at = Instant::now() + Duration::from_millis(250);
            }
            extras = next;
        }
        if migrating && candidate.is_none() && opening.is_none() && Instant::now() >= retry_at {
            opening = Some(ConnectionAttempt::start(url, token.as_deref()));
        }
        if let Some(result) = opening.as_ref().and_then(ConnectionAttempt::take) {
            opening = None;
            match result {
                Ok(connection) => candidate = Some(ChatStream::new(connection, cursor)),
                Err(_) => retry_at = Instant::now() + Duration::from_millis(250),
            }
        }
        if switch.lock().ok().is_some_and(|s| s.is_some()) {
            continue;
        }
        if activity
            .lock()
            .ok()
            .is_some_and(|at| at.elapsed() < ACTIVE_WINDOW)
        {
            active.connection.poll_for(ACTIVE_POLL)?;
        } else {
            active
                .connection
                .poll(!migrating && candidate.is_none() && opening.is_none())?;
        }
        for replacement in [false, true] {
            let stream = if replacement {
                let Some(stream) = &mut candidate else {
                    continue;
                };
                stream
            } else {
                &mut active
            };
            // A replacement catching up reads every frame it has queued, not
            // one per turn behind the old socket's blocking read: that held
            // catch-up to about five frames a second, near CATCHUP_DEADLINE
            // with many media channels. Bounded so the old one keeps flowing.
            let mut result = Ok(None);
            for _ in 0..if replacement { CATCHUP_BURST } else { 1 } {
                result = (|| {
                    if replacement && stream.connection.opened.elapsed() >= CATCHUP_DEADLINE {
                        return Err(Failure::Retry("replacement did not catch up".into()));
                    }
                    let Some(value) = stream.connection.read(activity)? else {
                        return Ok(None);
                    };
                    receive_frame(
                        stream,
                        replacement,
                        value,
                        activity,
                        &subscription,
                        presence_subscription.as_deref(),
                        *generation,
                        channel,
                        cursor,
                        presence,
                        &extras,
                        media.epoch,
                        &mut media_subscriptions,
                        events,
                    )
                    .map(Some)
                })();
                match result {
                    Ok(Some(true)) => migrating = true,
                    Ok(Some(false)) => {}
                    _ => break,
                }
            }
            match result {
                Ok(_) => {}
                Err(_) if replacement => {
                    if let Some(mut failed) = candidate.take() {
                        failed.connection.close();
                    }
                    retry_at = Instant::now() + Duration::from_millis(250);
                }
                Err(error) => return Err(error),
            }
        }
        *live |= active.subscribed.contains(&subscription);
        // The gateway sends the first presence snapshot before `subscribed`; a
        // stream still without one is stalled, so reconnect instead of staying blank.
        if presence_subscription
            .as_ref()
            .is_some_and(|id| !active.subscribed.contains(id))
            && active.connection.opened.elapsed() >= PRESENCE_DEADLINE
        {
            return Err(Failure::Retry("Member presence did not arrive.".into()));
        }
        if candidate.as_ref().is_some_and(|stream| {
            stream.ready
                && stream.cursor == *cursor
                && stream.subscribed.contains(&subscription)
                && presence_subscription
                    .as_ref()
                    .is_none_or(|id| stream.subscribed.contains(id) && stream.presence.is_some())
                && media_subscriptions.iter().all(|(id, (_, revision))| {
                    stream.subscribed.contains(id)
                        && stream
                            .media_revisions
                            .get(id)
                            .is_some_and(|seen| revision.is_none_or(|applied| *seen >= applied))
                })
        }) {
            let mut old = std::mem::replace(&mut active, candidate.take().unwrap());
            if let (Some((space, _)), Some(members)) = (presence, active.presence.take()) {
                events.send(GatewayEvent::Presence {
                    generation: *generation,
                    space: space.clone(),
                    members,
                });
            }
            if let Some((space, _)) = presence {
                for (_, members) in std::mem::take(&mut active.extra_presence) {
                    events.send(GatewayEvent::ExtraPresence {
                        generation: *generation,
                        space: space.clone(),
                        members,
                    });
                }
            }
            old.connection.close();
            migrating = false;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn receive_frame(
    stream: &mut ChatStream,
    replacement: bool,
    value: Value,
    activity: &Mutex<Instant>,
    subscription: &str,
    presence_subscription: Option<&str>,
    generation: u64,
    channel: &str,
    cursor: &mut String,
    presence: Option<&(String, Vec<String>)>,
    extras: &[(String, Vec<String>)],
    media_epoch: u64,
    media_subscriptions: &mut BTreeMap<String, (&MediaChannel, Option<u64>)>,
    events: &EventSink,
) -> Result<bool, Failure> {
    let extra = value["id"]
        .as_str()
        .is_some_and(|id| extras.iter().any(|(extra, _)| extra == id));
    match value["type"].as_str() {
        Some("hello") if !stream.connection.hello => {
            stream.connection.on_hello(activity)?;
            stream.cursor = cursor.clone();
            // `embeds` asks for `message.embeds`, which older desktop builds
            // would treat as a broken stream (docs/media.md "Link embeds").
            stream.connection.send(json!({"type":"subscribe", "id":subscription, "kind":"chat", "channelId":channel, "after":cursor, "embeds":true}))?;
            if let (Some((space, users)), Some(id)) = (presence, presence_subscription) {
                let mut frame =
                    json!({"type":"subscribe", "id":id, "kind":"presence", "spaceId":space});
                // An empty explicit selection watches the authorized whole-space
                // roster in one slot; retain legacy nonempty explicit requests.
                if users.is_empty() {
                    frame["allMembers"] = json!(true);
                } else {
                    frame["userIds"] = json!(users);
                }
                stream.connection.send(frame)?;
                for (id, ids) in extras {
                    stream.connection.send(extra_subscription(id, space, ids))?;
                }
            }
            for (id, (channel, _)) in media_subscriptions.iter() {
                let mut frame = json!({"type":"subscribe", "id":id, "kind":"media"});
                if !channel.demo {
                    frame["channelId"] = json!(channel.id);
                }
                stream.connection.send(frame)?;
            }
        }
        Some("heartbeat") => {}
        Some("subscribed") => {
            if let Some(id) = value["id"].as_str() {
                stream.subscribed.insert(id.into());
            }
            if !replacement && value["id"] == subscription {
                events.send(GatewayEvent::Status {
                    generation,
                    channel: channel.into(),
                    online: true,
                    detail: "Live".into(),
                });
            }
        }
        Some("event") if value["id"] == subscription => {
            let event = &value["event"];
            match event["type"].as_str() {
                Some("message.created") => {
                    let message: Message = serde::Deserialize::deserialize(&event["message"])
                        .map_err(|_| {
                            Failure::Retry("The gateway returned an invalid message.".into())
                        })?;
                    if message.channel_id != channel || event["seq"].as_str() != Some(&message.seq)
                    {
                        return Err(Failure::Retry(
                            "The gateway mixed channel data; resyncing.".into(),
                        ));
                    }
                    let previous = sequence(cursor).map_err(Failure::Retry)?;
                    let next = sequence(&message.seq).map_err(Failure::Retry)?;
                    let position = sequence(&stream.cursor).map_err(Failure::Retry)?;
                    if next > position.saturating_add(1) || next > previous.saturating_add(1) {
                        if !replacement {
                            events.send(GatewayEvent::Resync {
                                generation,
                                channel: channel.into(),
                            });
                        }
                        return Err(Failure::Retry("Non-contiguous gateway replay.".into()));
                    }
                    if next > position {
                        stream.cursor = message.seq.clone();
                    }
                    if next <= previous {
                        return Ok(false);
                    }
                    *cursor = message.seq.clone();
                    events.send(GatewayEvent::Message {
                        generation,
                        channel: channel.into(),
                        message: Box::new(message),
                    });
                }
                Some("message.reactions") => {
                    let update: ReactionUpdate =
                        serde::Deserialize::deserialize(event).map_err(|_| {
                            Failure::Retry("The gateway returned invalid reactions.".into())
                        })?;
                    if update.channel_id != channel
                        || update.kind != "message.reactions"
                        || update.schema_version != 1
                        || update.message_id.is_empty()
                        || update.reactions.iter().any(|reaction| {
                            reaction.emoji.is_empty()
                                || reaction.author_ids.iter().any(String::is_empty)
                        })
                    {
                        return Err(Failure::Retry(
                            "The gateway returned invalid reactions.".into(),
                        ));
                    }
                    let previous = sequence(cursor).map_err(Failure::Retry)?;
                    let next = sequence(&update.seq).map_err(Failure::Retry)?;
                    let position = sequence(&stream.cursor).map_err(Failure::Retry)?;
                    if next > position.saturating_add(1) || next > previous.saturating_add(1) {
                        if !replacement {
                            events.send(GatewayEvent::Resync {
                                generation,
                                channel: channel.into(),
                            });
                        }
                        return Err(Failure::Retry("Non-contiguous gateway replay.".into()));
                    }
                    if next > position {
                        stream.cursor = update.seq.clone();
                    }
                    if next <= previous {
                        return Ok(false);
                    }
                    *cursor = update.seq.clone();
                    events.send(GatewayEvent::Reactions {
                        generation,
                        channel: channel.into(),
                        update,
                    });
                }
                Some("message.attachments") => {
                    let update: AttachmentUpdate =
                        serde::Deserialize::deserialize(event).map_err(|_| {
                            Failure::Retry("The gateway returned invalid attachments.".into())
                        })?;
                    if update.channel_id != channel
                        || update.kind != "message.attachments"
                        || update.schema_version != 1
                        || update.message_id.is_empty()
                    {
                        return Err(Failure::Retry(
                            "The gateway returned invalid attachments.".into(),
                        ));
                    }
                    let previous = sequence(cursor).map_err(Failure::Retry)?;
                    let next = sequence(&update.seq).map_err(Failure::Retry)?;
                    let position = sequence(&stream.cursor).map_err(Failure::Retry)?;
                    if next > position.saturating_add(1) || next > previous.saturating_add(1) {
                        if !replacement {
                            events.send(GatewayEvent::Resync {
                                generation,
                                channel: channel.into(),
                            });
                        }
                        return Err(Failure::Retry("Non-contiguous gateway replay.".into()));
                    }
                    if next > position {
                        stream.cursor = update.seq.clone();
                    }
                    if next <= previous {
                        return Ok(false);
                    }
                    *cursor = update.seq.clone();
                    events.send(GatewayEvent::Attachments {
                        generation,
                        channel: channel.into(),
                        update,
                    });
                }
                Some("message.call") => {
                    let update: CallUpdate =
                        serde::Deserialize::deserialize(event).map_err(|_| {
                            Failure::Retry("The gateway returned an invalid call.".into())
                        })?;
                    if update.channel_id != channel
                        || update.kind != "message.call"
                        || update.schema_version != 1
                        || update.message_id.is_empty()
                    {
                        return Err(Failure::Retry(
                            "The gateway returned an invalid call.".into(),
                        ));
                    }
                    let previous = sequence(cursor).map_err(Failure::Retry)?;
                    let next = sequence(&update.seq).map_err(Failure::Retry)?;
                    let position = sequence(&stream.cursor).map_err(Failure::Retry)?;
                    if next > position.saturating_add(1) || next > previous.saturating_add(1) {
                        if !replacement {
                            events.send(GatewayEvent::Resync {
                                generation,
                                channel: channel.into(),
                            });
                        }
                        return Err(Failure::Retry("Non-contiguous gateway replay.".into()));
                    }
                    if next > position {
                        stream.cursor = update.seq.clone();
                    }
                    if next <= previous {
                        return Ok(false);
                    }
                    *cursor = update.seq.clone();
                    events.send(GatewayEvent::Call {
                        generation,
                        channel: channel.into(),
                        update,
                    });
                }
                // Ephemeral like typing: a malformed frame is dropped, never
                // a reason to reconnect.
                Some("attachment.progress") => {
                    if replacement || event["channelId"].as_str() != Some(channel) {
                        return Ok(false);
                    }
                    let attachment = event["attachmentId"].as_str().filter(|id| !id.is_empty());
                    let percent = event["percent"]
                        .as_f64()
                        .filter(|percent| percent.is_finite());
                    if let (Some(attachment), Some(percent)) = (attachment, percent) {
                        events.send(GatewayEvent::AttachmentProgress {
                            generation,
                            channel: channel.into(),
                            attachment: attachment.into(),
                            percent: percent.clamp(0.0, 100.0).round() as u8,
                        });
                    }
                }
                // Unsequenced and sent once: a malformed frame is dropped,
                // never a reason to reconnect (pages carry the stored cards).
                Some("message.embeds") => {
                    if replacement {
                        return Ok(false);
                    }
                    if let Some(update) =
                        EmbedsUpdate::parse(event).filter(|update| update.channel_id == channel)
                    {
                        events.send(GatewayEvent::Embeds {
                            generation,
                            channel: channel.into(),
                            update: Box::new(update),
                        });
                    }
                }
                Some("message.pin") => {
                    let update: PinUpdate =
                        serde::Deserialize::deserialize(event).map_err(|_| {
                            Failure::Retry("The gateway returned an invalid pin.".into())
                        })?;
                    if update.channel_id != channel
                        || update.message.channel_id != channel
                        || update.message.pin_seq.as_deref() != Some(update.seq.as_str())
                    {
                        return Err(Failure::Retry(
                            "The gateway returned an invalid pin.".into(),
                        ));
                    }
                    let previous = sequence(cursor).map_err(Failure::Retry)?;
                    let next = sequence(&update.seq).map_err(Failure::Retry)?;
                    let position = sequence(&stream.cursor).map_err(Failure::Retry)?;
                    if next > position.saturating_add(1) || next > previous.saturating_add(1) {
                        if !replacement {
                            events.send(GatewayEvent::Resync {
                                generation,
                                channel: channel.into(),
                            });
                        }
                        return Err(Failure::Retry("Non-contiguous gateway replay.".into()));
                    }
                    if next > position {
                        stream.cursor = update.seq.clone();
                    }
                    if next <= previous {
                        return Ok(false);
                    }
                    *cursor = update.seq.clone();
                    events.send(GatewayEvent::Pin {
                        generation,
                        channel: channel.into(),
                        update: Box::new(update),
                    });
                }
                Some("message.forward") => {
                    let update: ForwardUpdate = serde::Deserialize::deserialize(event)
                        .map_err(|_| Failure::Retry("Invalid forward event.".into()))?;
                    if update.channel_id != channel
                        || update.kind != "message.forward"
                        || update.schema_version != 1
                        || update.message.forward.is_none()
                        || update.message.channel_id != channel
                        || update.message.forward_seq.as_deref() != Some(&update.seq)
                        || update.message.validate().is_err()
                    {
                        return Err(Failure::Retry("Invalid forward event.".into()));
                    }
                    let previous = sequence(cursor).map_err(Failure::Retry)?;
                    let next = sequence(&update.seq).map_err(Failure::Retry)?;
                    let position = sequence(&stream.cursor).map_err(Failure::Retry)?;
                    if next > position.saturating_add(1) || next > previous.saturating_add(1) {
                        if !replacement {
                            events.send(GatewayEvent::Resync {
                                generation,
                                channel: channel.into(),
                            });
                        }
                        return Err(Failure::Retry("Non-contiguous gateway replay.".into()));
                    }
                    if next > position {
                        stream.cursor = update.seq.clone();
                    }
                    if next <= previous {
                        return Ok(false);
                    }
                    *cursor = update.seq.clone();
                    events.send(GatewayEvent::Forward {
                        generation,
                        channel: channel.into(),
                        update: Box::new(update),
                    });
                }
                Some("message.edited") => {
                    let update: EditUpdate =
                        serde::Deserialize::deserialize(event).map_err(|_| {
                            Failure::Retry("The gateway returned an invalid edit.".into())
                        })?;
                    if update.schema_version != 1
                        || update.channel_id != channel
                        || update.message.channel_id != channel
                        || update.message.revision <= 1
                        || update.message.edit_seq.as_deref() != Some(update.seq.as_str())
                    {
                        return Err(Failure::Retry(
                            "The gateway returned an invalid edit.".into(),
                        ));
                    }
                    update.message.validate().map_err(Failure::Retry)?;
                    let previous = sequence(cursor).map_err(Failure::Retry)?;
                    let next = sequence(&update.seq).map_err(Failure::Retry)?;
                    let position = sequence(&stream.cursor).map_err(Failure::Retry)?;
                    if next > position.saturating_add(1) || next > previous.saturating_add(1) {
                        if !replacement {
                            events.send(GatewayEvent::Resync {
                                generation,
                                channel: channel.into(),
                            });
                        }
                        return Err(Failure::Retry("Non-contiguous gateway replay.".into()));
                    }
                    if next > position {
                        stream.cursor = update.seq.clone();
                    }
                    if next <= previous {
                        return Ok(false);
                    }
                    *cursor = update.seq.clone();
                    events.send(GatewayEvent::Edit {
                        generation,
                        channel: channel.into(),
                        update: Box::new(update),
                    });
                }
                Some("resync_required") => {
                    if !replacement {
                        events.send(GatewayEvent::Resync {
                            generation,
                            channel: channel.into(),
                        });
                    }
                    return Err(Failure::Retry("Gateway replay requires resync.".into()));
                }
                Some("ready") => {
                    let ready = event["cursor"]
                        .as_str()
                        .ok_or_else(|| Failure::Retry("Invalid gateway cursor".into()))?;
                    sequence(ready).map_err(Failure::Retry)?;
                    if ready != stream.cursor {
                        return Err(Failure::Retry(
                            "The gateway checkpoint did not match replay.".into(),
                        ));
                    }
                    stream.ready = true;
                }
                Some("typing.updated") => {
                    if replacement {
                        return Ok(false);
                    }
                    let author: Author = serde::Deserialize::deserialize(&event["author"])
                        .map_err(|_| Failure::Retry("Invalid typing author.".into()))?;
                    let revision = event["revision"]
                        .as_str()
                        .ok_or_else(|| Failure::Retry("Invalid typing revision.".into()))?;
                    sequence(revision).map_err(Failure::Retry)?;
                    events.send(GatewayEvent::Typing {
                        generation,
                        channel: channel.into(),
                        author,
                        typing: event["typing"].as_bool().unwrap_or(false),
                        revision: revision.into(),
                        status: crate::typing_status::from_author(&event["author"]),
                    });
                }
                _ => {
                    return Err(Failure::Retry(
                        "The gateway returned an invalid event.".into(),
                    ));
                }
            }
        }
        // Members watched by id: a malformed snapshot or an ended
        // subscription leaves their last statuses, never the chat.
        Some("event") if extra => {
            let event = &value["event"];
            if event["type"] == "snapshot"
                && let Some((space, _)) = presence
                && let Ok(members) =
                    <Vec<Presence> as serde::Deserialize>::deserialize(&event["members"])
            {
                if replacement {
                    stream
                        .extra_presence
                        .insert(value["id"].as_str().unwrap_or_default().into(), members);
                } else {
                    events.send(GatewayEvent::ExtraPresence {
                        generation,
                        space: space.clone(),
                        members,
                    });
                }
            }
        }
        Some("error") if extra => {}
        Some("event")
            if presence_subscription
                .as_ref()
                .is_some_and(|id| value["id"] == *id) =>
        {
            let event = &value["event"];
            if event["type"] == "snapshot"
                && let Some((space, _)) = presence
            {
                let members: Vec<Presence> = serde::Deserialize::deserialize(&event["members"])
                    .map_err(|_| Failure::Retry("Invalid member presence.".into()))?;
                if replacement {
                    stream.presence = Some(members);
                } else {
                    events.send(GatewayEvent::Presence {
                        generation,
                        space: space.clone(),
                        members,
                    });
                }
            }
        }
        Some("event")
            if value["id"]
                .as_str()
                .is_some_and(|id| media_subscriptions.contains_key(id)) =>
        {
            let (channel, previous) = media_subscriptions
                .get_mut(value["id"].as_str().unwrap())
                .unwrap();
            let event = &value["event"];
            let revision = event["revision"]
                .as_u64()
                .filter(|_| event["type"] == "snapshot")
                .ok_or_else(|| Failure::Retry("Invalid voice roster.".into()))?;
            stream
                .media_revisions
                .entry(value["id"].as_str().unwrap().into())
                .and_modify(|position| *position = (*position).max(revision))
                .or_insert(revision);
            if previous.is_some_and(|old| revision <= old) {
                return Ok(false);
            }
            let participants = serde::Deserialize::deserialize(&event["participants"])
                .map_err(|_| Failure::Retry("Invalid voice roster.".into()))?;
            *previous = Some(revision);
            events.send(GatewayEvent::VoiceRoster {
                generation: media_epoch,
                channel: channel.id.clone(),
                participants,
                session_started_at: event["sessionStartedAt"].as_u64(),
            });
        }
        Some("error")
            if value["id"]
                .as_str()
                .is_some_and(|id| media_subscriptions.contains_key(id)) =>
        {
            if replacement {
                return Err(Failure::Retry("Replacement subscription failed.".into()));
            }
            // Remove this logical subscription before accepting another event;
            // a denied spectator channel must not poison the active chat.
            let (channel, _) = media_subscriptions
                .remove(value["id"].as_str().unwrap())
                .unwrap();
            events.send(GatewayEvent::VoiceUnavailable {
                generation: media_epoch,
                channel: channel.id.clone(),
                revoked: value["status"]
                    .as_u64()
                    .is_some_and(|status| matches!(status, 401 | 403 | 404)),
            });
        }
        // The gateway ended member presence (a sustained outage): reconnect and
        // subscribe again rather than keep showing the last statuses as live.
        Some("error")
            if presence_subscription
                .as_ref()
                .is_some_and(|id| value["id"] == *id) =>
        {
            return Err(Failure::Retry(
                value["error"]
                    .as_str()
                    .unwrap_or("Member presence failed.")
                    .into(),
            ));
        }
        Some("error") if value["id"] == subscription => {
            if value["status"]
                .as_u64()
                .is_some_and(|status| matches!(status, 401 | 403 | 404))
            {
                return Err(Failure::Denied(
                    value["error"]
                        .as_str()
                        .unwrap_or("Channel access denied.")
                        .into(),
                ));
            }
            if !replacement {
                events.send(GatewayEvent::Resync {
                    generation,
                    channel: channel.into(),
                });
            }
            return Err(Failure::Retry(
                value["error"]
                    .as_str()
                    .unwrap_or("Live subscription failed.")
                    .into(),
            ));
        }
        Some("migrating") => {
            if replacement {
                return Err(Failure::Retry("Replacement is draining.".into()));
            }
            return Ok(true);
        }
        _ => {}
    }
    Ok(false)
}

#[cfg(test)]
#[allow(clippy::result_large_err)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc;
    use tungstenite::Message as WsMessage;
    use tungstenite::handshake::server::{ErrorResponse, Request, Response};

    #[test]
    fn profiles_frames_parse_people_and_spaces_and_ignore_everything_else() {
        assert_eq!(
            profiles_subscription(),
            json!({"type":"subscribe","id":"profiles","kind":"profiles"})
        );
        let url = "https://cdn.caper.chat/assets/pic00000000000000001?exp=1&sig=x";
        let frame = |event: Value| json!({"type":"event","id":"profiles","event":event});
        let Some(ProfileEvent::Person(person)) = profiles_event(&frame(json!({
            "type":"profile.updated",
            "person":{"id":"u1","username":"maya","displayName":"Maya","avatarId":312,
                "avatarAsset":"pic00000000000000001","avatarUrl":url}
        }))) else {
            panic!("profile.updated parses")
        };
        assert_eq!(person.display_name, "Maya");
        assert_eq!(person.picture().unwrap().url, Some(url));
        // Absent picture fields: the picture was removed.
        let Some(ProfileEvent::Person(removed)) = profiles_event(&frame(json!({
            "type":"profile.updated",
            "person":{"id":"u1","username":"maya","displayName":"Maya","avatarId":312}
        }))) else {
            panic!("a removal parses")
        };
        assert_eq!(removed.picture(), None);
        let Some(ProfileEvent::Space(space)) = profiles_event(&frame(json!({
            "type":"space.updated",
            "space":{"id":"s1","name":"Friends","ownerId":"u1","iconAsset":"icon","iconUrl":url}
        }))) else {
            panic!("space.updated parses")
        };
        assert_eq!(
            (space.name.as_str(), space.icon().unwrap().asset),
            ("Friends", "icon")
        );
        // A summary sent to every member carries no bits: the ones held
        // before are kept.
        assert_eq!(space.permissions, None);
        assert_eq!(
            profiles_event(&frame(json!({"type":"space.permissions","spaceId":"s1"}))),
            Some(ProfileEvent::Permissions("s1".into()))
        );
        assert_eq!(
            profiles_event(&frame(json!({"type":"space.permissions","spaceId":""}))),
            None
        );
        assert_eq!(
            profiles_event(&frame(
                json!({"type":"direct.updated","conversationId":"dm0000000001"})
            )),
            Some(ProfileEvent::DirectUpdated("dm0000000001".into()))
        );
        assert_eq!(
            profiles_event(&frame(json!({"type":"direct.updated","conversationId":""}))),
            None
        );
        assert_eq!(
            profiles_event(&frame(json!({
                "type":"read.updated",
                "spaceId":"s1",
                "channelId":"c1",
                "threadRootId":"m1"
            }))),
            Some(ProfileEvent::ReadUpdated {
                space_id: Some("s1".into()),
                channel_id: "c1".into(),
                thread_root_id: Some("m1".into()),
            })
        );
        assert_eq!(
            profiles_event(&frame(json!({"type":"read.updated","channelId":""}))),
            None
        );
        assert_eq!(
            profiles_event(&frame(json!({
                "type":"notification.retracted","messageId":"msg000000000001",
                "spaceId":"space0000001","channelId":"chan00000001"
            }))),
            Some(ProfileEvent::NotificationRetracted(
                "msg000000000001".into()
            ))
        );
        assert_eq!(
            profiles_event(&frame(json!({
                "type":"notification.retracted","messageId":"msg000000000002",
                "conversationId":"dm0000000001"
            }))),
            Some(ProfileEvent::NotificationRetracted(
                "msg000000000002".into()
            ))
        );
        let Some(ProfileEvent::NotificationSettings(settings)) = profiles_event(&frame(json!({
            "type":"notifications.updated",
            "settings":{"level":"mentions","mobile":"always","voiceStarted":false,"pausedUntil":"forever"}
        }))) else {
            panic!("notifications.updated parses")
        };
        assert_eq!(
            (settings.paused_until.as_deref(), settings.voice_started),
            (Some("forever"), false)
        );
        let Some(ProfileEvent::Draft(draft)) = profiles_event(&frame(json!({
            "type":"draft.updated",
            "draft":{"channelId":"chan00000001","threadRootId":"msg000000000001",
                "text":"half a reply","updatedAt":"2026-11-27T18:04:05.123456Z"}
        }))) else {
            panic!("draft.updated parses")
        };
        assert_eq!(draft.key(), "thread:msg000000000001");
        assert_eq!(
            (draft.text.as_str(), draft.updated_at.as_str()),
            ("half a reply", "2026-11-27T18:04:05.123456Z")
        );
        let Some(ProfileEvent::Scheduled(scheduled)) = profiles_event(&frame(json!({
            "type":"scheduled.updated",
            "scheduled":{"id":"sch1","channelId":"chan00000001","spaceId":null,
                "conversationName":"Bob","text":"later","attachments":[],"suppressEmbeds":false,
                "sendAt":"2026-12-02T14:00:00.000Z","timeZone":"Europe/Berlin","status":"pending"}
        }))) else {
            panic!("scheduled.updated parses")
        };
        assert_eq!(
            (
                scheduled.id.as_str(),
                scheduled.time_zone.as_str(),
                scheduled.open()
            ),
            ("sch1", "Europe/Berlin", true)
        );
        for ignored in [
            frame(json!({"type":"scheduled.updated","scheduled":{"id":"s","channelId":"c"}})),
            frame(
                json!({"type":"scheduled.updated","scheduled":{"id":"","channelId":"c",
                "sendAt":"t","timeZone":"UTC","status":"pending"}}),
            ),
            frame(json!({"type":"draft.updated","draft":{"channelId":"c","text":"x"}})),
            frame(json!({"type":"draft.updated","draft":{"channelId":"","updatedAt":"t"}})),
            frame(json!({"type":"notifications.updated","settings":{"pausedUntil":null}})),
            frame(json!({"type":"notification.retracted"})),
            frame(json!({"type":"notification.retracted","messageId":""})),
            frame(json!({"type":"notification.retracted","messageId":7})),
            frame(json!({"type":"profile.deleted","person":{"id":"u1"}})),
            frame(json!({"type":"profile.updated","person":{"id":"u1"}})),
            frame(json!({"type":"space.updated","space":{"id":"","name":"x","ownerId":"u"}})),
            json!({"type":"event","id":"chat","event":{"type":"profile.updated"}}),
            json!({"type":"error","id":"profiles","status":400}),
            json!({"type":"subscribed","id":"profiles"}),
        ] {
            assert_eq!(profiles_event(&ignored), None, "{ignored}");
        }
    }

    #[test]
    fn mixed_handoffs_preserve_delivery_after_failed_and_stale_candidates() {
        type Socket = tungstenite::WebSocket<std::net::TcpStream>;
        fn send(socket: &mut Socket, frame: Value) {
            socket
                .send(WsMessage::Text(frame.to_string().into()))
                .unwrap();
        }
        fn accept(listener: &TcpListener, after: &str) -> (Socket, BTreeMap<String, String>) {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut socket =
                tungstenite::accept_hdr(stream, |request: &Request, response: Response| {
                    assert_eq!(request.headers()["authorization"], "Bearer account-secret");
                    assert!(request.uri().query().is_none());
                    Ok(response)
                })
                .unwrap();
            send(&mut socket, json!({"type":"hello"}));
            let initial: Value =
                serde_json::from_str(&socket.read().unwrap().into_text().unwrap()).unwrap();
            assert_eq!(initial["type"], "heartbeat");
            let mut ids = BTreeMap::new();
            for _ in 0..3 {
                let frame: Value =
                    serde_json::from_str(&socket.read().unwrap().into_text().unwrap()).unwrap();
                assert!(frame.get("token").is_none());
                if frame["kind"] == "chat" {
                    assert_eq!(frame["after"], after);
                }
                if frame["kind"] == "presence" {
                    assert_eq!(frame["spaceId"], "space");
                    assert_eq!(frame["allMembers"], true);
                    assert!(frame.get("userIds").is_none());
                }
                let kind = frame["kind"].as_str().unwrap().to_owned();
                let id = frame["id"].as_str().unwrap().to_owned();
                send(&mut socket, json!({"type":"subscribed", "id":id}));
                ids.insert(kind, id);
            }
            (socket, ids)
        }
        fn ready(socket: &mut Socket, id: &str, cursor: &str) {
            send(
                socket,
                json!({"type":"event", "id":id, "event":{"type":"ready", "cursor":cursor}}),
            );
        }
        fn message(socket: &mut Socket, id: &str, seq: &str) {
            send(
                socket,
                json!({"type":"event", "id":id, "event":{
                    "type":"message.created", "seq":seq, "message":{
                        "id":format!("message-{seq}"), "channelId":"text", "seq":seq,
                        "clientMessageId":format!("client-{seq}"), "createdAt":"2026-10-03T00:00:00Z",
                        "author":{"id":"author", "name":"Author", "isGuest":false},
                        "content":{"version":1,"type":"text","text":seq}
                    }
                }}),
            );
        }
        fn reactions(socket: &mut Socket, id: &str, seq: &str) {
            send(
                socket,
                json!({"type":"event", "id":id, "event":{
                    "type":"message.reactions", "schemaVersion":1, "channelId":"text",
                    "seq":seq, "messageId":"message-38",
                    "reactions":[{"emoji":"👍", "authorIds":["author"]}]
                }}),
            );
        }
        fn attachments(socket: &mut Socket, id: &str, seq: &str) {
            send(
                socket,
                json!({"type":"event", "id":id, "event":{
                    "type":"message.attachments", "schemaVersion":1, "channelId":"text",
                    "seq":seq, "messageId":"message-41",
                    "attachments":[{"id":"asset", "kind":"video", "contentType":"video/mp4",
                        "name":"clip.mp4", "size":9, "status":"ready", "animated":true}, "junk"]
                }}),
            );
        }
        fn progress(socket: &mut Socket, id: &str, percent: Value) {
            send(
                socket,
                json!({"type":"event", "id":id, "event":{
                    "type":"attachment.progress", "channelId":"text", "messageId":"message-41",
                    "attachmentId":"asset", "percent":percent
                }}),
            );
        }
        fn embeds(socket: &mut Socket, id: &str, event: Value) {
            let mut event = event;
            for (key, value) in [
                ("type", json!("message.embeds")),
                ("channelId", json!("text")),
                ("messageId", json!("message-41")),
            ] {
                if event.get(key).is_none() {
                    event[key] = value;
                }
            }
            send(socket, json!({"type":"event", "id":id, "event":event}));
        }
        fn roster(socket: &mut Socket, id: &str, revision: u64) {
            send(
                socket,
                json!({"type":"event", "id":id, "event":{
                    "type":"snapshot", "revision":revision,
                    "participants":[{"id":"speaker", "name":format!("revision-{revision}"), "muted":false, "deafened":false}]
                }}),
            );
        }
        fn presence(socket: &mut Socket, id: &str) {
            send(
                socket,
                json!({"type":"event", "id":id, "event":{"type":"snapshot", "members":[{"userId":"author", "status":"online"}]}}),
            );
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (advance, advanced) = mpsc::channel();
        let server = thread::spawn(move || {
            let (mut old, ids) = accept(&listener, "37");
            ready(&mut old, &ids["chat"], "37");
            roster(&mut old, &ids["media"], 7);
            presence(&mut old, &ids["presence"]);
            advanced.recv_timeout(Duration::from_secs(5)).unwrap();
            send(&mut old, json!({"type":"migrating"}));
            let (stream, _) = listener.accept().unwrap();
            let _: Result<_, _> = tungstenite::accept_hdr(stream, |_: &Request, _: Response| {
                let mut response = ErrorResponse::new(None);
                *response.status_mut() = tungstenite::http::StatusCode::SERVICE_UNAVAILABLE;
                Err(response)
            });
            message(&mut old, &ids["chat"], "38");
            advanced.recv_timeout(Duration::from_secs(5)).unwrap();
            let (mut replacement, next_ids) = accept(&listener, "38");
            assert_eq!(ids, next_ids, "logical subscriptions survive the handoff");
            ready(&mut replacement, &ids["chat"], "38");
            roster(&mut replacement, &ids["media"], 6);
            presence(&mut replacement, &ids["presence"]);
            reactions(&mut old, &ids["chat"], "39");
            roster(&mut old, &ids["media"], 8);
            advanced.recv_timeout(Duration::from_secs(5)).unwrap();
            reactions(&mut replacement, &ids["chat"], "39");
            roster(&mut replacement, &ids["media"], 8);
            assert!(
                matches!(old.read(), Ok(WsMessage::Close(_))),
                "old closes only after replacement catches up"
            );
            message(&mut replacement, &ids["chat"], "40");
            advanced.recv_timeout(Duration::from_secs(5)).unwrap();
            send(&mut replacement, json!({"type":"migrating"}));
            let (mut last, last_ids) = accept(&listener, "40");
            assert_eq!(ids, last_ids);
            ready(&mut last, &ids["chat"], "40");
            roster(&mut last, &ids["media"], 8);
            presence(&mut last, &ids["presence"]);
            assert!(matches!(replacement.read(), Ok(WsMessage::Close(_))));
            message(&mut last, &ids["chat"], "41");
            progress(&mut last, &ids["chat"], json!("not a number"));
            progress(&mut last, &ids["chat"], json!(140.4));
            // Malformed or foreign cards are dropped without reconnecting.
            embeds(
                &mut last,
                &ids["chat"],
                json!({"schemaVersion":1, "revision":1, "embeds":"x"}),
            );
            embeds(
                &mut last,
                &ids["chat"],
                json!({"schemaVersion":2, "revision":1, "embeds":[]}),
            );
            embeds(
                &mut last,
                &ids["chat"],
                json!({"schemaVersion":1, "revision":0, "embeds":[]}),
            );
            embeds(
                &mut last,
                &ids["chat"],
                json!({"schemaVersion":1, "revision":1, "embeds":[], "channelId":"other"}),
            );
            embeds(
                &mut last,
                &ids["chat"],
                json!({"schemaVersion":1, "revision":1, "embeds":[], "messageId":7}),
            );
            embeds(
                &mut last,
                &ids["chat"],
                json!({"schemaVersion":1, "revision":2, "embeds":[
                    {"version":1, "url":"https://x.com/a", "site":{"name":"X", "domain":"x.com"},
                     "blocks":[{"type":"text", "text":"hello"}]},
                    {"version":2, "url":"https://x.com/b", "site":{"name":"X", "domain":"x.com"},
                     "blocks":[{"type":"text", "text":"future"}]}
                ]}),
            );
            attachments(&mut last, &ids["chat"], "42");
            assert!(
                matches!(last.read(), Ok(WsMessage::Close(_))),
                "stop closes promoted socket"
            );
        });
        let (events, incoming) = mpsc::channel();
        let control = spawn(
            &url::Url::parse(&format!("http://{address}")).unwrap(),
            Some("account-secret".into()),
            4,
            "text".into(),
            "37".into(),
            Some(("space".into(), Vec::new())),
            MediaWatch {
                epoch: 91,
                channels: vec![MediaChannel {
                    id: "voice".into(),
                    demo: false,
                }],
            },
            events,
        );
        // Ignore the initial Connecting status, then require uninterrupted live state.
        while !matches!(
            incoming.recv_timeout(Duration::from_secs(5)).unwrap(),
            GatewayEvent::Status { online: true, .. }
        ) {}
        advance.send(()).unwrap();
        let mut messages = vec![];
        let mut reactions = vec![];
        let mut rosters = vec![];
        let mut percents = vec![];
        let mut cards = vec![];
        loop {
            match incoming.recv_timeout(Duration::from_secs(5)).unwrap() {
                GatewayEvent::Message { message, .. } => {
                    let seq = message.seq.clone();
                    messages.push(seq.clone());
                    if seq == "38" || seq == "40" {
                        advance.send(()).unwrap();
                    }
                }
                GatewayEvent::VoiceRoster { participants, .. } => {
                    let name = participants[0].name.clone();
                    if name == "revision-8" {
                        advance.send(()).unwrap();
                    }
                    rosters.push(name);
                }
                GatewayEvent::Reactions { update, .. } => reactions.push(update.seq),
                GatewayEvent::AttachmentProgress {
                    attachment,
                    percent,
                    ..
                } => percents.push((attachment, percent)),
                GatewayEvent::Embeds { update, .. } => cards.push(*update),
                GatewayEvent::Attachments { update, .. } => {
                    assert_eq!(update.seq, "42");
                    assert_eq!(update.attachments.len(), 1, "malformed entries are skipped");
                    assert!(update.attachments[0].animated);
                    break;
                }
                GatewayEvent::Presence { .. } | GatewayEvent::Status { online: true, .. } => {}
                other => panic!("handoff must not disconnect/reset/resync: {other:?}"),
            }
        }
        assert_eq!(messages, ["38", "40", "41"]);
        assert_eq!(reactions, ["39"], "candidate replay is deduplicated");
        assert_eq!(rosters, ["revision-7", "revision-8"]);
        assert_eq!(
            percents,
            [("asset".to_owned(), 100)],
            "malformed progress is dropped without reconnecting"
        );
        assert_eq!(cards.len(), 1, "malformed card events are dropped");
        assert_eq!(
            (cards[0].message_id.as_str(), cards[0].revision),
            ("message-41", 2)
        );
        assert_eq!(cards[0].embeds.len(), 1, "malformed cards are skipped");
        control.stop();
        server.join().unwrap();
    }

    #[test]
    fn a_quiet_old_socket_does_not_hold_back_a_replacement_catching_up() {
        type Socket = tungstenite::WebSocket<std::net::TcpStream>;
        fn send(socket: &mut Socket, frame: Value) {
            socket
                .send(WsMessage::Text(frame.to_string().into()))
                .unwrap();
        }
        fn accept(listener: &TcpListener) -> (Socket, String) {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            send(&mut socket, json!({"type":"hello"}));
            let initial: Value =
                serde_json::from_str(&socket.read().unwrap().into_text().unwrap()).unwrap();
            assert_eq!(initial["type"], "heartbeat");
            let frame: Value =
                serde_json::from_str(&socket.read().unwrap().into_text().unwrap()).unwrap();
            let id = frame["id"].as_str().unwrap().to_owned();
            send(&mut socket, json!({"type":"subscribed", "id":id}));
            (socket, id)
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (advance, advanced) = mpsc::channel();
        let server = thread::spawn(move || {
            let (mut old, id) = accept(&listener);
            send(
                &mut old,
                json!({"type":"event", "id":id, "event":{"type":"ready", "cursor":"1"}}),
            );
            advanced.recv_timeout(Duration::from_secs(5)).unwrap();
            send(&mut old, json!({"type":"migrating"}));
            let (mut replacement, _) = accept(&listener);
            // The old socket stays quiet. Reading one frame per turn behind
            // its 200 ms read took about 8 s for these 40.
            let started = Instant::now();
            for _ in 0..40 {
                send(&mut replacement, json!({"type":"heartbeat"}));
            }
            send(
                &mut replacement,
                json!({"type":"event", "id":id, "event":{"type":"ready", "cursor":"1"}}),
            );
            assert!(matches!(old.read(), Ok(WsMessage::Close(_))));
            started.elapsed()
        });
        let (events, incoming) = mpsc::channel();
        let control = spawn(
            &url::Url::parse(&format!("http://{address}")).unwrap(),
            None,
            1,
            "text".into(),
            "1".into(),
            None,
            MediaWatch::default(),
            events,
        );
        while !matches!(
            incoming.recv_timeout(Duration::from_secs(5)).unwrap(),
            GatewayEvent::Status { online: true, .. }
        ) {}
        advance.send(()).unwrap();
        let handoff = server.join().unwrap();
        control.stop();
        assert!(handoff < Duration::from_secs(3), "handoff took {handoff:?}");
    }

    #[test]
    fn ended_presence_reconnects_and_subscribes_again() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let mut kinds = vec![];
            for attempt in 0..2 {
                let (stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut socket = tungstenite::accept(stream).unwrap();
                socket
                    .send(WsMessage::Text(json!({"type":"hello"}).to_string().into()))
                    .unwrap();
                let initial: Value =
                    serde_json::from_str(&socket.read().unwrap().into_text().unwrap()).unwrap();
                assert_eq!(initial["type"], "heartbeat");
                let mut presence = String::new();
                for _ in 0..2 {
                    let frame: Value =
                        serde_json::from_str(&socket.read().unwrap().into_text().unwrap()).unwrap();
                    kinds.push((attempt, frame["kind"].as_str().unwrap().to_owned()));
                    if frame["kind"] == "presence" {
                        presence = frame["id"].as_str().unwrap().to_owned();
                    }
                }
                if attempt == 0 {
                    socket
                        .send(WsMessage::Text(
                            json!({"type":"error","id":presence,"status":503,"error":"chat unavailable"})
                                .to_string()
                                .into(),
                        ))
                        .unwrap();
                }
            }
            kinds
        });
        let (events, incoming) = mpsc::channel();
        let control = spawn(
            &url::Url::parse(&format!("http://{address}")).unwrap(),
            Some("account-secret".into()),
            4,
            "text".into(),
            "37".into(),
            Some(("space".into(), Vec::new())),
            MediaWatch::default(),
            events,
        );
        let mut kinds = server.join().unwrap();
        kinds.sort();
        assert_eq!(
            kinds,
            [
                (0, "chat".to_owned()),
                (0, "presence".to_owned()),
                (1, "chat".to_owned()),
                (1, "presence".to_owned())
            ]
        );
        assert!(
            incoming.try_iter().any(|event| matches!(
                event,
                GatewayEvent::Status { online: false, ref detail, .. } if detail == "Reconnecting\u{2026}"
            )),
            "the ended presence is reported, not ignored"
        );
        control.stop();
    }

    #[test]
    fn rechunking_keeps_unchanged_subscriptions() {
        let ids: Vec<String> = (0..250).map(|k| format!("u{k}")).collect();
        let (first, unsubscribe, subscribe) = rechunk(&[], &ids);
        assert_eq!(first.len(), 3);
        assert!(unsubscribe.is_empty());
        assert_eq!(subscribe, [0, 1, 2]);
        // A page more fills the last chunk and adds two; the full ones stay.
        let more: Vec<String> = (0..520).map(|k| format!("u{k}")).collect();
        let (next, unsubscribe, subscribe) = rechunk(&first, &more);
        assert_eq!(next.len(), 4, "at most four subscriptions");
        assert_eq!((&next[0].0, &next[1].0), (&first[0].0, &first[1].0));
        assert_eq!(unsubscribe, [first[2].0.clone()]);
        assert_eq!(subscribe, [2, 3]);
        let (none, unsubscribe, subscribe) = rechunk(&next, &[]);
        assert!(none.is_empty() && subscribe.is_empty());
        assert_eq!(unsubscribe.len(), 4);
    }

    #[test]
    fn members_past_the_first_page_are_watched_by_id_and_follow_changes() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (step_tx, step) = mpsc::channel::<()>();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(8)))
                .unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            let send = |socket: &mut tungstenite::WebSocket<std::net::TcpStream>, frame: Value| {
                socket
                    .send(WsMessage::Text(frame.to_string().into()))
                    .unwrap()
            };
            send(&mut socket, json!({"type":"hello"}));
            let read = |socket: &mut tungstenite::WebSocket<std::net::TcpStream>| loop {
                let frame: Value =
                    serde_json::from_str(&socket.read().unwrap().into_text().unwrap()).unwrap();
                if frame["type"] != "heartbeat" && frame["type"] != "activity" {
                    return frame;
                }
            };
            let (mut chat, mut all, mut extras) = (None, None, Vec::new());
            while chat.is_none() || all.is_none() || extras.len() < 2 {
                let frame = read(&mut socket);
                match (frame["kind"].as_str(), frame.get("userIds")) {
                    (Some("chat"), _) => chat = Some(frame["id"].clone()),
                    (Some("presence"), None) => all = Some(frame["id"].clone()),
                    (Some("presence"), Some(ids)) => {
                        assert_eq!(frame["spaceId"], "space");
                        assert!(frame.get("allMembers").is_none());
                        extras.push((frame["id"].clone(), ids.as_array().unwrap().len()));
                    }
                    _ => panic!("unexpected {frame}"),
                }
            }
            assert_eq!(
                extras.iter().map(|(_, n)| *n).collect::<Vec<_>>(),
                [100, 50]
            );
            let snapshot = |id: &Value, user: &str| {
                json!({"type":"event","id":id,"event":{"type":"snapshot",
                    "members":[{"userId":user,"status":"online"}]}})
            };
            send(
                &mut socket,
                json!({"type":"event","id":all,"event":{"type":"snapshot","members":[]}}),
            );
            send(&mut socket, json!({"type":"subscribed","id":all}));
            send(&mut socket, json!({"type":"subscribed","id":chat}));
            send(&mut socket, snapshot(&extras[0].0, "u7"));
            step.recv().unwrap();
            // Only the second chunk went away: it alone is unsubscribed.
            let frame = read(&mut socket);
            assert_eq!(frame, json!({"type":"unsubscribe","id":extras[1].0}));
            // An ended subscription by id leaves the chat alone.
            send(
                &mut socket,
                json!({"type":"error","id":extras[0].0,"status":503}),
            );
            send(&mut socket, snapshot(&extras[0].0, "u8"));
            step.recv().unwrap();
        });
        let (events, incoming) = mpsc::channel();
        let control = spawn(
            &url::Url::parse(&format!("http://{address}")).unwrap(),
            Some("account-secret".into()),
            5,
            "text".into(),
            "1".into(),
            Some(("space".into(), Vec::new())),
            MediaWatch::default(),
            events,
        );
        let ids: Vec<String> = (0..150).map(|k| format!("u{k}")).collect();
        control.watch_extra(ids.clone());
        let extra = |incoming: &mpsc::Receiver<GatewayEvent>| loop {
            match incoming.recv_timeout(Duration::from_secs(10)).unwrap() {
                GatewayEvent::ExtraPresence {
                    generation,
                    space,
                    members,
                } => break (generation, space, members),
                GatewayEvent::Status {
                    online: false,
                    detail,
                    ..
                } if detail != "Connecting…" => {
                    panic!("went offline: {detail}")
                }
                _ => {}
            }
        };
        let (generation, space, members) = extra(&incoming);
        assert_eq!((generation, space.as_str()), (5, "space"));
        assert_eq!(members[0].user_id, "u7");
        control.watch_extra(ids[..100].to_vec());
        step_tx.send(()).unwrap();
        let (_, _, members) = extra(&incoming);
        assert_eq!(members[0].user_id, "u8");
        step_tx.send(()).unwrap();
        server.join().unwrap();
        control.stop();
    }

    #[test]
    fn local_gateway_uses_auth_header_resumes_cursor_does_not_echo_and_stops() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket =
                tungstenite::accept_hdr(stream, |request: &Request, response: Response| {
                    assert_eq!(request.uri().path(), "/api/chat/events");
                    assert!(
                        request.uri().query().is_none(),
                        "credentials and cursor stay out of URL"
                    );
                    assert_eq!(request.headers()["authorization"], "Bearer account-secret");
                    assert!(request.headers().get("x-caper-chat-token").is_none());
                    Ok(response)
                })
                .unwrap();
            socket
                .send(WsMessage::Text(
                    json!({"type":"hello","idleTimeoutSeconds":600,"serverTime":0})
                        .to_string()
                        .into(),
                ))
                .unwrap();
            let WsMessage::Text(initial) = socket.read().unwrap() else {
                panic!("expected initial heartbeat")
            };
            let initial: Value = serde_json::from_str(&initial).unwrap();
            assert_eq!(initial["type"], "heartbeat");
            let WsMessage::Text(subscribe) = socket.read().unwrap() else {
                panic!("expected subscription")
            };
            let subscribe: Value = serde_json::from_str(&subscribe).unwrap();
            assert_eq!(subscribe["after"], "37");
            assert_eq!(subscribe["embeds"], true, "asks for link previews");
            socket
                .send(WsMessage::Text(
                    json!({"type":"heartbeat"}).to_string().into(),
                ))
                .unwrap();
            socket
                .get_mut()
                .set_read_timeout(Some(Duration::from_millis(120)))
                .unwrap();
            assert!(
                matches!(socket.read(), Err(tungstenite::Error::Io(error)) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)),
                "server heartbeat receipt must not trigger an immediate client heartbeat"
            );
            socket
                .get_mut()
                .set_read_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            assert!(
                matches!(socket.read(), Ok(WsMessage::Close(_))),
                "stop must promptly close the socket"
            );
        });
        let (events, _) = mpsc::channel();
        let base = url::Url::parse(&format!("http://{address}/")).unwrap();
        let control = spawn(
            &base,
            Some("account-secret".into()),
            4,
            "channel-id".into(),
            "37".into(),
            None,
            MediaWatch::default(),
            events,
        );
        thread::sleep(Duration::from_millis(250));
        control.stop();
        server.join().unwrap();
    }

    #[test]
    fn call_events_advance_the_chat_cursor_like_other_sequenced_events() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        fn send(socket: &mut tungstenite::WebSocket<std::net::TcpStream>, frame: Value) {
            socket
                .send(WsMessage::Text(frame.to_string().into()))
                .unwrap();
        }
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            send(&mut socket, json!({"type":"hello"}));
            let WsMessage::Text(initial) = socket.read().unwrap() else {
                panic!("expected initial heartbeat")
            };
            assert_eq!(
                serde_json::from_str::<Value>(&initial).unwrap()["type"],
                "heartbeat"
            );
            let WsMessage::Text(subscribe) = socket.read().unwrap() else {
                panic!("expected subscription")
            };
            let id = serde_json::from_str::<Value>(&subscribe).unwrap()["id"].clone();
            send(&mut socket, json!({"type":"subscribed", "id":id}));
            send(
                &mut socket,
                json!({"type":"event", "id":id, "event":{"type":"ready", "cursor":"37"}}),
            );
            send(
                &mut socket,
                json!({"type":"event", "id":id, "event":{
                    "type":"message.call", "schemaVersion":1, "channelId":"text", "seq":"38",
                    "messageId":"record", "call":{"endedAt":"2026-11-30T21:42:00+00:00", "answered":true}
                }}),
            );
            // A replay of the same event is a duplicate, not a gap.
            send(
                &mut socket,
                json!({"type":"event", "id":id, "event":{
                    "type":"message.call", "schemaVersion":1, "channelId":"text", "seq":"38",
                    "messageId":"record", "call":{"endedAt":"2026-11-30T21:42:00+00:00", "answered":true}
                }}),
            );
            send(
                &mut socket,
                json!({"type":"event", "id":id, "event":{
                    "type":"message.created", "seq":"39", "message":{
                        "id":"after", "channelId":"text", "seq":"39",
                        "clientMessageId":"client-39", "createdAt":"2026-11-30T21:43:00Z",
                        "author":{"id":"author", "name":"Author", "isGuest":false},
                        "content":{"version":1,"type":"text","text":"hi"}
                    }
                }}),
            );
            let _ = socket.read();
        });
        let (events, incoming) = mpsc::channel();
        let control = spawn(
            &url::Url::parse(&format!("http://{address}")).unwrap(),
            Some("account-secret".into()),
            4,
            "text".into(),
            "37".into(),
            None,
            MediaWatch::default(),
            events,
        );
        let mut calls = vec![];
        loop {
            match incoming.recv_timeout(Duration::from_secs(5)).unwrap() {
                GatewayEvent::Call { update, .. } => {
                    assert_eq!(update.message_id, "record");
                    assert!(update.call.answered);
                    calls.push(update.seq);
                }
                GatewayEvent::Message { message, .. } => {
                    assert_eq!(message.seq, "39");
                    break;
                }
                GatewayEvent::Status { .. } => {}
                other => panic!("a call event must not resync: {other:?}"),
            }
        }
        assert_eq!(calls, ["38"]);
        control.stop();
        server.join().unwrap();
    }

    #[test]
    fn spectator_channels_share_one_authenticated_socket_and_reject_stale_or_revoked_events() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (release, released) = mpsc::channel();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut socket =
                tungstenite::accept_hdr(stream, |request: &Request, response: Response| {
                    assert_eq!(
                        request.headers()["authorization"],
                        "Bearer spectator-account"
                    );
                    assert!(request.uri().query().is_none());
                    Ok(response)
                })
                .unwrap();
            socket
                .send(WsMessage::Text(json!({"type":"hello"}).to_string().into()))
                .unwrap();
            let initial: Value =
                serde_json::from_str(&socket.read().unwrap().into_text().unwrap()).unwrap();
            assert_eq!(initial["type"], "heartbeat");
            let mut subscriptions = std::collections::BTreeMap::new();
            let mut chat = String::new();
            for _ in 0..25 {
                let frame: Value =
                    serde_json::from_str(&socket.read().unwrap().into_text().unwrap()).unwrap();
                assert_eq!(frame["type"], "subscribe");
                assert!(
                    frame.get("token").is_none(),
                    "Spectators must not carry participant capabilities"
                );
                if frame["kind"] == "chat" {
                    chat = frame["id"].as_str().unwrap().to_owned();
                } else {
                    assert_eq!(frame["kind"], "media");
                    subscriptions.insert(
                        frame["channelId"].as_str().unwrap_or("demo").to_owned(),
                        frame["id"].clone(),
                    );
                }
            }
            assert_eq!(subscriptions.len(), 24);
            assert!(subscriptions.contains_key("demo"));
            assert!(!subscriptions.contains_key("channel24"));
            let snapshot = |id: &Value, revision, name| {
                json!({"type":"event","id":id,"event":{
                    "type":"snapshot", "revision":revision, "participants":[{"id":"speaker", "name":name, "muted":false, "deafened":true, "own":name == "current"}]
                }})
            };
            for frame in [
                snapshot(&subscriptions["channel1"], 7, "current"),
                snapshot(&subscriptions["channel1"], 6, "old"),
                json!({"type":"error", "id":subscriptions["channel1"], "status":403}),
                snapshot(&subscriptions["channel1"], 8, "revoked"),
                snapshot(&subscriptions["demo"], 0, "public"),
                json!({"type":"subscribed", "id":chat}),
            ] {
                socket
                    .send(WsMessage::Text(frame.to_string().into()))
                    .unwrap();
            }
            released.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(
                matches!(socket.read(), Ok(WsMessage::Close(_))),
                "No extra subscriptions past the cap"
            );
        });
        let (events, incoming) = mpsc::channel();
        let control = spawn(
            &url::Url::parse(&format!("http://{address}")).unwrap(),
            Some("spectator-account".into()),
            4,
            "text-channel".into(),
            "0".into(),
            None,
            MediaWatch {
                epoch: 91,
                channels: (0..26)
                    .map(|index| MediaChannel {
                        id: format!("channel{index}"),
                        demo: index == 0,
                    })
                    .collect(),
            },
            events,
        );
        let mut rosters = vec![];
        let mut denied = vec![];
        loop {
            match incoming.recv_timeout(Duration::from_secs(5)).unwrap() {
                GatewayEvent::VoiceRoster {
                    generation,
                    channel,
                    participants,
                    session_started_at: _,
                } => {
                    assert_eq!(generation, 91);
                    rosters.push((channel, participants[0].name.clone(), participants[0].own));
                }
                GatewayEvent::VoiceUnavailable {
                    generation,
                    channel,
                    revoked,
                } => {
                    assert_eq!(generation, 91);
                    assert!(revoked);
                    denied.push(channel);
                }
                GatewayEvent::Status { online: true, .. } => break,
                _ => {}
            }
        }
        assert_eq!(
            rosters,
            vec![
                ("channel1".into(), "current".into(), true),
                ("channel0".into(), "public".into(), false)
            ]
        );
        assert_eq!(denied, vec!["channel1"]);
        control.stop();
        release.send(()).unwrap();
        server.join().unwrap();
    }

    /// The old socket ends while its replacement is still catching up: the
    /// rosters it fed are stale, so the client resets voice state and reports
    /// itself offline before reconnecting from the last applied cursor.
    #[test]
    fn old_socket_ending_mid_handoff_resets_media_and_goes_offline() {
        type Socket = tungstenite::WebSocket<std::net::TcpStream>;
        fn send(socket: &mut Socket, frame: Value) {
            socket
                .send(WsMessage::Text(frame.to_string().into()))
                .unwrap();
        }
        fn accept(listener: &TcpListener) -> (Socket, BTreeMap<String, (String, Value)>) {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            send(&mut socket, json!({"type":"hello"}));
            let initial: Value =
                serde_json::from_str(&socket.read().unwrap().into_text().unwrap()).unwrap();
            assert_eq!(initial["type"], "heartbeat");
            let mut ids = BTreeMap::new();
            for _ in 0..2 {
                let frame: Value =
                    serde_json::from_str(&socket.read().unwrap().into_text().unwrap()).unwrap();
                let kind = frame["kind"].as_str().unwrap().to_owned();
                let id = frame["id"].as_str().unwrap().to_owned();
                send(&mut socket, json!({"type":"subscribed", "id":id}));
                ids.insert(kind, (id, frame["after"].clone()));
            }
            (socket, ids)
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (advance, advanced) = mpsc::channel::<()>();
        let server = thread::spawn(move || {
            let (mut old, ids) = accept(&listener);
            let (chat, media) = (&ids["chat"].0, &ids["media"].0);
            send(
                &mut old,
                json!({"type":"event", "id":chat, "event":{"type":"ready", "cursor":"37"}}),
            );
            send(
                &mut old,
                json!({"type":"event", "id":media, "event":{"type":"snapshot", "revision":7,
                    "participants":[{"id":"speaker", "name":"Speaker", "muted":false, "deafened":false}]}}),
            );
            advanced.recv_timeout(Duration::from_secs(5)).unwrap();
            send(&mut old, json!({"type":"migrating"}));
            // Subscribed, but never ready: still catching up.
            let (mut candidate, _) = accept(&listener);
            drop(old);
            advanced.recv_timeout(Duration::from_secs(5)).unwrap();
            let _ = candidate.close(None);
            let (_reconnected, ids) = accept(&listener);
            assert_eq!(ids["chat"].1, "37", "resumes from the applied cursor");
            advanced.recv_timeout(Duration::from_secs(5)).unwrap();
        });
        let (events, incoming) = mpsc::channel();
        let control = spawn(
            &url::Url::parse(&format!("http://{address}")).unwrap(),
            Some("account".into()),
            4,
            "text".into(),
            "37".into(),
            None,
            MediaWatch {
                epoch: 91,
                channels: vec![MediaChannel {
                    id: "voice".into(),
                    demo: false,
                }],
            },
            events,
        );
        let next = || incoming.recv_timeout(Duration::from_secs(5)).unwrap();
        while !matches!(next(), GatewayEvent::VoiceRoster { .. }) {}
        advance.send(()).unwrap();
        let mut reset = false;
        loop {
            match next() {
                GatewayEvent::VoiceReset { generation } => {
                    assert_eq!(generation, 91);
                    reset = true;
                }
                GatewayEvent::Status { online: false, .. } if reset => break,
                GatewayEvent::Status { online: false, .. } => {
                    panic!("voice state must be reset as the socket ends")
                }
                GatewayEvent::Status { online: true, .. } => {}
                other => panic!("unexpected event mid-handoff: {other:?}"),
            }
        }
        advance.send(()).unwrap();
        while !matches!(next(), GatewayEvent::Status { online: true, .. }) {}
        advance.send(()).unwrap();
        control.stop();
        server.join().unwrap();
    }

    #[test]
    fn denied_upgrade_is_terminal() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let _: Result<_, _> = tungstenite::accept_hdr(stream, |_: &Request, _: Response| {
                let mut denied = ErrorResponse::new(Some("expired".into()));
                *denied.status_mut() = tungstenite::http::StatusCode::UNAUTHORIZED;
                Err(denied)
            });
        });
        let (events, incoming) = mpsc::channel();
        let base = url::Url::parse(&format!("http://{address}/")).unwrap();
        let _control = spawn(
            &base,
            Some("revoked".into()),
            9,
            "private".into(),
            "0".into(),
            None,
            MediaWatch::default(),
            events,
        );
        let denied =
            (0..3).find_map(
                |_| match incoming.recv_timeout(Duration::from_secs(1)).ok()? {
                    GatewayEvent::AccessDenied {
                        generation,
                        channel,
                        ..
                    } => Some((generation, channel)),
                    _ => None,
                },
            );
        assert_eq!(denied, Some((9, "private".into())));
        server.join().unwrap();
    }

    #[test]
    fn activity_after_idle_sends_prompt_activity_frame_without_waiting_for_heartbeat() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (idle_tx, idle_rx) = mpsc::channel::<()>();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            idle_rx.recv_timeout(Duration::from_secs(3)).unwrap();
            socket
                .send(WsMessage::Text(
                    json!({"type":"hello","idleTimeoutSeconds":600,"serverTime":0})
                        .to_string()
                        .into(),
                ))
                .unwrap();
            let initial: Value =
                serde_json::from_str(&socket.read().unwrap().into_text().unwrap()).unwrap();
            assert_eq!(initial["type"], "heartbeat");
            let subscribe: Value =
                serde_json::from_str(&socket.read().unwrap().into_text().unwrap()).unwrap();
            assert_eq!(subscribe["type"], "subscribe");
            let _ = ready_tx.send(());
            let activity: Value =
                serde_json::from_str(&socket.read().unwrap().into_text().unwrap()).unwrap();
            assert_eq!(activity["type"], "activity");
            assert!(activity["activityAgeMs"].as_u64().unwrap() < 2_000);
        });
        let (events, _incoming) = mpsc::channel();
        let base = url::Url::parse(&format!("http://{address}/")).unwrap();
        let control = spawn(
            &base,
            Some("account-secret".into()),
            1,
            "general".into(),
            "0".into(),
            None,
            MediaWatch::default(),
            events,
        );
        // Idle for a minute before hello, so the next activity is a return from
        // idle; steady activity waits for the regular heartbeat instead.
        *control.activity.lock().unwrap() =
            Instant::now().checked_sub(Duration::from_secs(60)).unwrap();
        idle_tx.send(()).unwrap();
        ready_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        control.activity();
        server.join().unwrap();
        control.stop();
    }
}
