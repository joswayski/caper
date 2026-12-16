//! Shared state for bounded channel rooms. Transactions contain only state
//! changes: provider HTTP requests must never run inside a retryable closure.
use super::*;
use redis::aio::{MultiplexedConnection, PubSub};
use std::{
    ops::{Add, Sub},
    sync::atomic::{AtomicBool, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::Semaphore;

const IO_TIMEOUT: Duration = Duration::from_secs(3);
const KEY: &str = "caper:{general}:v1:state";

/// Absolute UTC milliseconds, not a process-relative Instant. Hosts must have
/// synchronized clocks; elapsed calculations saturate during clock correction.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Timestamp(u64);
impl Timestamp {
    pub fn now() -> Self {
        Self(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
        )
    }
    pub fn elapsed(self) -> Duration {
        Self::now().duration_since(self)
    }
    pub fn duration_since(self, earlier: Self) -> Duration {
        Duration::from_millis(self.0.saturating_sub(earlier.0))
    }
    pub fn millis(self) -> i64 {
        i64::try_from(self.0).unwrap_or(i64::MAX)
    }
}
impl Add<Duration> for Timestamp {
    type Output = Self;
    fn add(self, rhs: Duration) -> Self {
        Self(self.0.saturating_add(rhs.as_millis() as u64))
    }
}
impl Sub<Duration> for Timestamp {
    type Output = Self;
    fn sub(self, rhs: Duration) -> Self {
        Self(self.0.saturating_sub(rhs.as_millis() as u64))
    }
}

fn unavailable() -> ApiError {
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "media state unavailable")
}

pub(crate) fn validate_url(url: &str, allow_insecure: bool) -> Result<(), ApiError> {
    let parsed = reqwest::Url::parse(url).map_err(|_| unavailable())?;
    let local = matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
        || (allow_insecure && parsed.host_str() == Some("valkey"));
    if !matches!(parsed.scheme(), "redis" | "rediss")
        || (!local && (parsed.scheme() != "rediss" || parsed.password().is_none()))
        || parsed.fragment().is_some()
    {
        return Err(unavailable());
    }
    Ok(())
}

enum ReadError {
    Io,
    Schema,
}

const MAX_IDLE_TRANSACTIONS: usize = 2;
const TRANSACTION_IDLE_TTL: Duration = Duration::from_secs(60);

pub(super) struct ValkeyStore {
    client: redis::Client,
    reads: Mutex<(u64, MultiplexedConnection)>,
    repairing: Mutex<()>,
    transactions: Mutex<Vec<(MultiplexedConnection, tokio::time::Instant)>>,
    slots: Semaphore,
    room_locks: std::sync::Mutex<HashMap<String, std::sync::Weak<Mutex<()>>>>,
    key: String,
    topic: String,
    subscribed: Arc<AtomicBool>,
    listener: std::sync::Mutex<Option<tokio::task::AbortHandle>>,
}

impl Drop for ValkeyStore {
    fn drop(&mut self) {
        if let Some(listener) = self.listener.get_mut().unwrap().take() {
            listener.abort();
        }
    }
}

impl ValkeyStore {
    async fn open_multiplexed(client: &redis::Client) -> Result<MultiplexedConnection, ApiError> {
        // Keep the socket response timeout just under AppState's outer IO_TIMEOUT
        // so a silently wedged TCP connection surfaces as ReadError::Io and triggers repair.
        let response_timeout = IO_TIMEOUT
            .checked_sub(Duration::from_millis(400))
            .unwrap_or(IO_TIMEOUT);
        let config = redis::AsyncConnectionConfig::new()
            .set_connection_timeout(IO_TIMEOUT)
            .set_response_timeout(response_timeout);
        client
            .get_multiplexed_async_connection_with_config(&config)
            .await
            .map_err(|_| unavailable())
    }

    async fn connect(url: &str, key: &str) -> Result<(Arc<Self>, PubSub), ApiError> {
        // Process-only opt-in, matching DATABASE_ALLOW_INSECURE: a hosted secret
        // cannot disable transport requirements. Only the Compose hostname qualifies.
        let allow_insecure = std::env::var("VALKEY_ALLOW_INSECURE")
            .ok()
            .is_some_and(|value| value == "true" || value == "1");
        validate_url(url, allow_insecure)?;
        let client = redis::Client::open(url).map_err(|_| unavailable())?;
        let reads = Self::open_multiplexed(&client).await?;
        let mut pubsub = client.get_async_pubsub().await.map_err(|_| unavailable())?;
        let topic = format!("{key}:changed");
        pubsub.subscribe(&topic).await.map_err(|_| unavailable())?;
        let store = Arc::new(Self {
            client,
            reads: Mutex::new((0, reads)),
            repairing: Mutex::new(()),
            transactions: Mutex::new(Vec::new()),
            // Bound concurrent transaction connections while letting unrelated
            // voice rooms mutate concurrently (same-room writers serialize via room_locks).
            slots: Semaphore::new(8),
            room_locks: std::sync::Mutex::new(HashMap::new()),
            key: key.into(),
            topic,
            subscribed: Arc::new(AtomicBool::new(true)),
            listener: std::sync::Mutex::new(None),
        });
        // Validate schema before accepting traffic, including after an upgrade.
        store.read(None).await?;
        Ok((store, pubsub))
    }

    fn room_key(&self, channel: Option<&str>) -> String {
        channel.map_or_else(
            || self.key.clone(),
            |id| format!("{}:channel:{id}", self.key),
        )
    }

    async fn repair_reads(&self, failed_gen: u64) -> Result<MultiplexedConnection, ApiError> {
        let _repair = self.repairing.try_lock().map_err(|_| unavailable())?;
        {
            let guard = self.reads.lock().await;
            if guard.0 != failed_gen {
                return Ok(guard.1.clone());
            }
        }
        let connection = Self::open_multiplexed(&self.client).await?;
        let mut guard = self.reads.lock().await;
        if guard.0 == failed_gen {
            guard.0 = guard.0.wrapping_add(1);
            guard.1 = connection.clone();
            Ok(connection)
        } else {
            Ok(guard.1.clone())
        }
    }

    pub(super) async fn active_channels(&self) -> Result<Vec<String>, ApiError> {
        tokio::time::timeout(IO_TIMEOUT, async {
            let active_key = format!("{}:active", self.key);
            let (generation, mut connection) = self.reads.lock().await.clone();
            match redis::cmd("SMEMBERS")
                .arg(&active_key)
                .query_async::<Vec<String>>(&mut connection)
                .await
            {
                Ok(channels) => Ok(channels),
                Err(_) => {
                    let mut connection = self.repair_reads(generation).await?;
                    redis::cmd("SMEMBERS")
                        .arg(&active_key)
                        .query_async(&mut connection)
                        .await
                        .map_err(|_| unavailable())
                }
            }
        })
        .await
        .map_err(|_| unavailable())?
    }

    async fn read_connection(
        &self,
        connection: &mut MultiplexedConnection,
        key: &str,
    ) -> Result<(Registry, HashMap<String, String>), ReadError> {
        let fields: HashMap<String, String> = redis::cmd("HGETALL")
            .arg(key)
            .query_async(connection)
            .await
            .map_err(|_| ReadError::Io)?;
        if fields.is_empty() {
            return Ok((Registry::default(), fields));
        }
        let meta = fields.get("meta").ok_or(ReadError::Schema)?;
        let mut state: Registry = serde_json::from_str(meta).map_err(|_| ReadError::Schema)?;
        for (field, value) in fields.iter().filter(|(field, _)| field.as_str() != "meta") {
            let participant: Participant =
                serde_json::from_str(value).map_err(|_| ReadError::Schema)?;
            if field != &participant.id.to_string() {
                return Err(ReadError::Schema);
            }
            state
                .tokens
                .insert(participant.token.clone(), participant.id);
            state.participants.insert(participant.id, participant);
        }
        Ok((state, fields))
    }

    async fn read(&self, channel: Option<&str>) -> Result<Registry, ApiError> {
        if !self.subscribed.load(Ordering::Acquire) {
            return Err(unavailable());
        }
        let key = self.room_key(channel);
        // Establish a fresh connection after an I/O error; never read a local
        // replica/cache as authoritative state.
        let (generation, mut connection) = self.reads.lock().await.clone();
        match self.read_connection(&mut connection, &key).await {
            Ok((state, _)) => Ok(state),
            Err(ReadError::Schema) => Err(unavailable()),
            Err(ReadError::Io) => {
                // Serialize reconnects so a blip doesn't trigger a connection storm.
                let mut connection = self.repair_reads(generation).await?;
                let (state, _) = self
                    .read_connection(&mut connection, &key)
                    .await
                    .map_err(|_| unavailable())?;
                Ok(state)
            }
        }
    }

    fn room_lock(&self, key: &str) -> Arc<Mutex<()>> {
        let mut locks = self.room_locks.lock().unwrap();
        if let Some(existing) = locks.get(key).and_then(std::sync::Weak::upgrade) {
            return existing;
        }
        if locks.len() >= 64 {
            locks.retain(|_, weak| weak.strong_count() > 0);
        }
        let lock = Arc::new(Mutex::new(()));
        locks.insert(key.to_owned(), Arc::downgrade(&lock));
        lock
    }

    async fn update<T>(
        &self,
        channel: Option<&str>,
        update: impl Fn(&mut Registry) -> Result<T, ApiError>,
    ) -> Result<(T, bool, bool), ApiError> {
        if !self.subscribed.load(Ordering::Acquire) {
            return Err(unavailable());
        }
        let key = self.room_key(channel);
        let room_lock = self.room_lock(&key);
        let _room_guard = room_lock.lock().await;
        let _permit = self.slots.acquire().await.map_err(|_| unavailable())?;
        // WATCH is connection-scoped. Never clone/share this connection while
        // a transaction is in progress; errors/cancellation discard it.
        let pooled = {
            let mut pool = self.transactions.lock().await;
            pool.retain(|(_, returned_at)| returned_at.elapsed() < TRANSACTION_IDLE_TTL);
            pool.pop().map(|(conn, _)| conn)
        };
        let mut connection = match pooled {
            Some(connection) => connection,
            None => Self::open_multiplexed(&self.client).await?,
        };
        // AppState::update bounds this entire operation with IO_TIMEOUT. A burst
        // can legitimately lose more than 16 races before its deadline; only a
        // confirmed EXEC conflict is safe to retry, never an ambiguous I/O error.
        let mut backoff_ms = 5u64;
        loop {
            if redis::cmd("WATCH")
                .arg(&key)
                .query_async::<()>(&mut connection)
                .await
                .is_err()
            {
                // A pooled connection may have died during an outage. Reconnect
                // only before any write was sent; never replay an ambiguous EXEC.
                connection = Self::open_multiplexed(&self.client).await?;
                redis::cmd("WATCH")
                    .arg(&key)
                    .query_async::<()>(&mut connection)
                    .await
                    .map_err(|_| unavailable())?;
            }
            let (mut state, raw_before) = self
                .read_connection(&mut connection, &key)
                .await
                .map_err(|_| unavailable())?;
            let before = if raw_before.is_empty() {
                fields(&mut state)?
            } else {
                raw_before
            };
            let visible = public_snapshot(&state);
            let connections = connection_ids(&state);
            let cleanup = state.cleanup.clone();
            let result = match update(&mut state) {
                Ok(result) => result,
                Err(error) => {
                    if redis::cmd("UNWATCH")
                        .query_async::<()>(&mut connection)
                        .await
                        .is_ok()
                    {
                        self.return_transaction(connection).await;
                    }
                    return Err(error);
                }
            };
            let changed = visible != public_snapshot(&state);
            if changed {
                state.revision = state.revision.checked_add(1).ok_or_else(unavailable)?;
            }
            let notify = changed || connections != connection_ids(&state);
            let cleanup_changed = cleanup != state.cleanup;
            let after = fields(&mut state)?;
            if before == after {
                redis::cmd("UNWATCH")
                    .query_async::<()>(&mut connection)
                    .await
                    .map_err(|_| unavailable())?;
                self.return_transaction(connection).await;
                return Ok((result, false, false));
            }
            let mut transaction = redis::pipe();
            transaction.atomic();
            for (field, value) in &after {
                if before.get(field) != Some(value) {
                    transaction.cmd("HSET").arg(&key).arg(field).arg(value);
                }
            }
            for field in before.keys().filter(|field| !after.contains_key(*field)) {
                transaction.cmd("HDEL").arg(&key).arg(field);
            }
            if let Some(channel) = channel {
                // Same hash slot as the room, committed atomically. A fresh pod
                // discovers active calls/cleanup even without new HTTP traffic.
                let active = format!("{}:active", self.key);
                if state.participants.is_empty()
                    && state.reservations.is_empty()
                    && state.cleanup.is_empty()
                {
                    transaction.cmd("SREM").arg(active).arg(channel);
                } else {
                    transaction.cmd("SADD").arg(active).arg(channel);
                }
                // Retain the tiny metadata row: resetting its revision would
                // make connected spectators reject the next call's snapshots.
            }
            if notify {
                transaction
                    .cmd("PUBLISH")
                    .arg(format!("{}:{}", self.topic, channel.unwrap_or("demo")))
                    .arg(json!({"channelId":channel,"revision":state.revision}).to_string());
            }
            let committed: Option<Vec<redis::Value>> = transaction
                .query_async(&mut connection)
                .await
                .map_err(|_| unavailable())?;
            if committed.is_some() {
                self.return_transaction(connection).await;
                return Ok((result, notify, cleanup_changed));
            }
            tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
            backoff_ms = (backoff_ms * 2).min(50);
        }
    }

    async fn return_transaction(&self, connection: MultiplexedConnection) {
        let mut pool = self.transactions.lock().await;
        pool.retain(|(_, returned_at)| returned_at.elapsed() < TRANSACTION_IDLE_TTL);
        if pool.len() < MAX_IDLE_TRANSACTIONS {
            pool.push((connection, tokio::time::Instant::now()));
        }
    }

    fn listen(&self, mut pubsub: PubSub, state: AppState) {
        let client = self.client.clone();
        let topic = self.topic.clone();
        let subscribed = self.subscribed.clone();
        let task = tokio::spawn(async move {
            loop {
                let (mut sink, mut messages) = pubsub.split();
                let mut topics = std::collections::HashSet::<String>::new();
                subscribed.store(true, Ordering::Release);
                // Pub/Sub is lossy: on every resubscription wake existing streams
                // to rebuild from current state, never replay old UI transitions.
                state.events.send_replace(());
                state.notify_rooms(None);
                let mut ping = tokio::time::interval(Duration::from_secs(15));
                loop {
                    tokio::select! {
                        message = messages.next() => {
                            let Some(message) = message else { break; };
                            state.events.send_replace(());
                            let payload = message.get_payload::<String>().ok()
                                .and_then(|text| serde_json::from_str::<Value>(&text).ok());
                            let channel = payload.as_ref().filter(|v| v.is_object())
                                .map(|v| v["channelId"].as_str().map(str::to_owned));
                            // Old API pods send only a revision during cutover.
                            state.notify_rooms(channel.as_ref());
                        },
                        from_tick = async { tokio::select! { _ = ping.tick() => true, _ = state.room_interest.notified() => false } } => {
                            let (next, added_channels): (std::collections::HashSet<String>, Vec<Option<String>>) = {
                                let mut rooms = state.room_events.lock().unwrap();
                                rooms.retain(|_, sender| sender.receiver_count() > 0);
                                let mut next = std::collections::HashSet::with_capacity(rooms.len());
                                let mut added_channels = Vec::new();
                                for id in rooms.keys() {
                                    let room_topic = format!("{topic}:{}", id.as_deref().unwrap_or("demo"));
                                    if !topics.contains(&room_topic) {
                                        added_channels.push(id.clone());
                                    }
                                    next.insert(room_topic);
                                }
                                (next, added_channels)
                            };
                            let added: Vec<_> = next.difference(&topics).cloned().collect();
                            let removed: Vec<_> = topics.difference(&next).cloned().collect();
                            if !from_tick && added.is_empty() && removed.is_empty() {
                                continue;
                            }
                            let result = tokio::time::timeout(IO_TIMEOUT, async {
                                if !added.is_empty() { sink.subscribe(added).await?; }
                                if !removed.is_empty() { sink.unsubscribe(removed).await?; }
                                if from_tick { sink.ping::<Vec<String>>().await?; }
                                Ok::<_, redis::RedisError>(())
                            }).await;
                            if !matches!(result, Ok(Ok(()))) { break; }
                            topics = next;
                            // Registration can race the initial snapshot. Read
                            // again only for newly subscribed rooms to close that loss window.
                            for channel in &added_channels {
                                state.notify_rooms(Some(channel));
                            }
                        }
                    }
                }
                subscribed.store(false, Ordering::Release);
                state.events.send_replace(());
                state.notify_rooms(None);
                drop(sink);
                drop(messages);
                loop {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    let reconnect = async {
                        let mut connection = client.get_async_pubsub().await?;
                        connection.subscribe(&topic).await?;
                        Ok::<_, redis::RedisError>(connection)
                    };
                    if let Ok(Ok(connection)) = tokio::time::timeout(IO_TIMEOUT, reconnect).await {
                        pubsub = connection;
                        break;
                    }
                }
            }
        });
        *self.listener.lock().unwrap() = Some(task.abort_handle());
    }
}

/// The room as hash fields: `meta` without participants or tokens, and one
/// field per participant. Takes `&mut` only to set the participants and tokens
/// aside while `meta` serializes, instead of cloning the room; they are put
/// back before it returns.
fn fields(state: &mut Registry) -> Result<HashMap<String, String>, ApiError> {
    let participants = std::mem::take(&mut state.participants);
    let tokens = std::mem::take(&mut state.tokens);
    let meta = serde_json::to_string(state);
    state.participants = participants;
    state.tokens = tokens;
    let mut result = HashMap::from([("meta".into(), meta.map_err(|_| unavailable())?)]);
    for (id, participant) in &state.participants {
        result.insert(
            id.to_string(),
            serde_json::to_string(participant).map_err(|_| unavailable())?,
        );
    }
    Ok(result)
}

fn connection_ids(state: &Registry) -> std::collections::BTreeMap<Uuid, Option<Uuid>> {
    state
        .participants
        .iter()
        .filter(|(_, p)| p.monitor.is_none() && p.events.is_some())
        .map(|(id, p)| (*id, p.events))
        .collect()
}

impl AppState {
    pub(super) fn room_updates(&self) -> watch::Receiver<()> {
        let receiver = self
            .room_events
            .lock()
            .unwrap()
            .entry(self.media_channel.clone())
            .or_insert_with(|| watch::channel(()).0)
            .subscribe();
        self.room_interest.notify_one();
        receiver
    }

    fn notify_rooms(&self, channel: Option<&Option<String>>) {
        let mut rooms = self.room_events.lock().unwrap();
        // One room's change is a lookup; the listener's ping prunes rooms
        // nobody watches.
        if let Some(channel) = channel {
            if let Some(sender) = rooms.get(channel) {
                sender.send_replace(());
            }
            return;
        }
        rooms.retain(|_, sender| sender.receiver_count() > 0);
        for sender in rooms.values() {
            sender.send_replace(());
        }
    }

    pub(crate) fn media_store_ready(&self) -> bool {
        self.store
            .as_ref()
            .is_none_or(|store| store.subscribed.load(Ordering::Acquire))
    }

    pub async fn enable_shared_media(
        &mut self,
        environment: &RuntimeEnvironment,
    ) -> Result<(), String> {
        if let Some(url) = environment
            .get("VALKEY_URL")
            .filter(|value| !value.trim().is_empty())
        {
            self.connect_media_store(&url, KEY).await.map_err(|_| {
                "VALKEY_URL is invalid or shared media state is unavailable".to_owned()
            })?;
        }
        Ok(())
    }

    pub(super) async fn connect_media_store(
        &mut self,
        url: &str,
        key: &str,
    ) -> Result<(), ApiError> {
        let (store, subscriber) = tokio::time::timeout(IO_TIMEOUT, ValkeyStore::connect(url, key))
            .await
            .map_err(|_| unavailable())??;
        store.listen(subscriber, self.clone());
        self.store = Some(store);
        Ok(())
    }

    pub(super) async fn read<T>(
        &self,
        read: impl FnOnce(&Registry) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        if let Some(store) = &self.store {
            let state = tokio::time::timeout(IO_TIMEOUT, store.read(self.media_channel.as_deref()))
                .await
                .map_err(|_| unavailable())??;
            read(&state)
        } else if let Some(channel) = &self.media_channel {
            let rooms = self.channel_registries.lock().await;
            read(rooms.get(channel).unwrap_or(&Registry::default()))
        } else {
            read(&*self.registry.lock().await)
        }
    }

    pub(super) async fn update<T>(
        &self,
        update: impl Fn(&mut Registry) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        // Shared transactions may rerun this closure; only the committed run's
        // voice changes are returned and recorded.
        let update = |state: &mut Registry| {
            state.session_started_at = voice_session_started_at(state);
            let before = voice_log::activity(state);
            let result = update(state)?;
            state.session_started_at = voice_session_started_at(state);
            Ok((result, voice_log::Changes::between(&before, state)))
        };
        let ((result, voice), notify, cleanup_changed) = if let Some(store) = &self.store {
            tokio::time::timeout(
                IO_TIMEOUT,
                store.update(self.media_channel.as_deref(), update),
            )
            .await
            .map_err(|_| unavailable())??
        } else {
            let mut state = if let Some(channel) = &self.media_channel {
                tokio::sync::MutexGuard::map(self.channel_registries.lock().await, |rooms| {
                    rooms.entry(channel.clone()).or_default()
                })
            } else {
                tokio::sync::MutexGuard::map(self.registry.lock().await, |room| room)
            };
            let mut next = state.clone();
            let result = update(&mut next)?;
            let changed = public_snapshot(&state) != public_snapshot(&next);
            let notify = changed || connection_ids(&state) != connection_ids(&next);
            let cleanup_changed = state.cleanup != next.cleanup;
            if changed {
                next.revision += 1;
            }
            *state = next;
            (result, notify, cleanup_changed)
        };
        self.record_voice(voice);
        if notify {
            self.events.send_replace(());
            self.notify_rooms(Some(&self.media_channel));
        }
        if cleanup_changed {
            self.cleanup_wakeup.notify_one();
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plaintext_compose_requires_opt_in_without_weakening_hosted_urls() {
        for (url, without_opt_in, with_opt_in) in [
            ("redis://valkey:6379", false, true),
            ("redis://localhost:6379", true, true),
            ("redis://127.0.0.1:6379", true, true),
            ("redis://[::1]:6379", true, true),
            ("redis://valkey.example:6379", false, false),
            ("redis://user:password@cache.example:6379", false, false),
            ("rediss://cache.example:6379", false, false),
            ("rediss://user:password@cache.example:6379", true, true),
            ("redis://valkey:6379#fragment", false, false),
            ("https://valkey:6379", false, false),
        ] {
            assert_eq!(validate_url(url, false).is_ok(), without_opt_in, "{url}");
            assert_eq!(validate_url(url, true).is_ok(), with_opt_in, "{url}");
        }
    }
}
