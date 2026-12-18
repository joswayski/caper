//! Multiplexed application sessions. Connections are disposable; accepted commands
//! and current room/account state are not owned by a gateway process.
use super::*;
use crate::{AppState, Cloudflare, Config, account_token, presence::Presence};
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use futures_util::SinkExt;
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    sync::{Mutex, Weak},
};
use tokio::sync::mpsc;
use tower::ServiceExt;
use uuid::Uuid;

const MAX_SUBSCRIPTIONS: usize = 32;
const COMMAND_WINDOW_MS: i64 = 120_000;
/// Claims a command ID once, or returns the earlier claim. Hashed once.
static COMMAND_CLAIM: std::sync::LazyLock<redis::Script> = std::sync::LazyLock::new(|| {
    redis::Script::new(
        r#"
        local old=redis.call('GET',KEYS[1])
        if old then return old end
        redis.call('SET',KEYS[1],ARGV[1],'PX',ARGV[2])
        return ''
    "#,
    )
});
/// How long presence rides out failing broker or database checks with the last
/// known statuses before telling subscribers it is unavailable.
const PRESENCE_GRACE: Duration = Duration::from_secs(30);
/// How often a gateway reads every watched person's status. Published changes
/// arrive between sweeps; a sweep finds expired leases (people going offline).
const PRESENCE_SWEEP: Duration = Duration::from_secs(10);
/// How often a gateway reads every served account's newest notification.
/// New notifications are announced and read at once; this catches lost ones.
const NOTIFICATION_SWEEP: Duration = Duration::from_secs(15);

#[cfg(test)]
mod tests;

#[derive(Clone)]
pub(super) struct ChannelEvent {
    is_embeds: bool,
    seq: Option<i64>,
    /// Pre-signed (attachments + pictures) JSON for the `event` field, shared
    /// across all subscribers on this pod.
    json: Arc<str>,
    /// For a durable event, the access check all of this pod's subscribers
    /// share. Whichever receives the event first runs it; `Err(())` if it failed.
    access: SharedCell,
}

/// A subscribed account: its session hash and user.
type Subscriber = (Option<Vec<u8>>, Option<i64>);

/// Cached results of one batched durable-event access query.
type SharedResults = HashMap<Subscriber, (bool, Option<crate::spaces::ChannelAccess>)>;

/// Every subscriber's access for one durable event, from one query.
struct SharedCheck {
    /// When the query started.
    at: tokio::time::Instant,
    /// Cleared once older than `EPHEMERAL_RECHECK` so idle broadcast ring slots
    /// never pin historical subscriber maps in memory.
    results: Mutex<Option<SharedResults>>,
}

pub(super) struct ChannelFeed {
    events: broadcast::Sender<ChannelEvent>,
    /// Separate broadcast channel for high-frequency ephemeral frames (typing,
    /// upload progress, embeds) so typing storms can never evict durable events
    /// and force unnecessary Postgres replays.
    ephemeral_events: broadcast::Sender<ChannelEvent>,
    head: watch::Sender<i64>,
    registered: watch::Sender<bool>,
    /// Accounts subscribed on this pod, with how many subscriptions each
    /// holds, so a durable event rechecks all of them in one query.
    subscribers: Mutex<HashMap<Subscriber, usize>>,
    /// The shared check typing and upload progress reuse for a second, and
    /// when it started.
    ephemeral: Mutex<Option<(tokio::time::Instant, SharedCell)>>,
    /// The shared check idle 10s periodic rechecks reuse across all subscribers
    /// on this pod, collapsing N individual queries into 1 batched query.
    periodic: Mutex<Option<(tokio::time::Instant, SharedCell)>>,
    /// Weak refs to recent durable-event checks so expired subscriber maps are
    /// freed without waiting for the 256-slot broadcast ring to wrap.
    recent_checks: Mutex<VecDeque<WeakSharedCell>>,
}

type SharedCell = Arc<tokio::sync::OnceCell<Result<SharedCheck, ()>>>;
type WeakSharedCell = Weak<tokio::sync::OnceCell<Result<SharedCheck, ()>>>;

/// Reuse a shared periodic access batch across subscribers waking within 5s.
const PERIODIC_RECHECK: Duration = Duration::from_secs(5);

impl ChannelFeed {
    /// A shared check for ephemeral events: one query a second for all of
    /// this pod's subscribers, rather than one per subscriber.
    fn ephemeral_check(&self) -> SharedCell {
        let mut current = self.ephemeral.lock().unwrap();
        match &*current {
            Some((at, cell)) if at.elapsed() < EPHEMERAL_RECHECK => cell.clone(),
            _ => {
                let cell = SharedCell::default();
                *current = Some((tokio::time::Instant::now(), cell.clone()));
                cell
            }
        }
    }

    /// A shared check for idle 10s rechecks: collapses all idle subscribers on
    /// this pod into one batched `subscribers_channel_access_info` query.
    fn periodic_check(&self) -> SharedCell {
        let mut current = self.periodic.lock().unwrap();
        match &*current {
            Some((at, cell)) if at.elapsed() < PERIODIC_RECHECK => cell.clone(),
            _ => {
                let cell = SharedCell::default();
                *current = Some((tokio::time::Instant::now(), cell.clone()));
                cell
            }
        }
    }

    /// Frees expired `SharedCheck` subscriber maps so idle channels do not
    /// retain dead access tables inside the broadcast ring buffer.
    fn prune_expired_checks(&self) {
        {
            let mut ephemeral = self.ephemeral.lock().unwrap();
            if ephemeral
                .as_ref()
                .is_some_and(|(at, _)| at.elapsed() >= EPHEMERAL_RECHECK)
            {
                *ephemeral = None;
            }
        }
        {
            let mut periodic = self.periodic.lock().unwrap();
            if periodic
                .as_ref()
                .is_some_and(|(at, _)| at.elapsed() >= PERIODIC_RECHECK)
            {
                *periodic = None;
            }
        }
        let mut recent = self.recent_checks.lock().unwrap();
        recent.retain(|weak| {
            let Some(cell) = weak.upgrade() else {
                return false;
            };
            match cell.get() {
                Some(Err(())) => false,
                Some(Ok(shared)) if shared.at.elapsed() >= EPHEMERAL_RECHECK => {
                    *shared.results.lock().unwrap() = None;
                    false
                }
                None | Some(Ok(_)) => true,
            }
        });
    }

    /// Counts `identity` among this feed's subscribers until the guard drops.
    fn enroll(&self, identity: &Identity) -> Enrolled<'_> {
        let key = (identity.hash.clone(), identity.user);
        *self
            .subscribers
            .lock()
            .unwrap()
            .entry(key.clone())
            .or_default() += 1;
        Enrolled { feed: self, key }
    }
}

/// One subscription counted in its feed's shared durable-event checks.
struct Enrolled<'a> {
    feed: &'a ChannelFeed,
    key: Subscriber,
}

impl Enrolled<'_> {
    /// `Identity::check_channel` for a durable event, called as it arrives
    /// (or for ephemeral events, with `ChannelFeed::ephemeral_check`).
    /// The first subscriber to receive the event checks every account
    /// subscribed on this pod in one query, and the rest reuse its answer.
    /// That query starts after the event was sent, so it sees any access
    /// revoked before then. A subscriber that reaches the event a second or
    /// more after the query started checks alone, as does every subscriber
    /// if the shared query failed. Returns the access and when its check
    /// started.
    async fn check_durable(
        &self,
        check: &tokio::sync::OnceCell<Result<SharedCheck, ()>>,
        max_age: Duration,
        state: &Gateway,
        identity: &Identity,
        channel: &str,
    ) -> Result<(crate::spaces::ChannelAccess, tokio::time::Instant), ApiError> {
        let arrived = tokio::time::Instant::now();
        let shared = check
            .get_or_init(|| async {
                let subscribers: Vec<Subscriber> = self
                    .feed
                    .subscribers
                    .lock()
                    .unwrap()
                    .keys()
                    .cloned()
                    .collect();
                let at = tokio::time::Instant::now();
                let results = crate::spaces::subscribers_channel_access_info(
                    &state.chat.pool,
                    channel,
                    &subscribers,
                )
                .await
                .map_err(|_| ())?;
                Ok(SharedCheck {
                    at,
                    results: Mutex::new(Some(subscribers.into_iter().zip(results).collect())),
                })
            })
            .await;
        match shared {
            // Never fall back to N individual DB queries when the shared batch
            // query itself failed: propagate 503 directly to prevent a herd.
            Err(()) => Err(chat::unavailable()),
            Ok(shared) if arrived.saturating_duration_since(shared.at) < max_age => {
                let cached = shared
                    .results
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|map| map.get(&self.key).cloned());
                if let Some((session, access)) = cached {
                    standing(session, access).map(|access| (access, shared.at))
                } else {
                    let at = tokio::time::Instant::now();
                    let access = identity.check_channel(state, channel).await?;
                    Ok((access, at))
                }
            }
            Ok(_) => {
                let at = tokio::time::Instant::now();
                let access = identity.check_channel(state, channel).await?;
                Ok((access, at))
            }
        }
    }
}

impl Drop for Enrolled<'_> {
    fn drop(&mut self) {
        let mut subscribers = self.feed.subscribers.lock().unwrap();
        if let Some(count) = subscribers.get_mut(&self.key) {
            *count -= 1;
            if *count == 0 {
                subscribers.remove(&self.key);
            }
        }
    }
}

struct PersonFeed {
    /// Pre-serialized JSON for this person's presence status (`None` until first read).
    value: watch::Sender<Option<Arc<str>>>,
}

struct NotificationFeed {
    head: watch::Sender<i64>,
    /// Bumped when the account's inbox changed without a new notification.
    inbox: watch::Sender<u64>,
}

/// One voice room's watchers on this pod. A single task reads the room once
/// per change, and every ten seconds in case a change notice was lost, and
/// checks every watcher's access in one query when the room changed. Rooms
/// are watched from every voice channel in a space, so watchers no longer
/// read the room and check access each on their own.
struct RoomFeed {
    /// The latest read: `None` until the first, `Err` while reads fail.
    value: watch::Sender<Option<Result<RoomRead, ()>>>,
    /// Watching account sessions, with how many subscriptions each holds.
    sessions: Mutex<HashMap<Vec<u8>, usize>>,
    /// Wakes `read_room` immediately when the last watcher drops.
    wake: tokio::sync::Notify,
}

#[derive(Clone)]
struct RoomRead {
    registry: Arc<crate::Registry>,
    /// The sessions the read's access check covered, and whether each may
    /// still watch. Sessions that started watching later check alone.
    access: Arc<HashMap<Vec<u8>, bool>>,
    /// Lazily serialized & pre-signed `public_snapshot` event JSON shared by
    /// all call participants watching this room revision.
    public_snapshot: Arc<std::sync::OnceLock<Arc<str>>>,
    /// Lazily serialized & pre-signed `presence_snapshot(registry, None)` event
    /// JSON shared by all sidebar voice watchers who are not seated in this call.
    presence_snapshot: Arc<std::sync::OnceLock<Arc<str>>>,
}

impl RoomRead {
    /// Returns a pre-signed `snapshot` event JSON for a sidebar voice watcher.
    /// Viewers who are not seated in the room (the vast majority of sidebar
    /// watchers) share one lazily serialized & picture-signed `Arc<str>` per
    /// room revision; a seated participant's other devices still get `own: true`.
    fn presence_snapshot_for(
        &self,
        viewer: Option<i64>,
        cdn: Option<&crate::assets::CdnSigner>,
    ) -> Arc<str> {
        let is_participant = viewer.is_some_and(|user| {
            self.registry
                .participants
                .values()
                .any(|p| p.monitor.is_none() && p.user_id == Some(user))
        });
        if !is_participant {
            return self
                .presence_snapshot
                .get_or_init(|| {
                    let mut value = crate::presence_snapshot(&self.registry, None);
                    value["type"] = json!("snapshot");
                    let signed = crate::pictures::sign_frame(value, cdn);
                    Arc::from(signed.to_string())
                })
                .clone();
        }
        let mut value = crate::presence_snapshot(&self.registry, viewer);
        value["type"] = json!("snapshot");
        let signed = crate::pictures::sign_frame(value, cdn);
        Arc::from(signed.to_string())
    }
}

/// A media subscription's place among its room's watchers.
struct RoomWatcher {
    feed: Arc<RoomFeed>,
    session: Vec<u8>,
}

impl Drop for RoomWatcher {
    fn drop(&mut self) {
        let empty = {
            let mut sessions = self.feed.sessions.lock().unwrap();
            if let Some(count) = sessions.get_mut(&self.session) {
                *count -= 1;
                if *count == 0 {
                    sessions.remove(&self.session);
                }
            }
            sessions.is_empty()
        };
        if empty {
            self.feed.wake.notify_one();
        }
    }
}

/// Reads `room` for its watchers until none is left.
async fn read_room(app: Arc<Application>, channel: String, room: AppState, feed: Arc<RoomFeed>) {
    // Listen before the first read, so no change falls between them.
    let mut updates = room.room_updates();
    let mut repair = delayed_interval(Duration::from_secs(60));
    let mut published: Option<u64> = None;
    loop {
        match room.read(|registry| Ok(Arc::new(registry.clone()))).await {
            Ok(registry) if published != Some(registry.revision) => {
                let sessions: Vec<Vec<u8>> =
                    feed.sessions.lock().unwrap().keys().cloned().collect();
                let allowed = match &room.database {
                    _ if sessions.is_empty() => Some(std::collections::HashSet::new()),
                    Some(pool) => crate::spaces::media_participants(pool, &channel, &sessions)
                        .await
                        .ok(),
                    None => None,
                };
                if let Some(allowed) = allowed {
                    let access = sessions
                        .into_iter()
                        .map(|session| {
                            let may = allowed.contains(&session);
                            (session, may)
                        })
                        .collect();
                    published = Some(registry.revision);
                    feed.value.send_replace(Some(Ok(RoomRead {
                        registry,
                        access: Arc::new(access),
                        public_snapshot: Arc::new(std::sync::OnceLock::new()),
                        presence_snapshot: Arc::new(std::sync::OnceLock::new()),
                    })));
                } else {
                    published = None;
                    feed.value.send_replace(Some(Err(())));
                }
            }
            Ok(_) => {}
            Err(_) => {
                published = None;
                feed.value.send_replace(Some(Err(())));
            }
        }
        tokio::select! {
            _ = updates.changed() => {},
            () = feed.wake.notified() => {},
            _ = repair.tick() => {},
            () = tokio::time::sleep(Duration::from_secs(2)), if published.is_none() => {},
        }
        // Stop once nobody watches, under the lock new watchers join under.
        let mut rooms = app.rooms.lock().unwrap();
        if feed.value.receiver_count() == 0 {
            if rooms.get(&channel).is_some_and(|f| Arc::ptr_eq(f, &feed)) {
                rooms.remove(&channel);
            }
            return;
        }
    }
}

/// Profile and space changes for one signed-in account's sockets on this pod.
struct ProfileFeed {
    events: broadcast::Sender<Arc<str>>,
}

/// Pod-wide broadcast of user external IDs whose `PersonFeed` value changed,
/// replacing up to 200 boxed `unfold` streams per idle `presence_subscription`.
struct PresenceUpdates(broadcast::Sender<Arc<str>>);

impl Default for PresenceUpdates {
    fn default() -> Self {
        Self(broadcast::channel(2048).0)
    }
}

struct SessionBatch {
    queried: std::collections::HashSet<Vec<u8>>,
    valid: HashMap<Vec<u8>, i64>,
}

type SessionBatchCell = Arc<tokio::sync::OnceCell<Result<SessionBatch, ()>>>;

const SESSION_RECHECK: Duration = Duration::from_secs(5);

struct SpaceRosterBatch {
    queried_users: std::collections::HashSet<i64>,
    allowed_users: std::collections::HashSet<i64>,
    roster: Arc<Vec<String>>,
}

type SpaceRosterCell = Arc<tokio::sync::OnceCell<Result<Option<SpaceRosterBatch>, ()>>>;

struct CachedRosterSnapshot {
    roster: Vec<String>,
    epoch: u64,
    digest: [u8; 32],
    frame: Arc<str>,
}

/// Shared `all_members` space roster check: collapses N viewers watching the
/// same space on this pod into one Postgres query per `PERIODIC_RECHECK`, and
/// shares the serialized presence snapshot across all viewers of that space.
#[derive(Default)]
struct SpaceRosterFeed {
    viewers: Mutex<HashMap<i64, usize>>,
    batch: Mutex<Option<(tokio::time::Instant, SpaceRosterCell)>>,
    snapshot: Mutex<Option<CachedRosterSnapshot>>,
}

impl SpaceRosterFeed {
    fn current_batch(&self) -> SpaceRosterCell {
        let mut current = self.batch.lock().unwrap();
        match &*current {
            Some((at, cell)) if at.elapsed() < PERIODIC_RECHECK => cell.clone(),
            _ => {
                let cell = SpaceRosterCell::default();
                *current = Some((tokio::time::Instant::now(), cell.clone()));
                cell
            }
        }
    }

    fn prune_expired(&self) {
        let mut current = self.batch.lock().unwrap();
        if current
            .as_ref()
            .is_some_and(|(at, _)| at.elapsed() >= PERIODIC_RECHECK)
        {
            *current = None;
        }
    }
}

struct SpaceRosterGuard {
    feed: Arc<SpaceRosterFeed>,
    user: i64,
}

impl Drop for SpaceRosterGuard {
    fn drop(&mut self) {
        let mut viewers = self.feed.viewers.lock().unwrap();
        if let Some(count) = viewers.get_mut(&self.user) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                viewers.remove(&self.user);
            }
        }
    }
}

struct SessionGuard<'a> {
    app: &'a Application,
    hash: Option<Vec<u8>>,
}

impl Drop for SessionGuard<'_> {
    fn drop(&mut self) {
        if let Some(hash) = &self.hash {
            let mut active = self.app.active_sessions.lock().unwrap();
            if let Some(count) = active.get_mut(hash) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    active.remove(hash);
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Application {
    state: Option<AppState>,
    /// Built from `state` on first command, not per typing pulse or media call.
    router: std::sync::OnceLock<axum::Router>,
    presence: Option<Presence>,
    broker: Mutex<Option<redis::aio::MultiplexedConnection>>,
    idle_seconds: u64,
    channels: Mutex<HashMap<String, Arc<ChannelFeed>>>,
    /// Newly created or unregistered channel IDs awaiting pub/sub `SUBSCRIBE`,
    /// drained on `interests.notified()` to avoid O(C) topic set rebuilds.
    pending_channels: Mutex<std::collections::HashSet<String>>,
    people: Mutex<HashMap<String, Arc<PersonFeed>>>,
    presence_updates: PresenceUpdates,
    presence_epoch: std::sync::atomic::AtomicU64,
    space_rosters: Mutex<HashMap<String, Arc<SpaceRosterFeed>>>,
    active_sessions: Mutex<HashMap<Vec<u8>, usize>>,
    session_check: Mutex<Option<(tokio::time::Instant, SessionBatchCell)>>,
    notifications: Mutex<HashMap<i64, Arc<NotificationFeed>>>,
    profiles: Mutex<HashMap<i64, Arc<ProfileFeed>>>,
    rooms: Mutex<HashMap<String, Arc<RoomFeed>>>,
    pub(super) interests: tokio::sync::Notify,
    /// Watched people whose status changed since the presence task last ran.
    presence_changes: Mutex<std::collections::HashSet<String>>,
    /// Set when published changes may have been missed, for a full sweep.
    presence_resync: std::sync::atomic::AtomicBool,
    presence_wake: tokio::sync::Notify,
    /// Accounts served here with notifications created since the last read.
    notification_changes: Mutex<std::collections::HashSet<i64>>,
    /// Set when announcements may have been missed, for a full read.
    notifications_resync: std::sync::atomic::AtomicBool,
    notifications_wake: tokio::sync::Notify,
}

impl Application {
    pub(super) async fn from_env(chat: &Chat, env: &RuntimeEnvironment) -> Result<Self, String> {
        let idle_seconds = env
            .get("PRESENCE_IDLE_TIMEOUT_SECONDS")
            .unwrap_or_else(|| "600".into())
            .parse::<u64>()
            .ok()
            .filter(|v| (1..=86400).contains(v))
            .ok_or("PRESENCE_IDLE_TIMEOUT_SECONDS must be between 1 and 86400")?;
        let mut state = AppState::with_database(
            Config::from_env(env)?,
            Arc::new(Cloudflare::new()),
            Some(chat.pool.clone()),
        );
        state.enable_shared_media(env).await?;
        state.chat = Some(chat.clone());
        let presence = Presence::new(&chat.broker, Duration::from_secs(idle_seconds))
            .await
            .map_err(|_| "could not initialize shared presence")?;
        let broker = Self::connect(chat)
            .await
            .map_err(|_| "could not connect application gateway")?;
        Ok(Self {
            state: Some(state),
            presence: Some(presence),
            broker: Mutex::new(Some(broker)),
            idle_seconds,
            ..Self::default()
        })
    }

    pub(super) fn media_ready(&self) -> bool {
        self.state.as_ref().is_none_or(AppState::media_store_ready)
    }

    async fn connect(chat: &Chat) -> Result<redis::aio::MultiplexedConnection, redis::RedisError> {
        chat.broker
            .get_multiplexed_async_connection_with_config(
                &redis::AsyncConnectionConfig::new()
                    .set_connection_timeout(Duration::from_secs(3))
                    .set_response_timeout(Duration::from_secs(3)),
            )
            .await
    }

    pub(super) fn ready_channel(&self, id: &str) -> Option<Arc<ChannelFeed>> {
        self.channels
            .lock()
            .unwrap()
            .get(id)
            .filter(|feed| *feed.registered.borrow())
            .cloned()
    }

    pub(super) fn channel(&self, id: &str) -> Arc<ChannelFeed> {
        let mut inserted = false;
        let feed = self
            .channels
            .lock()
            .unwrap()
            .entry(id.into())
            .or_insert_with(|| {
                inserted = true;
                Arc::new(ChannelFeed {
                    events: broadcast::channel(256).0,
                    ephemeral_events: broadcast::channel(32).0,
                    head: watch::channel(-1).0,
                    registered: watch::channel(false).0,
                    subscribers: Mutex::default(),
                    ephemeral: Mutex::default(),
                    periodic: Mutex::default(),
                    recent_checks: Mutex::default(),
                })
            })
            .clone();
        if inserted || !*feed.registered.borrow() {
            self.pending_channels.lock().unwrap().insert(id.to_owned());
            self.interests.notify_one();
        }
        feed
    }

    /// Drains newly interested channel IDs so the pub/sub loop can subscribe
    /// only the delta instead of rebuilding all `2 * C` topic strings.
    pub(super) fn take_pending_channels(&self) -> Vec<String> {
        self.pending_channels.lock().unwrap().drain().collect()
    }

    /// Marks the given channel IDs as registered once subscribed in Valkey.
    pub(super) fn mark_registered(&self, channel_ids: &[String]) {
        let channels = self.channels.lock().unwrap();
        for id in channel_ids {
            if let Some(feed) = channels.get(id) {
                feed.registered.send_if_modified(|old| {
                    if *old {
                        false
                    } else {
                        *old = true;
                        true
                    }
                });
            }
        }
    }

    pub(super) fn topics(&self) -> std::collections::HashSet<String> {
        self.channels
            .lock()
            .unwrap()
            .keys()
            .flat_map(|id| {
                [
                    format!("{}:{id}", chat::TOPIC),
                    format!("{}:{id}", chat::TYPING_TOPIC),
                ]
            })
            .collect()
    }

    pub(super) fn registered(&self, topics: &std::collections::HashSet<String>) {
        for (id, feed) in self.channels.lock().unwrap().iter() {
            let ready = topics.contains(&format!("{}:{id}", chat::TOPIC));
            feed.registered.send_if_modified(|old| {
                if *old == ready {
                    false
                } else {
                    *old = ready;
                    true
                }
            });
        }
    }

    fn person(&self, id: &str) -> Arc<PersonFeed> {
        let (feed, was_empty) = {
            let mut people = self.people.lock().unwrap();
            let was_empty = people.is_empty();
            let feed = people
                .entry(id.into())
                .or_insert_with(|| {
                    Arc::new(PersonFeed {
                        value: watch::channel(None).0,
                    })
                })
                .clone();
            (feed, was_empty)
        };
        if was_empty {
            self.presence_wake.notify_one();
        }
        feed
    }

    fn notifications(&self, user: i64) -> Arc<NotificationFeed> {
        let (feed, was_empty) = {
            let mut notifications = self.notifications.lock().unwrap();
            let was_empty = notifications.is_empty();
            let feed = notifications
                .entry(user)
                .or_insert_with(|| {
                    Arc::new(NotificationFeed {
                        head: watch::channel(-1).0,
                        inbox: watch::channel(0).0,
                    })
                })
                .clone();
            (feed, was_empty)
        };
        if was_empty {
            self.notifications_wake.notify_one();
        }
        feed
    }

    /// Joins `channel`'s voice room watchers on this pod as `session`,
    /// starting the room's reader for the first.
    fn watch_room(
        self: &Arc<Self>,
        channel: &str,
        room: &AppState,
        session: Vec<u8>,
    ) -> (RoomWatcher, watch::Receiver<Option<Result<RoomRead, ()>>>) {
        let mut rooms = self.rooms.lock().unwrap();
        let feed = match rooms.get(channel) {
            Some(feed) => feed.clone(),
            None => {
                let feed = Arc::new(RoomFeed {
                    value: watch::channel(None).0,
                    sessions: Mutex::default(),
                    wake: tokio::sync::Notify::new(),
                });
                rooms.insert(channel.to_owned(), feed.clone());
                tokio::spawn(read_room(
                    self.clone(),
                    channel.to_owned(),
                    room.clone(),
                    feed.clone(),
                ));
                feed
            }
        };
        *feed
            .sessions
            .lock()
            .unwrap()
            .entry(session.clone())
            .or_default() += 1;
        let reads = feed.value.subscribe();
        (RoomWatcher { feed, session }, reads)
    }

    fn profiles(&self, user: i64) -> Arc<ProfileFeed> {
        let mut feeds = self.profiles.lock().unwrap();
        feeds
            .entry(user)
            .or_insert_with(|| {
                Arc::new(ProfileFeed {
                    events: broadcast::channel(128).0,
                })
            })
            .clone()
    }

    /// One published change to the local sockets of the accounts allowed to
    /// see it (`profiles::account_audience`, or a space's members).
    pub(super) fn dispatch_profiles(
        &self,
        update: &Value,
        signer: Option<&crate::assets::CdnSigner>,
    ) {
        let Some(audience) = update["audience"].as_array() else {
            return;
        };
        let targets: Vec<Arc<ProfileFeed>> = {
            let feeds = self.profiles.lock().unwrap();
            audience
                .iter()
                .filter_map(Value::as_i64)
                .filter_map(|user| feeds.get(&user).cloned())
                .filter(|feed| feed.events.receiver_count() > 0)
                .collect()
        };
        if targets.is_empty() {
            return;
        }
        let signed = crate::pictures::sign_frame(update["event"].clone(), signer);
        let json: Arc<str> = signed.to_string().into();
        for feed in targets {
            let _ = feed.events.send(json.clone());
        }
    }

    /// A published presence change. Only people this gateway watches are read
    /// again; everyone else's change costs a lookup.
    pub(super) fn presence_changed(&self, user: &str) {
        if !self.people.lock().unwrap().contains_key(user) {
            return;
        }
        self.presence_changes
            .lock()
            .unwrap()
            .insert(user.to_owned());
        self.presence_wake.notify_one();
    }

    /// Accounts announced on `push::NOTIFICATIONS_TOPIC`. Only accounts with
    /// a notification feed on this gateway are read.
    pub(super) fn notifications_created(&self, users: impl Iterator<Item = i64>) {
        let served: Vec<i64> = {
            let feeds = self.notifications.lock().unwrap();
            users.filter(|user| feeds.contains_key(user)).collect()
        };
        if served.is_empty() {
            return;
        }
        self.notification_changes.lock().unwrap().extend(served);
        self.notifications_wake.notify_one();
    }

    /// Accounts announced by `push::inbox_changed`: each subscription of a
    /// served account sends `inbox.changed`.
    pub(super) fn inbox_changed(&self, users: impl Iterator<Item = i64>) {
        let feeds = self.notifications.lock().unwrap();
        for user in users {
            if let Some(feed) = feeds.get(&user) {
                feed.inbox
                    .send_modify(|count| *count = count.wrapping_add(1));
            }
        }
    }

    /// Like `presence_resync`, for notification announcements.
    pub(super) fn notifications_resync(&self) {
        self.notifications_resync
            .store(true, std::sync::atomic::Ordering::Release);
        self.notifications_wake.notify_one();
    }

    /// The change subscription (re)started: changes published before it may be
    /// lost, so read every watched person again now.
    pub(super) fn presence_resync(&self) {
        self.presence_resync
            .store(true, std::sync::atomic::Ordering::Release);
        self.presence_wake.notify_one();
    }

    fn enroll_session(&self, hash: Option<&[u8]>) -> SessionGuard<'_> {
        let hash = hash.map(|h| {
            let key = h.to_vec();
            *self
                .active_sessions
                .lock()
                .unwrap()
                .entry(key.clone())
                .or_default() += 1;
            key
        });
        SessionGuard { app: self, hash }
    }

    fn session_batch_cell(&self) -> SessionBatchCell {
        let mut current = self.session_check.lock().unwrap();
        match &*current {
            Some((at, cell)) if at.elapsed() < SESSION_RECHECK => cell.clone(),
            _ => {
                let cell = SessionBatchCell::default();
                *current = Some((tokio::time::Instant::now(), cell.clone()));
                cell
            }
        }
    }

    fn space_roster(&self, space: &str, user: i64) -> SpaceRosterGuard {
        let feed = self
            .space_rosters
            .lock()
            .unwrap()
            .entry(space.to_owned())
            .or_default()
            .clone();
        *feed.viewers.lock().unwrap().entry(user).or_default() += 1;
        SpaceRosterGuard { feed, user }
    }

    fn update_people(&self, values: Vec<Value>) {
        let feeds = self.people.lock().unwrap();
        let mut any_changed = false;
        let mut changed_ids = Vec::new();
        for value in values {
            if let Some(id) = value["userId"].as_str()
                && let Some(feed) = feeds.get(id)
            {
                let encoded: Arc<str> = value.to_string().into();
                let changed = feed.value.send_if_modified(|old| {
                    if old.as_deref() == Some(&*encoded) {
                        false
                    } else {
                        *old = Some(encoded.clone());
                        true
                    }
                });
                if changed {
                    any_changed = true;
                    changed_ids.push(Arc::<str>::from(id));
                }
            }
        }
        drop(feeds);
        if any_changed {
            self.presence_epoch
                .fetch_add(1, std::sync::atomic::Ordering::Release);
            for id in changed_ids {
                let _ = self.presence_updates.0.send(id);
            }
        }
    }

    /// Dispatches a raw Valkey pub/sub payload, using the topic channel suffix
    /// to skip JSON parsing when no local subscriber is listening, and avoiding
    /// `Value` round-trips for ephemeral frames without picture assets.
    pub(super) fn dispatch_raw(
        &self,
        topic: &str,
        text: &str,
        signer: Option<&crate::assets::CdnSigner>,
    ) {
        let typing_channel = topic
            .strip_prefix(chat::TYPING_TOPIC)
            .and_then(|rest| rest.strip_prefix(':'));
        let event_channel = if typing_channel.is_none() {
            topic
                .strip_prefix(chat::TOPIC)
                .and_then(|rest| rest.strip_prefix(':'))
        } else {
            None
        };
        let Some(channel_id) = typing_channel.or(event_channel) else {
            // Legacy untagged topic fallback (rolling deploys from older API pods).
            if let Ok(event) = serde_json::from_str::<Value>(text) {
                self.dispatch(event, signer);
            }
            return;
        };
        let Some(feed) = self.channels.lock().unwrap().get(channel_id).cloned() else {
            return;
        };
        if typing_channel.is_some() {
            if feed.ephemeral_events.receiver_count() == 0 {
                return;
            }
            if signer.is_none() || !crate::pictures::mentioned(text.as_bytes()) {
                let _ = feed.ephemeral_events.send(ChannelEvent {
                    is_embeds: false,
                    seq: None,
                    json: Arc::from(text),
                    access: Arc::default(),
                });
                return;
            }
        } else {
            let durable_subs = feed.events.receiver_count();
            let ephemeral_subs = feed.ephemeral_events.receiver_count();
            if durable_subs == 0 && ephemeral_subs == 0 {
                return;
            }
            #[derive(Deserialize)]
            struct EventHeader<'a> {
                #[serde(rename = "type")]
                kind: &'a str,
            }
            if let Ok(header) = serde_json::from_str::<EventHeader<'_>>(text) {
                let is_ephemeral = matches!(
                    header.kind,
                    "typing.updated" | "attachment.progress" | "message.embeds"
                );
                if is_ephemeral {
                    if ephemeral_subs == 0 {
                        return;
                    }
                    if signer.is_none() || !crate::pictures::mentioned(text.as_bytes()) {
                        let _ = feed.ephemeral_events.send(ChannelEvent {
                            is_embeds: header.kind == "message.embeds",
                            seq: None,
                            json: Arc::from(text),
                            access: Arc::default(),
                        });
                        return;
                    }
                } else if durable_subs == 0 {
                    return;
                }
            }
        }
        if let Ok(event) = serde_json::from_str::<Value>(text) {
            self.dispatch_to_feed(feed, event, signer);
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn dispatch(&self, event: Value, signer: Option<&crate::assets::CdnSigner>) {
        let Some(feed) = event["channelId"]
            .as_str()
            .and_then(|id| self.channels.lock().unwrap().get(id).cloned())
        else {
            return;
        };
        self.dispatch_to_feed(feed, event, signer);
    }

    fn dispatch_to_feed(
        &self,
        feed: Arc<ChannelFeed>,
        mut event: Value,
        signer: Option<&crate::assets::CdnSigner>,
    ) {
        let ephemeral = chat::ephemeral(&event);
        if (ephemeral && feed.ephemeral_events.receiver_count() == 0)
            || (!ephemeral && feed.events.receiver_count() == 0)
        {
            return;
        }
        let is_embeds = event["type"] == "message.embeds";
        let seq = if ephemeral {
            None
        } else {
            event["seq"].as_str().and_then(|s| s.parse::<i64>().ok())
        };
        if !ephemeral {
            event = crate::assets::sign_attachments(event, signer);
        }
        event = crate::pictures::sign_frame(event, signer);
        let item = ChannelEvent {
            is_embeds,
            seq,
            json: event.to_string().into(),
            access: Arc::default(),
        };
        if ephemeral {
            let _ = feed.ephemeral_events.send(item);
        } else {
            let track = Arc::downgrade(&item.access);
            let _ = feed.events.send(item);
            let should_prune = {
                let mut recent = feed.recent_checks.lock().unwrap();
                recent.push_back(track);
                recent.len() > 8
            };
            if should_prune {
                feed.prune_expired_checks();
            }
        }
    }

    pub(super) fn start(self: &Arc<Self>, chat: Chat) {
        if let Some(presence) = self.presence.clone() {
            let app = self.clone();
            let pool = chat.pool.clone();
            tokio::spawn(async move { app.watch_presence(&presence, &pool).await });
        }
        let app = self.clone();
        let pool = chat.pool.clone();
        tokio::spawn(async move { app.watch_notifications(&pool).await });
        let app = self.clone();
        tokio::spawn(async move {
            loop {
                let connection = app.broker.lock().unwrap().clone();
                if let Some(mut connection) = connection
                    && redis::cmd("PING")
                        .query_async::<()>(&mut connection)
                        .await
                        .is_err()
                    && let Ok(connection) = Self::connect(&chat).await
                {
                    *app.broker.lock().unwrap() = Some(connection);
                }
                // Batch recovery-head reads once per interested channel per pod,
                // rather than a Postgres poll per connected recipient.
                let (ids, active_feeds): (Vec<String>, Vec<Arc<ChannelFeed>>) = {
                    let mut feeds = app.channels.lock().unwrap();
                    feeds.retain(|_, feed| Arc::strong_count(feed) > 1);
                    if feeds.capacity() > 64 && feeds.len() * 4 < feeds.capacity() {
                        let target = feeds.len() * 2;
                        feeds.shrink_to(target);
                    }
                    (
                        feeds.keys().cloned().collect(),
                        feeds.values().cloned().collect(),
                    )
                };
                for feed in active_feeds {
                    feed.prune_expired_checks();
                }
                for chunk in ids.chunks(256) {
                    if let Ok(rows) = sqlx::query_as::<_, (String, i64)>("SELECT external_id,last_seq FROM public.channels WHERE external_id = ANY($1)")
                        .bind(chunk).fetch_all(&chat.pool).await {
                        let feeds = app.channels.lock().unwrap();
                        for (id, head) in rows {
                            if let Some(feed) = feeds.get(&id) {
                                feed.head.send_if_modified(|old| { if *old == head { false } else { *old = head; true } });
                            }
                        }
                    }
                }
                {
                    let mut feeds = app.profiles.lock().unwrap();
                    feeds.retain(|_, feed| Arc::strong_count(feed) > 1);
                    if feeds.capacity() > 64 && feeds.len() * 4 < feeds.capacity() {
                        let target = feeds.len() * 2;
                        feeds.shrink_to(target);
                    }
                }
                {
                    let active_rosters: Vec<Arc<SpaceRosterFeed>> = {
                        let mut rosters = app.space_rosters.lock().unwrap();
                        rosters.retain(|_, feed| Arc::strong_count(feed) > 1);
                        if rosters.capacity() > 64 && rosters.len() * 4 < rosters.capacity() {
                            let target = rosters.len() * 2;
                            rosters.shrink_to(target);
                        }
                        rosters.values().cloned().collect()
                    };
                    for roster in active_rosters {
                        roster.prune_expired();
                    }
                }
                {
                    let mut check = app.session_check.lock().unwrap();
                    if check
                        .as_ref()
                        .is_some_and(|(at, _)| at.elapsed() >= SESSION_RECHECK)
                    {
                        *check = None;
                    }
                }
                tokio::time::sleep(Duration::from_secs(15)).await;
            }
        });
    }

    /// Moves each served account's notification head. Accounts announced on
    /// `push::NOTIFICATIONS_TOPIC` are read at once; every served account is
    /// read every `NOTIFICATION_SWEEP`, and after the broker subscription
    /// restarts, in case an announcement was lost.
    async fn watch_notifications(&self, pool: &sqlx::PgPool) {
        let mut swept: Option<tokio::time::Instant> = None;
        loop {
            let full = self
                .notifications_resync
                .swap(false, std::sync::atomic::Ordering::AcqRel)
                || swept.is_none_or(|at| at.elapsed() >= NOTIFICATION_SWEEP);
            let changed = std::mem::take(&mut *self.notification_changes.lock().unwrap());
            let accounts: Vec<i64> = {
                let mut feeds = self.notifications.lock().unwrap();
                if full {
                    swept = Some(tokio::time::Instant::now());
                    feeds.retain(|_, feed| Arc::strong_count(feed) > 1);
                    feeds.keys().copied().collect()
                } else {
                    changed
                        .into_iter()
                        .filter(|user| feeds.contains_key(user))
                        .collect()
                }
            };
            let mut failed = false;
            for chunk in accounts.chunks(256) {
                match sqlx::query_as::<_, (i64, i64)>(
                    "SELECT u.id,COALESCE((SELECT max(n.id) FROM public.notifications n WHERE n.user_id=u.id),0) FROM public.users u WHERE u.id=ANY($1)"
                ).bind(chunk).fetch_all(pool).await {
                    Ok(rows) => {
                        let feeds = self.notifications.lock().unwrap();
                        for (user, head) in rows {
                            if let Some(feed) = feeds.get(&user) {
                                feed.head.send_if_modified(|old| { if *old == head { false } else { *old = head; true } });
                            }
                        }
                    }
                    Err(_) => failed = true,
                }
            }
            // A failed read is retried with a full read two seconds later.
            if failed {
                swept = None;
            }
            if !failed && self.notifications.lock().unwrap().is_empty() {
                self.notifications_wake.notified().await;
                continue;
            }
            let due = swept.map_or_else(
                || tokio::time::Instant::now() + Duration::from_secs(2),
                |at| at + NOTIFICATION_SWEEP,
            );
            tokio::select! {
                () = self.notifications_wake.notified() => {}
                () = tokio::time::sleep_until(due) => {}
            }
        }
    }

    /// Keeps watched people's statuses current. Status transitions arrive on
    /// `presence::CHANGES_TOPIC` and only those people are read again. A full
    /// sweep every `PRESENCE_SWEEP` notices expired leases (offline), which
    /// nothing publishes until a sweep sees them, and covers lost messages.
    async fn watch_presence(&self, presence: &Presence, pool: &sqlx::PgPool) {
        let mut failing: Option<tokio::time::Instant> = None;
        let mut warned = false;
        let mut swept: Option<tokio::time::Instant> = None;
        loop {
            let full = self
                .presence_resync
                .swap(false, std::sync::atomic::Ordering::AcqRel)
                || failing.is_some()
                || swept.is_none_or(|at| at.elapsed() >= PRESENCE_SWEEP);
            let changed = std::mem::take(&mut *self.presence_changes.lock().unwrap());
            // Checked once per watched person per gateway, not once per
            // viewer. No whole-population index or snapshot.
            let people: Vec<String> = {
                let mut feeds = self.people.lock().unwrap();
                if full {
                    swept = Some(tokio::time::Instant::now());
                    feeds.retain(|_, feed| Arc::strong_count(feed) > 1);
                    feeds.keys().cloned().collect()
                } else {
                    changed
                        .into_iter()
                        .filter(|id| feeds.contains_key(id))
                        .collect()
                }
            };
            // A failed check keeps the last known statuses: viewers see a
            // short broker blip as nothing, and only a sustained outage
            // clears them (which ends the subscriptions watching them).
            let mut failed = false;
            for chunk in people.chunks(100) {
                match presence_statuses(presence, pool, chunk).await {
                    Ok(values) => self.update_people(values),
                    Err(_) => {
                        failed = true;
                        let since = *failing.get_or_insert_with(tokio::time::Instant::now);
                        if since.elapsed() < PRESENCE_GRACE {
                            continue;
                        }
                        let feeds = self.people.lock().unwrap();
                        let mut cleared = false;
                        for id in chunk {
                            if let Some(feed) = feeds.get(id) {
                                feed.value.send_replace(None);
                                cleared = true;
                            }
                        }
                        drop(feeds);
                        if cleared {
                            self.presence_epoch
                                .fetch_add(1, std::sync::atomic::Ordering::Release);
                        }
                    }
                }
            }
            match (failed, failing) {
                (true, Some(since)) if !warned => {
                    warned = true;
                    tracing::warn!(
                        event_name = "presence_check_failed",
                        watched = people.len(),
                        elapsed_ms = since.elapsed().as_millis() as u64,
                        "presence status check failed; holding last known statuses"
                    );
                }
                (false, Some(since)) => {
                    tracing::info!(
                        event_name = "presence_check_recovered",
                        elapsed_ms = since.elapsed().as_millis() as u64,
                        "presence status checks recovered"
                    );
                    failing = None;
                    warned = false;
                }
                _ => {}
            }
            // While checks fail, sweep again every two seconds.
            if failing.is_none() && self.people.lock().unwrap().is_empty() {
                self.presence_wake.notified().await;
                continue;
            }
            let due = match (failing, swept) {
                (None, Some(at)) => at + PRESENCE_SWEEP,
                _ => tokio::time::Instant::now() + Duration::from_secs(2),
            };
            tokio::select! {
                () = self.presence_wake.notified() => {}
                () = tokio::time::sleep_until(due) => {}
            }
        }
    }
}

#[derive(Clone)]
struct Identity {
    headers: Arc<HeaderMap>,
    hash: Option<Vec<u8>>,
    user: Option<i64>,
    external_id: Option<String>,
    /// Connection-level auth status refreshed every 10s by `serve()`, so idle
    /// subscriptions share one periodic session check instead of running their
    /// own independent database polls.
    auth: Option<watch::Receiver<bool>>,
}

/// An interval whose first tick waits one full period, avoiding immediate
/// duplicate DB/presence work right after connect/subscribe already checked.
fn delayed_interval(period: Duration) -> tokio::time::Interval {
    let mut interval = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    interval
}

impl Identity {
    async fn check(&self, state: &Gateway) -> Result<(), ApiError> {
        if let Some(hash) = &self.hash {
            let user = session_user(&state.chat.pool, hash).await?;
            if self.user != Some(user) {
                return Err(unauthorized());
            }
        }
        Ok(())
    }

    /// Periodic 10s heartbeat check batched pod-wide across connected sockets,
    /// falling back to [`Self::check`] if this socket connected after the batch
    /// snapshot was taken or if the batch query failed.
    async fn check_batched(&self, state: &Gateway) -> Result<(), ApiError> {
        let Some(hash) = &self.hash else {
            return Ok(());
        };
        let cell = state.application.session_batch_cell();
        let batch = cell
            .get_or_init(|| async {
                let hashes: Vec<Vec<u8>> = state
                    .application
                    .active_sessions
                    .lock()
                    .unwrap()
                    .keys()
                    .cloned()
                    .collect();
                if hashes.is_empty() {
                    return Ok(SessionBatch {
                        queried: std::collections::HashSet::new(),
                        valid: HashMap::new(),
                    });
                }
                let valid = crate::spaces::session_users(&state.chat.pool, &hashes)
                    .await
                    .map_err(|_| ())?;
                Ok(SessionBatch {
                    queried: hashes.into_iter().collect(),
                    valid,
                })
            })
            .await;
        if let Ok(batch) = batch
            && batch.queried.contains(hash)
        {
            return match batch.valid.get(hash).copied() {
                Some(user) if self.user == Some(user) => Ok(()),
                _ => Err(unauthorized()),
            };
        }
        self.check(state).await
    }

    /// Resolves once the owning connection's shared auth watch reports failure
    /// or closes. Pending forever if no connection watch is attached.
    async fn wait_revoked(auth: &mut Option<watch::Receiver<bool>>) {
        let Some(rx) = auth.as_mut() else {
            std::future::pending::<()>().await;
            return;
        };
        loop {
            if !*rx.borrow_and_update() {
                return;
            }
            if rx.changed().await.is_err() {
                return;
            }
        }
    }

    /// `check` then `channel_access`, in one round trip. Chat subscribers run
    /// this for typing, gaps and periodic rechecks; durable events share one
    /// query per pod (`Enrolled::check_durable`).
    async fn check_channel(
        &self,
        state: &Gateway,
        channel: &str,
    ) -> Result<crate::spaces::ChannelAccess, ApiError> {
        let (session, access) = crate::spaces::session_channel_access_info(
            &state.chat.pool,
            self.hash.as_deref(),
            self.user,
            channel,
        )
        .await?;
        standing(session, access)
    }
}

/// A combined session and channel check's answer: signed out, no access, or
/// the channel.
fn standing(
    session: bool,
    access: Option<crate::spaces::ChannelAccess>,
) -> Result<crate::spaces::ChannelAccess, ApiError> {
    if !session {
        return Err(unauthorized());
    }
    access.ok_or_else(crate::spaces::not_found)
}

fn unauthorized() -> ApiError {
    ApiError::new(StatusCode::UNAUTHORIZED, "session expired")
}
fn invalid() -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, "invalid gateway command")
}

pub(super) async fn upgrade(
    State(state): State<Gateway>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    // `?channelId=` was the retired one-channel-per-socket protocol, used only
    // by web builds from before 2026-09-23 (native clients never used it).
    // Refuse it before any database work or connection slot: such a tab keeps
    // retrying, and only a reload gets it the current protocol.
    if query.contains_key("channelId") {
        return Err(ApiError::new(
            StatusCode::GONE,
            "this chat connection was retired; reload the page",
        ));
    }
    if *state.drain.borrow() {
        return Err(chat::unavailable());
    }
    if crate::cross_origin_socket(&headers) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "cross-origin socket refused",
        ));
    }
    // Every subscription and command needs an account, so anonymous sockets
    // would only hold connection slots. Refuse them before taking one.
    let token = account_token(&headers)
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "sign in required"))?;
    let hash = Sha256::digest(token.as_bytes()).to_vec();
    let (user, external_id) = crate::spaces::session_user_identity(&state.chat.pool, &hash).await?;
    // Keep only the headers dispatched gateway commands actually inspect
    // (auth + client label) so idle sockets do not retain full upgrade headers.
    let mut retained = HeaderMap::new();
    if let Some(auth) = headers.get("authorization") {
        retained.insert("authorization", auth.clone());
    } else if let Ok(cookie) = format!("caper_session={token}").parse() {
        retained.insert("cookie", cookie);
    }
    if let Some(client) = headers.get("x-caper-client") {
        retained.insert("x-caper-client", client.clone());
    }
    let identity = Identity {
        headers: Arc::new(retained),
        hash: Some(hash),
        user: Some(user),
        external_id: Some(external_id),
        auth: None,
    };
    let slot = state
        .slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| chat::unavailable())?;
    let inflight = state.track_inflight();
    Ok(ws
        .read_buffer_size(4096)
        .write_buffer_size(0)
        .max_write_buffer_size(256 * 1024)
        .max_frame_size(128 * 1024)
        .max_message_size(128 * 1024)
        .on_upgrade(move |socket| async move {
            let _slot = slot;
            let _inflight = inflight;
            serve(socket, state, identity).await;
        })
        .into_response())
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Subscribe {
    id: String,
    kind: String,
    channel_id: Option<String>,
    after: Option<String>,
    token: Option<String>,
    space_id: Option<String>,
    #[serde(default)]
    all_members: bool,
    #[serde(default)]
    user_ids: Vec<String>,
    /// The client draws link previews, so it wants `message.embeds`. Released
    /// clients without it treat unknown chat events as a broken stream.
    #[serde(default)]
    embeds: bool,
    /// The client refreshes its inbox count on `inbox.changed`. Released
    /// clients without it treat a notification event with no cursor as a
    /// broken stream.
    #[serde(default)]
    inbox: bool,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Command {
    id: Uuid,
    issued_at: i64,
    method: String,
    channel_id: Option<String>,
    token: Option<String>,
    chat_token: Option<String>,
    #[serde(default)]
    body: Value,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Frame {
    Subscribe(Subscribe),
    Unsubscribe {
        id: String,
    },
    Command(Command),
    #[serde(rename_all = "camelCase")]
    Heartbeat {
        activity_age_ms: u64,
    },
    #[serde(rename_all = "camelCase")]
    Activity {
        activity_age_ms: u64,
    },
}

enum OutFrame {
    /// Frames that may carry `avatarAsset`/`iconAsset`/`emojiAsset` and need URL signing.
    Json(Value),
    /// Frames guaranteed to carry no picture assets; serialize directly without tree walk.
    RawJson(Value),
    /// Pre-serialized static frame (e.g. heartbeat) avoiding per-tick allocation.
    Static(&'static str),
    PreSignedEvent {
        prefix: Arc<str>,
        event_json: Arc<str>,
    },
}

async fn send(out: &mpsc::Sender<OutFrame>, value: Value) -> Result<(), ()> {
    send_frame(out, OutFrame::Json(value)).await
}

async fn send_raw(out: &mpsc::Sender<OutFrame>, value: Value) -> Result<(), ()> {
    send_frame(out, OutFrame::RawJson(value)).await
}

async fn send_frame(out: &mpsc::Sender<OutFrame>, frame: OutFrame) -> Result<(), ()> {
    tokio::time::timeout(SEND_TIMEOUT, out.send(frame))
        .await
        .map_err(|_| ())?
        .map_err(|_| ())
}

fn current_activity_age_ms(reported_at: tokio::time::Instant, reported_age_ms: u64) -> u64 {
    reported_age_ms.saturating_add(reported_at.elapsed().as_millis().min(u64::MAX as u128) as u64)
}

/// Presence renewal age for periodic server ticks: `None` until the client
/// sends its first heartbeat or activity frame, so a tick right after connect
/// never writes a synthetic idle lease before the client reports its state.
fn tick_activity_age_ms(activity_reported: Option<(tokio::time::Instant, u64)>) -> Option<u64> {
    activity_reported.map(|(at, age)| current_activity_age_ms(at, age))
}

/// The connection's heartbeat and session check period.
const TICK: Duration = Duration::from_secs(10);
/// How far presence lets an account's stored last input fall behind its
/// activity frames. Idle starts after minutes, and alert routing compares
/// devices' input ages, so a few seconds do not change either.
const ACTIVITY_PRECISION_MS: u64 = 5_000;

/// Whether an activity frame reporting input `age` milliseconds ago should
/// renew presence, given the last renewal and the age it stored.
fn activity_renewal_due(renewed: Option<(tokio::time::Instant, u64)>, age: u64) -> bool {
    renewed.is_none_or(|(at, stored)| {
        current_activity_age_ms(at, stored).saturating_sub(age) >= ACTIVITY_PRECISION_MS
    })
}

fn can_accept_subscription(existing_count: usize, replaces_existing: bool, id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && (replaces_existing || existing_count < MAX_SUBSCRIPTIONS)
}

async fn serve(socket: WebSocket, state: Gateway, mut identity: Identity) {
    let (mut sink, mut source) = socket.split();
    let (out, mut queue) = mpsc::channel::<OutFrame>(256);
    // Custom pictures leave every frame with freshly signed URLs.
    let signer = state.chat.cdn.clone();
    let writer = tokio::spawn(async move {
        let encode = |frame: OutFrame| -> Message {
            match frame {
                OutFrame::Json(event) => Message::Text(
                    crate::pictures::sign_frame(event, signer.as_deref())
                        .to_string()
                        .into(),
                ),
                OutFrame::RawJson(event) => Message::Text(event.to_string().into()),
                OutFrame::Static(text) => Message::Text(text.into()),
                OutFrame::PreSignedEvent { prefix, event_json } => {
                    let mut text = String::with_capacity(prefix.len() + event_json.len() + 1);
                    text.push_str(&prefix);
                    text.push_str(&event_json);
                    text.push('}');
                    Message::Text(text.into())
                }
            }
        };
        while let Some(first) = queue.recv().await {
            let mut batch_ok = matches!(
                tokio::time::timeout(SEND_TIMEOUT, sink.feed(encode(first))).await,
                Ok(Ok(()))
            );
            if !batch_ok {
                break;
            }
            for _ in 0..31 {
                let Ok(next) = queue.try_recv() else {
                    break;
                };
                if !matches!(
                    tokio::time::timeout(SEND_TIMEOUT, sink.feed(encode(next))).await,
                    Ok(Ok(()))
                ) {
                    batch_ok = false;
                    break;
                }
            }
            if !batch_ok
                || !matches!(
                    tokio::time::timeout(SEND_TIMEOUT, sink.flush()).await,
                    Ok(Ok(()))
                )
            {
                break;
            }
        }
    });
    let (auth_tx, auth_rx) = watch::channel(true);
    identity.auth = Some(auth_rx);
    let _session_guard = state.application.enroll_session(identity.hash.as_deref());
    let mut subscriptions: HashMap<String, tokio::task::JoinHandle<()>> = HashMap::new();
    let mut commands = tokio::task::JoinSet::new();
    // `{tag}:{uuid}`: notification delivery tells this sign-in session apart.
    let connection = crate::presence::connection_id(identity.hash.as_deref());
    let mut last_heartbeat = tokio::time::Instant::now();
    let mut timer = delayed_interval(TICK);
    let mut drain = state.drain.subscribe();
    let mut deadline = None;
    let mut budget = 60u32;
    let mut activity_reported: Option<(tokio::time::Instant, u64)> = None;
    // The last presence renewal that succeeded, and the input age it stored.
    let mut renewed: Option<(tokio::time::Instant, u64)> = None;
    let _ = send_raw(&out, json!({"type":"hello","idleTimeoutSeconds":state.application.idle_seconds.max(1),"serverTime":chrono::Utc::now().timestamp_millis()})).await;
    if *drain.borrow_and_update() {
        let _ = send_raw(&out, json!({"type":"migrating"})).await;
        deadline = Some(tokio::time::Instant::now() + HANDOFF_WINDOW);
    }
    loop {
        if writer.is_finished() {
            break;
        }
        tokio::select! {
            _ = async { match deadline { Some(at) => tokio::time::sleep_until(at).await, None => std::future::pending().await } } => break,
            _ = drain.changed(), if deadline.is_none() => {
                if send_raw(&out, json!({"type":"migrating"})).await.is_err() { break; }
                deadline = Some(tokio::time::Instant::now() + HANDOFF_WINDOW);
            }
            _ = timer.tick() => {
                budget = 60;
                if last_heartbeat.elapsed() > Duration::from_secs(30) || identity.check_batched(&state).await.is_err() {
                    auth_tx.send_replace(false);
                    break;
                }
                // A failed renewal is retried next tick inside the 40-second
                // lease; only a refused session (too many) ends the socket.
                // The client's own 10-second heartbeat usually renewed already.
                if let (Some(user), Some(presence), Some(age)) = (
                    &identity.external_id,
                    &state.application.presence,
                    tick_activity_age_ms(activity_reported),
                ) && renewed.is_none_or(|(at, _)| at.elapsed() >= TICK)
                {
                    match presence.renew(user, &connection, age).await {
                        Ok(()) => renewed = Some((tokio::time::Instant::now(), age)),
                        result => if refused(result) { break; },
                    }
                }
                if send_frame(&out, OutFrame::Static(r#"{"type":"heartbeat"}"#))
                    .await
                    .is_err()
                {
                    break;
                }
            }
            _ = commands.join_next(), if !commands.is_empty() => {}
            frame = source.next() => {
                let text = match frame {
                    Some(Ok(Message::Text(text))) => text,
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                    _ => break,
                };
                if budget == 0 {
                    let _ = send_raw(
                        &out,
                        json!({"type":"error","status":429,"error":"too many gateway frames"}),
                    )
                    .await;
                    break;
                }
                budget -= 1;
                let Ok(frame) = serde_json::from_str::<Frame>(&text) else {
                    let _ = send_raw(
                        &out,
                        json!({"type":"error","status":400,"error":"invalid gateway frame"}),
                    )
                    .await;
                    break;
                };
                let heartbeat = matches!(frame, Frame::Heartbeat { .. });
                match frame {
                    Frame::Heartbeat { activity_age_ms } | Frame::Activity { activity_age_ms } => {
                        let now = tokio::time::Instant::now();
                        last_heartbeat = now;
                        // Client activity is a hint, never an account/auth claim.
                        let age = activity_age_ms.min(86_400_000);
                        activity_reported = Some((now, age));
                        // Heartbeats extend the lease. Activity frames arrive
                        // every second of input and renew only once the stored
                        // input time falls behind.
                        if let (Some(user), Some(presence)) = (&identity.external_id, &state.application.presence)
                            && (heartbeat || activity_renewal_due(renewed, age))
                        {
                            match presence.renew(user, &connection, age).await {
                                Ok(()) => renewed = Some((now, age)),
                                result => if refused(result) { break; },
                            }
                        }
                    }
                    Frame::Unsubscribe { id } => { if let Some(task) = subscriptions.remove(&id) { task.abort(); } }
                    Frame::Subscribe(subscription) => {
                        // A subscription that already ended (refused, revoked,
                        // closed) sent its error; it must not hold one of the
                        // socket's slots until the client happens to reuse its ID.
                        subscriptions.retain(|_, task| !task.is_finished());
                        if !can_accept_subscription(
                            subscriptions.len(),
                            subscriptions.contains_key(&subscription.id),
                            &subscription.id,
                        ) {
                            let _ = send_raw(
                                &out,
                                json!({"type":"error","id":subscription.id,"status":429,"error":"subscription limit reached"}),
                            )
                            .await;
                            break;
                        }
                        if let Some(task) = subscriptions.remove(&subscription.id) { task.abort(); }
                        let state = state.clone(); let identity = identity.clone(); let out = out.clone();
                        let id = subscription.id.clone();
                        subscriptions.insert(id, tokio::spawn(async move {
                            let result = match subscription.kind.as_str() {
                                "chat" => chat_subscription(&state, &identity, &subscription, &out).await,
                                "media" => media_subscription(&state, &identity, &subscription, &out).await,
                                "presence" => presence_subscription(&state, &identity, &subscription, &out).await,
                                "notifications" => notification_subscription(&state, &identity, &subscription, &out).await,
                                "profiles" => profile_subscription(&state, &identity, &subscription, &out).await,
                                _ => Err(invalid()),
                            };
                            if let Err(error) = result {
                                let _ = send_raw(&out, json!({"type":"error","id":subscription.id,"status":error.status.as_u16(),"error":error.message})).await;
                            }
                        }));
                    }
                    Frame::Command(command) => {
                        if commands.len() >= 8 {
                            let _ = send_raw(
                                &out,
                                json!({"type":"error","id":command.id,"status":429,"error":"too many concurrent commands"}),
                            )
                            .await;
                            break;
                        }
                        let state = state.clone(); let identity = identity.clone(); let out = out.clone();
                        let inflight = state.track_inflight();
                        commands.spawn(async move {
                            let _inflight = inflight;
                            let id = command.id;
                            let result = tokio::time::timeout(COMMAND_TIMEOUT, execute(&state, &identity, &command))
                                .await.unwrap_or_else(|_| Err(chat::unavailable()));
                            let (status, body) = match result {
                                Ok(result) => result,
                                Err(error) => (error.status.as_u16(), json!({"error":error.message,"code":error.code})),
                            };
                            let _ = send(&out, json!({"type":"result","id":id,"status":status,"body":body})).await;
                        });
                    }
                }
            }
        }
    }
    auth_tx.send_replace(false);
    for (_, task) in subscriptions {
        task.abort();
    }
    // An accepted command must finish and cache its result even when the socket
    // disappears. The bounded operation timeout owns its remaining lifetime.
    commands.detach_all();
    writer.abort();
    // Do not delete shared presence here: a short lease bridges reconnect/handoff.
}

/// Whether presence turned this session away, rather than failing to answer.
fn refused(renewal: Result<(), ApiError>) -> bool {
    renewal.is_err_and(|error| error.status == StatusCode::TOO_MANY_REQUESTS)
}

async fn event(out: &mpsc::Sender<OutFrame>, id: &str, value: Value) -> Result<(), ApiError> {
    send(out, event_frame(id, value))
        .await
        .map_err(|_| chat::unavailable())
}
async fn raw_event(out: &mpsc::Sender<OutFrame>, id: &str, value: Value) -> Result<(), ApiError> {
    send_raw(out, event_frame(id, value))
        .await
        .map_err(|_| chat::unavailable())
}
/// `{"type":"event","id":…,"event":…}`, moving `value` in: `json!` would
/// deep-copy it.
fn event_frame(id: &str, value: Value) -> Value {
    let mut frame = serde_json::Map::new();
    frame.insert("type".into(), "event".into());
    frame.insert("id".into(), id.into());
    frame.insert("event".into(), value);
    Value::Object(frame)
}
/// Presence for `users`, in order, as each person chose to show it: invisible
/// reads offline, idle stays idle, and `"doNotDisturb": true` marks connected
/// people who paused their notifications. A pause ends on its own, so the
/// gateway's two-second recheck clears it without an event.
async fn presence_statuses(
    presence: &Presence,
    pool: &sqlx::PgPool,
    users: &[String],
) -> Result<Vec<Value>, ApiError> {
    let pauses_fut = async {
        sqlx::query_as::<_, (String, String, bool)>(
            "SELECT u.external_id, ns.presence, COALESCE(ns.paused_until>now(), false)
             FROM public.users u JOIN public.notification_settings ns ON ns.user_id=u.id
             WHERE u.external_id=ANY($1) AND (ns.paused_until>now() OR ns.presence<>'online')",
        )
        .bind(users)
        .fetch_all(pool)
        .await
        .map_err(|error| {
            tracing::warn!(event_name = "presence_pauses_failed", %error, "presence pause check failed");
            chat::unavailable()
        })
    };
    let (mut statuses, chosen) = tokio::try_join!(presence.statuses(users), pauses_fut)?;
    if chosen.is_empty() {
        return Ok(statuses);
    }
    let chosen_map: HashMap<&str, (&str, bool)> = chosen
        .iter()
        .map(|(id, shown, paused)| (id.as_str(), (shown.as_str(), *paused)))
        .collect();
    for status in &mut statuses {
        let Some(&(shown, paused)) = status["userId"].as_str().and_then(|id| chosen_map.get(id))
        else {
            continue;
        };
        if status["status"] == "offline" {
            continue;
        }
        match shown {
            "invisible" => status["status"] = "offline".into(),
            "idle" => status["status"] = "idle".into(),
            _ => {}
        }
        if paused && shown != "invisible" {
            status["doNotDisturb"] = true.into();
        }
    }
    Ok(statuses)
}
#[cfg(test)]
/// `{"type":"snapshot","members":…}`, moving `members` in.
fn presence_snapshot(members: Value) -> Value {
    let mut snapshot = serde_json::Map::new();
    snapshot.insert("type".into(), "snapshot".into());
    snapshot.insert("members".into(), members);
    Value::Object(snapshot)
}

fn event_prefix(id: &str) -> Arc<str> {
    let id_json = serde_json::to_string(id).expect("string serializes");
    let mut prefix = String::with_capacity(27 + id_json.len());
    prefix.push_str(r#"{"type":"event","id":"#);
    prefix.push_str(&id_json);
    prefix.push_str(r#","event":"#);
    Arc::from(prefix)
}

async fn pre_signed_event(
    out: &mpsc::Sender<OutFrame>,
    prefix: &Arc<str>,
    event_json: Arc<str>,
) -> Result<(), ApiError> {
    send_frame(
        out,
        OutFrame::PreSignedEvent {
            prefix: prefix.clone(),
            event_json,
        },
    )
    .await
    .map_err(|_| chat::unavailable())
}
async fn subscribed(out: &mpsc::Sender<OutFrame>, id: &str) -> Result<(), ApiError> {
    send_raw(out, json!({"type":"subscribed","id":id}))
        .await
        .map_err(|_| chat::unavailable())
}

/// Live `profile.updated` and `space.updated` events for the signed-in
/// account. No replay: clients reload what they show after reconnecting.
async fn profile_subscription(
    state: &Gateway,
    identity: &Identity,
    sub: &Subscribe,
    out: &mpsc::Sender<OutFrame>,
) -> Result<(), ApiError> {
    if sub.channel_id.is_some()
        || sub.space_id.is_some()
        || sub.token.is_some()
        || sub.after.is_some()
        || !sub.user_ids.is_empty()
    {
        return Err(invalid());
    }
    identity.check(state).await?;
    let user = identity.user.ok_or_else(unauthorized)?;
    let feed = state.application.profiles(user);
    let mut events = feed.events.subscribe();
    let mut auth = identity.auth.clone();
    let prefix = event_prefix(&sub.id);
    subscribed(out, &sub.id).await?;
    loop {
        tokio::select! {
            received = events.recv() => match received {
                Ok(update) => pre_signed_event(out, &prefix, update).await?,
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    raw_event(out, &sub.id, json!({"type":"resync_required"})).await?;
                }
                Err(broadcast::error::RecvError::Closed) => return Ok(()),
            },
            () = Identity::wait_revoked(&mut auth) => return Err(unauthorized()),
        }
    }
}

async fn notification_subscription(
    state: &Gateway,
    identity: &Identity,
    sub: &Subscribe,
    out: &mpsc::Sender<OutFrame>,
) -> Result<(), ApiError> {
    if sub.channel_id.is_some()
        || sub.space_id.is_some()
        || sub.token.is_some()
        || !sub.user_ids.is_empty()
    {
        return Err(invalid());
    }
    identity.check(state).await?;
    let user = identity.user.ok_or_else(unauthorized)?;
    let feed = state.application.notifications(user);
    let mut heads = feed.head.subscribe();
    let mut inbox = feed.inbox.subscribe();
    // At most one `inbox.changed` a second; later changes wait out the rest.
    let mut inbox_quiet: Option<tokio::time::Instant> = None;
    let mut auth = identity.auth.clone();
    // A shared poll may lag a reconnect's cursor. Take a current checkpoint
    // once on subscribe; ongoing recovery remains batched per account.
    let initial: i64 =
        sqlx::query_scalar("SELECT COALESCE(max(id),0) FROM public.notifications WHERE user_id=$1")
            .bind(user)
            .fetch_one(&state.chat.pool)
            .await
            .map_err(|_| chat::unavailable())?;
    // No historical banners on first login. Reconnect/handoff resumes a cursor.
    let mut after = sub
        .after
        .as_deref()
        .map(chat::cursor)
        .transpose()?
        .unwrap_or(initial);
    if after > initial {
        return Err(invalid());
    }
    let mut checkpoint = None;
    let mut checked = true;
    loop {
        if !std::mem::take(&mut checked) {
            identity.check(state).await?;
        }
        let head = (*heads.borrow_and_update()).max(initial);
        let mut batch_checked = true;
        while after < head {
            if !std::mem::take(&mut batch_checked) {
                identity.check(state).await?;
            }
            let rows = crate::push::live::read(
                &state.chat.pool,
                user,
                after,
                head,
                state.chat.cdn.as_deref(),
            )
            .await
            .map_err(|_| chat::unavailable())?;
            if rows.is_empty() {
                // Rows in (after, head] were pruned or suppressed; advance to head
                // so the live subscription recovers cleanly instead of disconnecting.
                after = head;
                break;
            }
            for (id, payload) in rows {
                if let Some(payload) = payload {
                    raw_event(out, &sub.id, payload).await?;
                }
                after = id;
            }
        }
        // A lagging shared poll can wake us without progress. Acknowledge once,
        // then only checkpoint new IDs, including suppressed notifications,
        // without skipping identity checks.
        if checkpoint != Some(after) {
            raw_event(
                out,
                &sub.id,
                json!({"type":"ready","cursor":after.to_string()}),
            )
            .await?;
            if checkpoint.is_none() {
                subscribed(out, &sub.id).await?;
            }
            checkpoint = Some(after);
        }
        tokio::select! {
            res = heads.changed() => {
                if res.is_err() {
                    return Ok(());
                }
            }
            res = inbox.changed(), if sub.inbox && inbox_quiet.is_none() => {
                if res.is_err() {
                    return Ok(());
                }
                identity.check(state).await?;
                raw_event(out, &sub.id, json!({"type":"inbox.changed"})).await?;
                inbox_quiet = Some(tokio::time::Instant::now() + INBOX_QUIET);
                checked = true;
            }
            () = sleep_until_some(inbox_quiet) => {
                inbox_quiet = None;
                // Only skip `identity.check` if no new notification arrived
                // concurrently with the quiet timer expiring.
                checked = (*heads.borrow()).max(initial) <= after;
            }
            () = Identity::wait_revoked(&mut auth) => return Err(unauthorized()),
        }
    }
}

/// Shortest gap between two `inbox.changed` events on one subscription.
const INBOX_QUIET: Duration = Duration::from_secs(1);

async fn sleep_until_some(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// Whether another sign-in session of this account saw input more recently than
/// this connection's. Without presence, alerts show as before.
async fn replay(
    state: &Gateway,
    identity: &Identity,
    sub: &Subscribe,
    access: crate::spaces::ChannelAccess,
    out: &mpsc::Sender<OutFrame>,
    after: &mut i64,
) -> Result<(), ApiError> {
    let channel = sub.channel_id.as_deref().ok_or_else(invalid)?;
    if *after > access.last_seq || access.last_seq - *after > REPLAY_LIMIT {
        raw_event(out, &sub.id, json!({"type":"resync_required"})).await?;
        return Err(invalid());
    }
    // Access was just checked for the first batch; recheck before each later one.
    let mut checked = true;
    while *after < access.last_seq {
        if !std::mem::take(&mut checked) {
            identity.check_channel(state, channel).await?;
        }
        let rows: Vec<(i64, Value, Option<i16>, Option<String>)> = sqlx::query_as("SELECT e.seq,e.payload,u.avatar_id,u.display_name FROM public.channel_events e LEFT JOIN public.messages m ON m.channel_id=e.channel_id AND m.external_id=e.payload->'message'->>'id' LEFT JOIN public.users u ON u.id=m.user_id AND u.deleted_at IS NULL WHERE e.channel_id=$1 AND e.seq>$2 AND e.seq<=$3 ORDER BY e.seq LIMIT 128")
            .bind(access.id).bind(*after).bind(access.last_seq).fetch_all(&state.chat.pool).await.map_err(|_| chat::unavailable())?;
        if rows.is_empty() {
            return Err(chat::unavailable());
        }
        let (seqs, mut payloads): (Vec<i64>, Vec<Value>) = rows
            .into_iter()
            .map(|(seq, payload, avatar_id, name)| {
                (
                    seq,
                    chat::enrich_author(payload, avatar_id, name.as_deref()),
                )
            })
            .unzip();
        if crate::assets::has_reply_references(&payloads) {
            let (pictures, replies) = tokio::try_join!(
                crate::pictures::load_people(&state.chat.pool, &payloads),
                crate::assets::load_reply_attachments(&state.chat.pool, &payloads),
            )
            .map_err(|_| chat::unavailable())?;
            crate::pictures::apply_people(&mut payloads, &pictures);
            crate::assets::apply_reply_attachments(&mut payloads, &replies);
            // Stored events still name files a later edit replaced.
            crate::assets::conceal_retired(&state.chat.pool, &mut payloads)
                .await
                .map_err(|_| chat::unavailable())?;
        } else {
            let (pictures, retired) = tokio::try_join!(
                crate::pictures::load_people(&state.chat.pool, &payloads),
                crate::assets::load_retired(&state.chat.pool, &payloads),
            )
            .map_err(|_| chat::unavailable())?;
            crate::pictures::apply_people(&mut payloads, &pictures);
            crate::assets::apply_retired(&mut payloads, &retired);
        }
        for (seq, payload) in seqs.into_iter().zip(payloads) {
            if seq != *after + 1 {
                raw_event(out, &sub.id, json!({"type":"resync_required"})).await?;
                return Err(invalid());
            }
            event(
                out,
                &sub.id,
                crate::assets::sign_attachments(payload, state.chat.cdn.as_deref()),
            )
            .await?;
            *after = seq;
        }
    }
    raw_event(
        out,
        &sub.id,
        json!({"type":"ready","cursor":after.to_string()}),
    )
    .await
}

/// How long a channel access check covers typing and upload progress.
const EPHEMERAL_RECHECK: Duration = Duration::from_secs(1);

async fn chat_subscription(
    state: &Gateway,
    identity: &Identity,
    sub: &Subscribe,
    out: &mpsc::Sender<OutFrame>,
) -> Result<(), ApiError> {
    let channel = sub.channel_id.as_deref().ok_or_else(invalid)?;
    let mut auth = identity.auth.clone();
    // When this pod is already subscribed to the channel's Valkey topic, attach
    // the in-memory broadcast receiver before checking access (no Valkey/map
    // side effect on denial) so `access.last_seq` is captured after subscribe
    // and we avoid a redundant second `check_channel` round trip.
    let (feed, mut events, mut ephemeral_events, mut heads, access, mut checked) =
        if let Some(feed) = state.application.ready_channel(channel) {
            let events = feed.events.subscribe();
            let ephemeral_events = feed.ephemeral_events.subscribe();
            let heads = feed.head.subscribe();
            let access = identity.check_channel(state, channel).await?;
            let checked = tokio::time::Instant::now();
            if *feed.registered.borrow() {
                (feed, events, ephemeral_events, heads, access, checked)
            } else {
                let mut registered = feed.registered.subscribe();
                tokio::time::timeout(Duration::from_secs(5), registered.wait_for(|ready| *ready))
                    .await
                    .map_err(|_| chat::unavailable())?
                    .map_err(|_| chat::unavailable())?;
                let access = identity.check_channel(state, channel).await?;
                (
                    feed,
                    events,
                    ephemeral_events,
                    heads,
                    access,
                    tokio::time::Instant::now(),
                )
            }
        } else {
            identity.check_channel(state, channel).await?;
            let feed = state.application.channel(channel);
            let events = feed.events.subscribe();
            let ephemeral_events = feed.ephemeral_events.subscribe();
            let heads = feed.head.subscribe();
            let mut registered = feed.registered.subscribe();
            tokio::time::timeout(Duration::from_secs(5), registered.wait_for(|ready| *ready))
                .await
                .map_err(|_| chat::unavailable())?
                .map_err(|_| chat::unavailable())?;
            let access = identity.check_channel(state, channel).await?;
            (
                feed,
                events,
                ephemeral_events,
                heads,
                access,
                tokio::time::Instant::now(),
            )
        };
    let enrolled = feed.enroll(identity);
    let mut check = delayed_interval(Duration::from_secs(10));
    let mut after = chat::cursor(sub.after.as_deref().unwrap_or("0"))?;
    let prefix = event_prefix(&sub.id);
    replay(state, identity, sub, access, out, &mut after).await?;
    subscribed(out, &sub.id).await?;
    // Short grace timer for 15s `heads.changed()` recovery polls: lets an
    // in-flight Valkey publish arrive naturally without waking every subscriber
    // on the channel into a simultaneous Postgres replay.
    let head_grace = tokio::time::sleep(Duration::from_secs(0));
    tokio::pin!(head_grace);
    let mut pending_head: Option<i64> = None;
    loop {
        tokio::select! {
            incoming = events.recv() => match incoming {
                Ok(payload) => {
                    // Durable events always recheck access, in one query for
                    // all of this pod's subscribers.
                    let (access, at) = enrolled
                        .check_durable(&payload.access, EPHEMERAL_RECHECK, state, identity, channel)
                        .await?;
                    checked = at;
                    if let Some(seq) = payload.seq {
                        if seq == after + 1 {
                            pre_signed_event(out, &prefix, payload.json).await?;
                            after = seq;
                        } else if seq > after {
                            replay(state, identity, sub, access, out, &mut after).await?;
                        }
                        if pending_head.is_some_and(|head| after >= head) {
                            pending_head = None;
                        }
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    let (access, at) = enrolled
                        .check_durable(&feed.periodic_check(), EPHEMERAL_RECHECK, state, identity, channel)
                        .await?;
                    checked = at;
                    replay(state, identity, sub, access, out, &mut after).await?;
                    if pending_head.is_some_and(|head| after >= head) {
                        pending_head = None;
                    }
                }
                Err(_) => return Err(chat::unavailable()),
            },
            incoming = ephemeral_events.recv() => match incoming {
                Ok(payload) => {
                    // Typing and upload progress can arrive many times a second
                    // per subscriber, so they reuse a shared check from the last
                    // second and live on their own broadcast channel so bursts
                    // never evict durable events.
                    if checked.elapsed() >= EPHEMERAL_RECHECK {
                        let (_, at) = enrolled
                            .check_durable(&feed.ephemeral_check(), EPHEMERAL_RECHECK, state, identity, channel)
                            .await?;
                        checked = at;
                    }
                    if sub.embeds || !payload.is_embeds {
                        pre_signed_event(out, &prefix, payload.json).await?;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    // Dropping old ephemeral frames (typing/progress) never
                    // requires a durable Postgres replay.
                }
                Err(_) => return Err(chat::unavailable()),
            },
            _ = heads.changed() => {
                let head = *heads.borrow_and_update();
                if head > after {
                    if pending_head.is_none() {
                        head_grace
                            .as_mut()
                            .reset(tokio::time::Instant::now() + Duration::from_millis(250));
                    }
                    pending_head = Some(pending_head.map_or(head, |prev| prev.max(head)));
                }
            }
            () = &mut head_grace, if pending_head.is_some() => {
                let target = pending_head.take().unwrap_or(0);
                if target > after {
                    let (access, at) = enrolled
                        .check_durable(&feed.periodic_check(), EPHEMERAL_RECHECK, state, identity, channel)
                        .await?;
                    checked = at;
                    replay(state, identity, sub, access, out, &mut after).await?;
                }
            }
            _ = check.tick() => {
                let (_, at) = enrolled
                    .check_durable(&feed.periodic_check(), PERIODIC_RECHECK, state, identity, channel)
                    .await?;
                checked = at;
            }
            () = Identity::wait_revoked(&mut auth) => return Err(unauthorized()),
        }
    }
}

async fn room(
    state: &Gateway,
    identity: &Identity,
    channel: Option<&str>,
) -> Result<AppState, ApiError> {
    let channel =
        channel.ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "channel not found"))?;
    let mut room = state
        .application
        .state
        .clone()
        .ok_or_else(chat::unavailable)?;
    room.media_channel = Some(channel.to_owned());
    room.media_session = identity.hash.clone();
    // `check_media_access` verifies both the account session and channel access.
    room.check_media_access().await?;
    crate::ensure_enabled(&room)?;
    Ok(room)
}

async fn media_subscription(
    state: &Gateway,
    identity: &Identity,
    sub: &Subscribe,
    out: &mpsc::Sender<OutFrame>,
) -> Result<(), ApiError> {
    let room = room(state, identity, sub.channel_id.as_deref()).await?;
    // `room()` checked access for this channel and account session.
    let channel = room.media_channel.clone().ok_or_else(invalid)?;
    let session = identity.hash.clone().ok_or_else(unauthorized)?;
    let mut checked = tokio::time::Instant::now();
    let (_watching, mut reads) = state
        .application
        .watch_room(&channel, &room, session.clone());
    let mut auth = identity.auth.clone();
    let prefix = event_prefix(&sub.id);
    let mut revision = None;
    // A read that failed before this subscription began is waited out.
    let mut started = false;
    loop {
        let read = reads.borrow_and_update().clone();
        match read {
            Some(Ok(read)) if revision != Some(read.registry.revision) => {
                // Every change rechecks access before it is shown: from the
                // room's shared check, or alone when that one didn't cover
                // this session or refused it (for the exact refusal). A
                // join is a burst of changes, so like typing a check from
                // the last second still stands.
                match read.access.get(&session) {
                    Some(true) => {}
                    None if checked.elapsed() < EPHEMERAL_RECHECK => {}
                    _ => {
                        room.check_media_access().await?;
                        checked = tokio::time::Instant::now();
                    }
                }
                let registry = &read.registry;
                if let Some(token) = &sub.token {
                    let id = crate::authenticate(registry, token)?;
                    let participant = &registry.participants[&id];
                    if participant.monitor.is_some() || participant.account_session != identity.hash
                    {
                        return Err(unauthorized());
                    }
                    let json = read.public_snapshot.get_or_init(|| {
                        let mut value = crate::public_snapshot(registry);
                        value["type"] = json!("snapshot");
                        let signed = crate::pictures::sign_frame(value, state.chat.cdn.as_deref());
                        Arc::from(signed.to_string())
                    });
                    pre_signed_event(out, &prefix, json.clone()).await?;
                } else {
                    let json = read.presence_snapshot_for(identity.user, state.chat.cdn.as_deref());
                    pre_signed_event(out, &prefix, json).await?;
                }
                if revision.is_none() {
                    subscribed(out, &sub.id).await?;
                }
                revision = Some(read.registry.revision);
            }
            Some(Err(())) if started => return Err(chat::unavailable()),
            _ => {}
        }
        started = true;
        tokio::select! {
            changed = reads.changed() => if changed.is_err() { return Err(chat::unavailable()); },
            () = Identity::wait_revoked(&mut auth) => return Err(unauthorized()),
        }
    }
}

async fn presence_subscription(
    state: &Gateway,
    identity: &Identity,
    sub: &Subscribe,
    out: &mpsc::Sender<OutFrame>,
) -> Result<(), ApiError> {
    if (sub.all_members && !sub.user_ids.is_empty())
        || (!sub.all_members && (sub.user_ids.is_empty() || sub.user_ids.len() > 100))
    {
        return Err(invalid());
    }
    let presence = state
        .application
        .presence
        .as_ref()
        .ok_or_else(chat::unavailable)?;
    let space = sub.space_id.as_deref().ok_or_else(invalid)?;
    let user = identity.user.ok_or_else(unauthorized)?;
    let mut ids = Vec::new();
    let mut id_set = std::collections::HashSet::<String>::new();
    let mut feeds = Vec::new();
    let mut presence_events = state.application.presence_updates.0.subscribe();
    let roster_guard = sub
        .all_members
        .then(|| state.application.space_roster(space, user));
    // Hash of the last snapshot sent (32 bytes vs ~15 KiB serialized JSON).
    // `None` until the first snapshot is sent.
    let mut last: Option<[u8; 32]> = None;
    let mut timer = delayed_interval(Duration::from_secs(10));
    let mut auth = identity.auth.clone();
    let prefix = event_prefix(&sub.id);
    // Transient (503) failures retry every two seconds for `PRESENCE_GRACE`,
    // keeping the last snapshot on screen; denials end the subscription now.
    let mut failing: Option<tokio::time::Instant> = None;
    // Authorization and the roster are read first, every 10 seconds and on
    // each retry. A member's status change only rereads the shared statuses:
    // in a busy space those arrive constantly, once per viewer.
    let mut recheck = true;
    // Skip cloning/serializing all member statuses on 10s roster ticks when
    // neither the roster nor any member feed changed.
    let mut dirty = true;
    loop {
        let step = async {
            if recheck {
                if last.is_none() {
                    identity.check(state).await?;
                }
                // For `all_members` rechecks, share one Postgres query per space
                // across viewers waking within `PERIODIC_RECHECK` on this pod.
                let batched = if let Some(guard) = &roster_guard {
                    let cell = guard.feed.current_batch();
                    let result = cell
                        .get_or_init(|| async {
                            let viewers: Vec<i64> = guard
                                .feed
                                .viewers
                                .lock()
                                .unwrap()
                                .keys()
                                .copied()
                                .collect();
                            let row: Option<(Vec<String>, Vec<i64>)> = sqlx::query_as(
                                "SELECT \
                                    ARRAY(SELECT u.external_id FROM public.space_members m JOIN public.users u ON u.id=m.user_id WHERE m.space_id=s.id AND m.deleted_at IS NULL AND u.deleted_at IS NULL ORDER BY (u.id=s.owner_id) DESC,u.username,u.id LIMIT $2), \
                                    ARRAY(SELECT own.user_id FROM public.space_members own WHERE own.space_id=s.id AND own.user_id=ANY($3) AND own.deleted_at IS NULL) \
                                 FROM public.spaces s WHERE s.external_id=$1 AND s.deleted_at IS NULL",
                            )
                            .bind(space)
                            .bind(crate::spaces::MEMBER_PAGE)
                            .bind(&viewers)
                            .fetch_optional(&state.chat.pool)
                            .await
                            .map_err(|error| {
                                tracing::warn!(event_name = "presence_roster_failed", %error, "presence roster check failed");
                            })?;
                            Ok(row.map(|(roster, allowed)| SpaceRosterBatch {
                                queried_users: viewers.into_iter().collect(),
                                allowed_users: allowed.into_iter().collect(),
                                roster: Arc::new(roster),
                            }))
                        })
                        .await;
                    match result {
                        Ok(None) => {
                            return Err(ApiError::new(
                                StatusCode::FORBIDDEN,
                                "presence subscription denied",
                            ));
                        }
                        Ok(Some(batch)) if batch.queried_users.contains(&user) => {
                            if !batch.allowed_users.contains(&user) {
                                return Err(ApiError::new(
                                    StatusCode::FORBIDDEN,
                                    "presence subscription denied",
                                ));
                            }
                            Some((*batch.roster).clone())
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                let next_ids = if let Some(roster) = batched {
                    roster
                } else {
                    // Anchor authorization on the space, not the returned members: an empty
                    // roster must never let a removed requester keep a subscription alive.
                    // "All members" is the space's first member page, the one its
                    // payload lists (owner first, then by username); clients watch
                    // later pages they load by id. Its cost never grows with the space.
                    let permitted: Option<Vec<String>> = sqlx::query_scalar("SELECT ARRAY(SELECT u.external_id FROM public.space_members m JOIN public.users u ON u.id=m.user_id WHERE m.space_id=s.id AND m.deleted_at IS NULL AND u.deleted_at IS NULL AND ($4 OR u.external_id=ANY($2)) ORDER BY (u.id=s.owner_id) DESC,u.username,u.id LIMIT $5) FROM public.spaces s WHERE s.external_id=$1 AND s.deleted_at IS NULL AND EXISTS(SELECT 1 FROM public.space_members own WHERE own.space_id=s.id AND own.user_id=$3 AND own.deleted_at IS NULL)")
                        .bind(space).bind(&sub.user_ids).bind(user).bind(sub.all_members).bind(crate::spaces::MEMBER_PAGE).fetch_optional(&state.chat.pool).await
                        .map_err(|error| {
                            tracing::warn!(event_name = "presence_roster_failed", %error, "presence roster check failed");
                            chat::unavailable()
                        })?;
                    let permitted = permitted
                        .ok_or_else(|| ApiError::new(StatusCode::FORBIDDEN, "presence subscription denied"))?;
                    // Fail closed on removed memberships, including subscriptions established
                    // before a privacy change. Never return global population snapshots.
                    let unique: std::collections::HashSet<_> = sub.user_ids.iter().collect();
                    if !sub.all_members && permitted.len() != unique.len() {
                        return Err(ApiError::new(
                            StatusCode::FORBIDDEN,
                            "presence subscription denied",
                        ));
                    }
                    if sub.all_members {
                        permitted
                    } else {
                        sub.user_ids.clone()
                    }
                };
                if last.is_none() || ids != next_ids {
                    ids = next_ids;
                    id_set = ids.iter().cloned().collect();
                    feeds = ids.iter().map(|id| state.application.person(id)).collect();
                    dirty = true;
                    let missing: Vec<String> = ids
                        .iter()
                        .zip(&feeds)
                        .filter(|(_, feed)| feed.value.borrow().is_none())
                        .map(|(id, _)| id.clone())
                        .collect();
                    for chunk in missing.chunks(100) {
                        state
                            .application
                            .update_people(presence_statuses(presence, &state.chat.pool, chunk).await?);
                    }
                }
            }
            if dirty || last.is_none() {
                // Capture presence_epoch before reading feeds so any concurrent
                // update bumps the epoch and cannot poison the shared cache.
                let epoch = state
                    .application
                    .presence_epoch
                    .load(std::sync::atomic::Ordering::Acquire);
                let cached = roster_guard.as_ref().and_then(|guard| {
                    let snap = guard.feed.snapshot.lock().unwrap();
                    snap.as_ref()
                        .filter(|entry| entry.epoch == epoch && entry.roster == ids)
                        .map(|entry| (entry.digest, entry.frame.clone()))
                });
                let (digest, frame) = if let Some(hit) = cached {
                    hit
                } else {
                    let encoded: Vec<Arc<str>> = {
                        let mut out_items = Vec::with_capacity(feeds.len());
                        for feed in &feeds {
                            let Some(item) = feed.value.borrow().clone() else {
                                return Err(chat::unavailable());
                            };
                            out_items.push(item);
                        }
                        out_items
                    };
                    // Stitch pre-serialized member JSON once for both digest and frame,
                    // avoiding O(members) `Value` clones and re-serialization per viewer.
                    let total_len: usize = encoded.iter().map(|s| s.len() + 1).sum();
                    let mut snapshot = String::with_capacity(total_len + 32);
                    snapshot.push_str("{\"members\":[");
                    for (i, item) in encoded.iter().enumerate() {
                        if i > 0 {
                            snapshot.push(',');
                        }
                        snapshot.push_str(item);
                    }
                    snapshot.push_str("],\"type\":\"snapshot\"}");
                    let digest: [u8; 32] = Sha256::digest(snapshot.as_bytes()).into();
                    let frame: Arc<str> = Arc::from(snapshot);
                    if let Some(guard) = &roster_guard {
                        *guard.feed.snapshot.lock().unwrap() = Some(CachedRosterSnapshot {
                            roster: ids.clone(),
                            epoch,
                            digest,
                            frame: frame.clone(),
                        });
                    }
                    (digest, frame)
                };
                if last != Some(digest) {
                    pre_signed_event(out, &prefix, frame).await?;
                    if last.is_none() {
                        subscribed(out, &sub.id).await?;
                    }
                    last = Some(digest);
                }
                dirty = false;
            }
            Ok(())
        }
        .await;
        recheck = step.is_err();
        match step {
            Ok(()) => failing = None,
            Err(error) if error.status == StatusCode::SERVICE_UNAVAILABLE && !out.is_closed() => {
                let first = failing.is_none();
                let since = *failing.get_or_insert_with(tokio::time::Instant::now);
                if since.elapsed() >= PRESENCE_GRACE {
                    tracing::warn!(event_name = "presence_subscription_failed", error = %error.message, elapsed_ms = since.elapsed().as_millis() as u64, live = last.is_some(), "presence subscription ended after retrying");
                    return Err(error);
                }
                if first {
                    tracing::warn!(event_name = "presence_subscription_retrying", error = %error.message, live = last.is_some(), "presence subscription retrying");
                }
            }
            Err(error) => return Err(error),
        }
        tokio::select! {
            changed = presence_events.recv(), if !id_set.is_empty() && failing.is_none() => {
                match changed {
                    Ok(changed_id) if id_set.contains(&*changed_id) => dirty = true,
                    Err(broadcast::error::RecvError::Lagged(_)) => dirty = true,
                    _ => {}
                }
            }
            _ = timer.tick(), if failing.is_none() => recheck = true,
            _ = tokio::time::sleep(Duration::from_secs(2)), if failing.is_some() => dirty = true,
            () = Identity::wait_revoked(&mut auth) => return Err(unauthorized()),
        }
    }
}

async fn execute(
    state: &Gateway,
    identity: &Identity,
    command: &Command,
) -> Result<(u16, Value), ApiError> {
    // Retired demo commands must not replay capability-bearing receipts either.
    if command.channel_id.is_none() {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "channel not found"));
    }
    // A typing pulse's route checks its chat session's sign-in itself, and the
    // socket's own session is rechecked every ten seconds.
    if command.method != "typing" {
        identity.check(state).await?;
    }
    if *state.drain.borrow() {
        return Err(
            ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "gateway is draining")
                .with_code("gateway_draining"),
        );
    }
    let age = chrono::Utc::now()
        .timestamp_millis()
        .checked_sub(command.issued_at)
        .ok_or_else(invalid)?;
    if !(-10_000..COMMAND_WINDOW_MS).contains(&age) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "command expired; refresh current state",
        ));
    }
    let operation = command.method.strip_prefix("media.");
    if command.method != "typing"
        && !matches!(
            operation,
            Some(
                "join"
                    | "prepare"
                    | "warm"
                    | "leave"
                    | "state"
                    | "snapshot"
                    | "publish"
                    | "subscribe"
                    | "negotiate"
                    | "close"
                    | "share"
                    | "share-audio"
                    | "share-audio-restart"
                    | "share-confirm"
                    | "share-stop"
                    | "turn"
                    | "restart-ice"
                    | "restart-ice-ack"
                    | "status"
            )
        )
    {
        return Err(invalid());
    }
    if let Some(channel) = &command.channel_id {
        if !valid_id(channel) {
            return Err(invalid());
        }
        // Typing pulses write no Valkey receipt and are authorized inside the
        // dispatched route, so avoid running channel_participation twice.
        if operation.is_some() {
            crate::spaces::channel_participation(&state.chat.pool, channel, identity.user).await?;
        }
    }
    // Typing pulses are disposable and high-frequency: dispatch directly into
    // `chat::publish_typing` without cloning headers, serializing/reparsing
    // JSON, or constructing a synthetic HTTP request through `axum::Router`.
    if operation.is_none() {
        let channel = command
            .channel_id
            .as_deref()
            .filter(|id| valid_id(id))
            .ok_or_else(invalid)?;
        let token = match &command.chat_token {
            Some(token) => {
                let _ = token
                    .parse::<axum::http::HeaderValue>()
                    .map_err(|_| invalid())?;
                if token.len() > 128 {
                    return Err(ApiError::new(
                        StatusCode::UNAUTHORIZED,
                        "guest session required",
                    ));
                }
                token.as_str()
            }
            None => chat::sender_token(&identity.headers)?,
        };
        let Ok(input) = serde_json::from_value::<chat::TypingInput>(command.body.clone()) else {
            return Ok((
                StatusCode::UNPROCESSABLE_ENTITY.as_u16(),
                json!({"error": "invalid request"}),
            ));
        };
        return match chat::publish_typing(&state.chat, channel, token, input.typing).await {
            Ok(()) => Ok((StatusCode::NO_CONTENT.as_u16(), Value::Null)),
            Err(error) => Ok((
                error.status.as_u16(),
                json!({"error": error.message, "code": error.code}),
            )),
        };
    }
    // Only media commands need replay safety via Valkey receipts.
    let receipt = if operation.is_some() {
        // Binding to credentials prevents another account from retrieving cached
        // capability-bearing results, even if it learns a request UUID.
        let owner = identity
            .hash
            .as_deref()
            .map(|h| {
                let mut hex = String::with_capacity(h.len() * 2);
                for byte in h {
                    use std::fmt::Write as _;
                    let _ = write!(&mut hex, "{byte:02x}");
                }
                hex
            })
            .unwrap_or_else(|| {
                format!(
                    "{:x}",
                    Sha256::digest(
                        command
                            .chat_token
                            .as_deref()
                            .or(command.token.as_deref())
                            .unwrap_or("guest")
                            .as_bytes()
                    )
                )
            });
        let key = format!("caper:gateway:command:{{{owner}}}:{}", command.id);
        let fingerprint = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(command).map_err(|_| invalid())?)
        );
        let mut broker = state
            .application
            .broker
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(chat::unavailable)?;
        let pending = json!({"fingerprint":fingerprint,"pending":true}).to_string();
        let cached: String = COMMAND_CLAIM
            .key(&key)
            .arg(&pending)
            .arg(COMMAND_WINDOW_MS + 30_000)
            .invoke_async(&mut broker)
            .await
            .map_err(|_| chat::unavailable())?;
        if !cached.is_empty() {
            let cached: Value = serde_json::from_str(&cached).map_err(|_| chat::unavailable())?;
            if cached["fingerprint"] != fingerprint {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "request ID already used",
                ));
            }
            if cached["pending"] == true {
                return Err(
                    ApiError::new(StatusCode::CONFLICT, "command outcome pending")
                        .with_code("command_pending"),
                );
            }
            return Ok((
                cached["status"].as_u64().ok_or_else(invalid)? as u16,
                cached["body"].clone(),
            ));
        }
        Some((key, fingerprint, broker))
    } else {
        None
    };
    let outcome: Result<(u16, Value), ApiError> = async {
        let app = state
            .application
            .state
            .as_ref()
            .map(|app| {
                state
                    .application
                    .router
                    .get_or_init(|| crate::gateway_command_app(app.clone()))
                    .clone()
            })
            .ok_or_else(chat::unavailable)?;
        let mut headers = (*identity.headers).clone();
        headers.insert("content-type", "application/json".parse().unwrap());
        if let Some(token) = &command.token {
            headers.insert("x-caper-media-token", token.parse().map_err(|_| invalid())?);
        }
        if let Some(token) = &command.chat_token {
            headers.insert("x-caper-chat-token", token.parse().map_err(|_| invalid())?);
        }
        let path = match operation {
            Some(operation) => match &command.channel_id {
                Some(channel) if valid_id(channel) => {
                    format!("/api/channels/{channel}/media/{operation}")
                }
                Some(_) => return Err(invalid()),
                None => format!("/api/media/{operation}"),
            },
            None => {
                let channel = command
                    .channel_id
                    .as_deref()
                    .filter(|id| valid_id(id))
                    .ok_or_else(invalid)?;
                format!("/api/chat/channels/{channel}/typing")
            }
        };
        let mut request = Request::builder()
            .method(if operation == Some("status") {
                "GET"
            } else {
                "POST"
            })
            .uri(path)
            .body(Body::from(
                serde_json::to_vec(&command.body).map_err(|_| invalid())?,
            ))
            .map_err(|_| invalid())?;
        *request.headers_mut() = headers;
        // Fixed operations dispatch into the SAME authorization/state-machine handlers
        // as HTTP, not a provider proxy or a second implementation of media rules.
        let response = tokio::time::timeout(Duration::from_secs(25), app.oneshot(request))
            .await
            .map_err(|_| chat::unavailable())?
            .unwrap();
        let status = response.status().as_u16();
        let bytes = to_bytes(response.into_body(), 128 * 1024)
            .await
            .map_err(|_| chat::unavailable())?;
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            match serde_json::from_slice(&bytes) {
                Ok(body) => body,
                // Extractor rejections (for example an unknown field) are plain text.
                // Keep their 4xx status so clients can tell a refused request, which
                // never ran, from an unavailable service.
                Err(_) if (400..500).contains(&status) => json!({"error":"invalid request"}),
                Err(_) => return Err(chat::unavailable()),
            }
        };
        Ok((status, body))
    }
    .await;
    match outcome {
        Ok((status, body)) => {
            if let Some((key, fingerprint, mut broker)) = receipt {
                let saved =
                    json!({"fingerprint":fingerprint,"status":status,"body":body}).to_string();
                let _: () = redis::cmd("SET")
                    .arg(&key)
                    .arg(saved)
                    .arg("PX")
                    .arg(COMMAND_WINDOW_MS + 30_000)
                    .query_async(&mut broker)
                    .await
                    .map_err(|_| chat::unavailable())?;
            }
            Ok((status, body))
        }
        Err(error) => {
            // Release the pending claim when dispatch failed before a response
            // could be cached, so retries do not stall on 409 command_pending.
            if let Some((key, _, mut broker)) = receipt {
                let _ = redis::cmd("DEL")
                    .arg(&key)
                    .query_async::<()>(&mut broker)
                    .await;
            }
            Err(error)
        }
    }
}

fn valid_id(id: &str) -> bool {
    id.len() == 12 && id.bytes().all(|c| c.is_ascii_alphanumeric())
}
