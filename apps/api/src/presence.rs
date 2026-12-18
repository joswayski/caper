//! Ephemeral account presence backed by one bounded Valkey hash per user.
//!
//! Each gateway socket owns a distinct hash field. Leases use Valkey's clock so
//! gateways do not need synchronized clocks, while activity age preserves the
//! browser's activity baseline across background heartbeats.

use crate::ApiError;
use axum::http::StatusCode;
use redis::aio::MultiplexedConnection;
use serde_json::{Value, json};
use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};
use tokio::sync::Mutex;

const IO_TIMEOUT: Duration = Duration::from_secs(3);
const LEASE: Duration = Duration::from_secs(40);
const KEY_GRACE: Duration = Duration::from_secs(40);
const MAX_SESSIONS: u64 = 32;

const RENEW: &str = r#"
local clock = redis.call('TIME')
local now = tonumber(clock[1]) * 1000 + math.floor(tonumber(clock[2]) / 1000)
local entries = redis.call('HGETALL', KEYS[1])
local previous = nil
local sessions = 0
local has_self = false
local other_active = false
local idle_ms = tonumber(ARGV[3])

for i = 1, #entries, 2 do
    local connection = entries[i]
    if connection == '__status' then
        previous = entries[i + 1]
    else
        local lease, activity = string.match(entries[i + 1], '^(%d+):(%d+)$')
        if not lease or tonumber(lease) <= now then
            redis.call('HDEL', KEYS[1], connection)
        else
            sessions = sessions + 1
            if connection == ARGV[1] then
                has_self = true
            elseif now - tonumber(activity) < idle_ms then
                other_active = true
            end
        end
    end
end

local rejected = false
local self_active = false
if not has_self and sessions >= tonumber(ARGV[8]) then
    rejected = true
else
    local age = math.min(tonumber(ARGV[2]), idle_ms)
    local activity = math.max(0, now - age)
    local value = string.format('%.0f:%.0f', now + tonumber(ARGV[4]), activity)
    redis.call('HSET', KEYS[1], ARGV[1], value)
    self_active = (now - activity) < idle_ms
end

local current = (other_active or self_active) and 'online' or 'idle'
local prev_status = previous or 'offline'
if current ~= previous then
    redis.call('HSET', KEYS[1], '__status', current)
end
if not rejected then redis.call('PEXPIRE', KEYS[1], ARGV[5]) end
if current ~= prev_status then
    redis.call('PUBLISH', ARGV[6], cjson.encode({userId = ARGV[7], status = current}))
end
if rejected then return -1 end
return 1
"#;

const STATUS: &str = r#"
local clock = redis.call('TIME')
local now = tonumber(clock[1]) * 1000 + math.floor(tonumber(clock[2]) / 1000)
local entries = redis.call('HGETALL', KEYS[1])
local previous = nil
local connected = false
local active = false
local idle_ms = tonumber(ARGV[1])

for i = 1, #entries, 2 do
    local connection = entries[i]
    if connection == '__status' then
        previous = entries[i + 1]
    else
        local lease, activity = string.match(entries[i + 1], '^(%d+):(%d+)$')
        if not lease or tonumber(lease) <= now then
            redis.call('HDEL', KEYS[1], connection)
        else
            connected = true
            if now - tonumber(activity) < idle_ms then active = true end
        end
    end
end

local current = 'offline'
if active then
    current = 'online'
elseif connected then
    current = 'idle'
end

if current == 'offline' then
    if #entries > 0 then redis.call('DEL', KEYS[1]) end
elseif current ~= previous then
    redis.call('HSET', KEYS[1], '__status', current)
end
if previous and current ~= previous then
    redis.call('PUBLISH', ARGV[2], cjson.encode({userId = ARGV[3], status = current}))
end
return current
"#;

// Read-only: `{tag, age}` pairs, flattened, for connections in use right now (a
// live lease and activity within the idle timeout); `age` is milliseconds since
// that connection's last input. A connection ID without a tag, from an older
// gateway, reports an empty tag, which matches no session.
const ACTIVE_SESSIONS: &str = r#"
local clock = redis.call('TIME')
local now = tonumber(clock[1]) * 1000 + math.floor(tonumber(clock[2]) / 1000)
local entries = redis.call('HGETALL', KEYS[1])
local sessions = {}

for i = 1, #entries, 2 do
    local connection = entries[i]
    if connection ~= '__status' then
        local lease, activity = string.match(entries[i + 1], '^(%d+):(%d+)$')
        if lease and tonumber(lease) > now and now - tonumber(activity) < tonumber(ARGV[1]) then
            table.insert(sessions, string.match(connection, '^([^:]*):') or '')
            table.insert(sessions, math.max(0, now - tonumber(activity)))
        end
    end
end
return sessions
"#;

// Hashed once; per-user pipelines send the 40-byte SHA instead of the source.
static RENEW_SCRIPT: LazyLock<redis::Script> = LazyLock::new(|| redis::Script::new(RENEW));
static STATUS_SCRIPT: LazyLock<redis::Script> = LazyLock::new(|| redis::Script::new(STATUS));
static ACTIVE_SESSIONS_SCRIPT: LazyLock<redis::Script> =
    LazyLock::new(|| redis::Script::new(ACTIVE_SESSIONS));

/// Runs `script` once per user in one pipeline by SHA; `args` adds that
/// user's keys and arguments. When Valkey has not cached the script (NOSCRIPT,
/// after a restart or failover), every command in the pipeline failed without
/// running, so load it and send the pipeline once more.
async fn eval_each<T: redis::FromRedisValue>(
    broker: &mut MultiplexedConnection,
    script: &redis::Script,
    users: &[String],
    args: impl Fn(&mut redis::Cmd, &str),
) -> redis::RedisResult<T> {
    let mut pipeline = redis::pipe();
    for user in users {
        let mut command = redis::cmd("EVALSHA");
        command.arg(script.get_hash());
        args(&mut command, user);
        pipeline.add_command(command);
    }
    match pipeline.query_async(broker).await {
        Err(error) if error.kind() == redis::ErrorKind::NoScriptError => {
            script.load_async(broker).await?;
            pipeline.query_async(broker).await
        }
        result => result,
    }
}

/// Session tag and input age (ms) of each active connection of one user.
pub(crate) type Sessions = Vec<(String, u64)>;

/// Whether a different sign-in session saw input more recently than `own`:
/// alerts belong to the device in use, so this one stays quiet. With no active
/// connection of its own, any active session elsewhere is more recent.
pub(crate) fn used_more_recently_elsewhere(sessions: &[(String, u64)], own: &str) -> bool {
    let own_age = sessions
        .iter()
        .filter(|(tag, _)| tag == own)
        .map(|(_, age)| *age)
        .min();
    sessions
        .iter()
        .any(|(tag, age)| tag != own && own_age.is_none_or(|own_age| *age < own_age))
}

/// The tag of an account session: the first 8 bytes of its token hash in
/// lowercase hex. Push devices are compared to connections by this tag.
pub(crate) fn session_tag(token_hash: &[u8]) -> String {
    token_hash
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Gateway connection IDs are `{tag}:{uuid}`, with `guest` for no account.
pub(crate) fn connection_id(token_hash: Option<&[u8]>) -> String {
    format!(
        "{}:{}",
        token_hash.map_or_else(|| "guest".to_owned(), session_tag),
        uuid::Uuid::new_v4()
    )
}

fn unavailable() -> ApiError {
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "presence unavailable")
}

/// The broker's reason, which callers only see as "presence unavailable".
fn failed(operation: &'static str, error: &redis::RedisError) {
    tracing::warn!(event_name = "presence_broker_failed", operation, %error, "presence broker call failed");
}

fn milliseconds(duration: Duration) -> u64 {
    duration.as_millis().min(i64::MAX as u128) as u64
}

fn key(user: &str) -> String {
    // The user ID is the hash tag, so every key touched by one invocation is
    // cluster-compatible without putting different users in the same slot.
    format!("caper:presence:v1:{{{user}}}:sessions")
}

/// Every account's status transitions, `{userId, status}`, on one topic that
/// each gateway subscribes to. Anything else that changes how a status shows
/// (Do Not Disturb) publishes `{userId}` here so gateways read it again.
pub(crate) const CHANGES_TOPIC: &str = "caper:presence:changes:v1";

#[derive(Clone)]
pub(crate) struct Presence {
    shared: Arc<Shared>,
    idle_timeout_ms: u64,
}

struct Shared {
    client: redis::Client,
    connection: std::sync::RwLock<MultiplexedConnection>,
    repairing: Mutex<()>,
}

impl Presence {
    pub(crate) async fn new(
        broker: &redis::Client,
        idle_timeout: Duration,
    ) -> Result<Self, ApiError> {
        let connection = Self::connect(broker).await?;
        Ok(Self {
            shared: Arc::new(Shared {
                client: broker.clone(),
                connection: std::sync::RwLock::new(connection),
                repairing: Mutex::new(()),
            }),
            idle_timeout_ms: milliseconds(idle_timeout),
        })
    }

    async fn connect(broker: &redis::Client) -> Result<MultiplexedConnection, ApiError> {
        let config = redis::AsyncConnectionConfig::new()
            .set_connection_timeout(IO_TIMEOUT)
            .set_response_timeout(IO_TIMEOUT);
        let mut connection = broker
            .get_multiplexed_async_connection_with_config(&config)
            .await
            .map_err(|_| unavailable())?;
        redis::cmd("PING")
            .query_async::<()>(&mut connection)
            .await
            .map_err(|_| unavailable())?;
        Ok(connection)
    }

    async fn connection(&self) -> MultiplexedConnection {
        self.shared.connection.read().unwrap().clone()
    }

    async fn repair(&self) {
        // One repair at a time, and no network I/O under the connection lock:
        // against a broker that stopped answering, each PING and reconnect
        // waits out its timeout, and callers queued on that lock would park
        // every gateway socket behind it. A caller that finds a repair already
        // running leaves it to that one. Never replay the operation whose
        // result became unknown: only prepare a connection for the next call.
        let Ok(_repairing) = self.shared.repairing.try_lock() else {
            return;
        };
        let mut current = self.connection().await;
        if redis::cmd("PING")
            .query_async::<()>(&mut current)
            .await
            .is_ok()
        {
            return;
        }
        if let Ok(connection) = Self::connect(&self.shared.client).await {
            *self.shared.connection.write().unwrap() = connection;
        }
    }

    pub(crate) async fn renew(
        &self,
        user: &str,
        connection: &str,
        activity_age_ms: u64,
    ) -> Result<(), ApiError> {
        let mut broker = self.connection().await;
        let renewed = match RENEW_SCRIPT
            .key(key(user))
            .arg(connection)
            // Ages beyond the idle boundary are equivalent and can exceed Lua's
            // exact integer range after a long-suspended browser resumes.
            .arg(activity_age_ms.min(self.idle_timeout_ms))
            .arg(self.idle_timeout_ms)
            .arg(milliseconds(LEASE))
            .arg(milliseconds(LEASE.saturating_add(KEY_GRACE)))
            .arg(CHANGES_TOPIC)
            .arg(user)
            .arg(MAX_SESSIONS)
            .invoke_async::<i64>(&mut broker)
            .await
        {
            Ok(renewed) => renewed,
            Err(error) => {
                failed("renew", &error);
                self.repair().await;
                return Err(unavailable());
            }
        };
        if renewed < 0 {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "too many presence sessions",
            ));
        }
        Ok(())
    }

    pub(crate) async fn statuses(&self, users: &[String]) -> Result<Vec<Value>, ApiError> {
        if users.is_empty() {
            return Ok(Vec::new());
        }
        let mut broker = self.connection().await;
        let idle = self.idle_timeout_ms;
        let statuses: Vec<String> =
            match eval_each(&mut broker, &STATUS_SCRIPT, users, |command, user| {
                command
                    .arg(1)
                    .arg(key(user))
                    .arg(idle)
                    .arg(CHANGES_TOPIC)
                    .arg(user);
            })
            .await
            {
                Ok(statuses) => statuses,
                Err(error) => {
                    failed("statuses", &error);
                    self.repair().await;
                    return Err(unavailable());
                }
            };
        Ok(users
            .iter()
            .zip(statuses)
            .map(|(user, status)| json!({"userId": user, "status": status}))
            .collect())
    }
}

impl Presence {
    /// For each user, the session tags and input ages of their active
    /// connections (see `ACTIVE_SESSIONS`), in the same order as `users`.
    /// Never modifies state.
    pub(crate) async fn active_sessions(
        &self,
        users: &[String],
    ) -> Result<Vec<Sessions>, ApiError> {
        self.sessions(users, self.idle_timeout_ms).await
    }

    /// Like [`Presence::active_sessions`], but every connection with a live
    /// lease counts, however long ago its input was: an idle tab still shows
    /// the account feed's alerts.
    pub(crate) async fn connected_sessions(
        &self,
        users: &[String],
    ) -> Result<Vec<Sessions>, ApiError> {
        // Beyond any stored activity age (renewals cap it at the idle timeout).
        self.sessions(users, 1 << 50).await
    }

    async fn sessions(&self, users: &[String], idle_ms: u64) -> Result<Vec<Sessions>, ApiError> {
        if users.is_empty() {
            return Ok(Vec::new());
        }
        let mut broker = self.connection().await;
        match eval_each::<Vec<Vec<redis::Value>>>(
            &mut broker,
            &ACTIVE_SESSIONS_SCRIPT,
            users,
            |command, user| {
                command.arg(1).arg(key(user)).arg(idle_ms);
            },
        )
        .await
        {
            Ok(users) => Ok(users
                .into_iter()
                .map(|flat| {
                    flat.as_chunks::<2>()
                        .0
                        .iter()
                        .filter_map(|[tag, age]| {
                            Some((
                                redis::from_redis_value(tag).ok()?,
                                redis::from_redis_value(age).ok()?,
                            ))
                        })
                        .collect()
                })
                .collect()),
            Err(error) => {
                failed("active_sessions", &error);
                self.repair().await;
                Err(unavailable())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;

    #[test]
    fn keys_are_cluster_scoped() {
        assert_eq!(key("user123"), "caper:presence:v1:{user123}:sessions");
    }

    #[test]
    fn connection_ids_carry_the_session_tag() {
        let hash = [0xab_u8, 1, 2, 3, 4, 5, 6, 7, 8, 9];
        assert_eq!(session_tag(&hash), "ab01020304050607");
        let id = connection_id(Some(&hash));
        let (tag, uuid) = id.split_once(':').unwrap();
        assert_eq!(tag, "ab01020304050607");
        assert!(uuid::Uuid::parse_str(uuid).is_ok());
        assert!(connection_id(None).starts_with("guest:"));
    }

    #[tokio::test]
    #[ignore = "requires disposable TEST_VALKEY_URL"]
    async fn active_sessions_report_tags_of_recently_active_connections_only() {
        let (presence, broker, user) = disposable().await;
        let idle = format!("presence{}", uuid::Uuid::new_v4().simple());
        assert_eq!(
            presence
                .active_sessions(&[user.clone(), idle.clone()])
                .await
                .unwrap(),
            vec![Sessions::new(), Vec::new()]
        );
        presence
            .renew(&user, "0011223344556677:socket", 0)
            .await
            .unwrap();
        presence.renew(&user, "legacy-socket", 60).await.unwrap();
        // Connected but past the idle timeout (100ms here): not active.
        presence
            .renew(&idle, "8899aabbccddeeff:socket", 500)
            .await
            .unwrap();
        let mut active = presence
            .active_sessions(&[user.clone(), idle.clone()])
            .await
            .unwrap();
        active[0].sort();
        let tags: Vec<&str> = active[0].iter().map(|(tag, _)| tag.as_str()).collect();
        assert_eq!(tags, ["", "0011223344556677"]);
        assert!(active[1].is_empty());
        // Ages count from each connection's last input.
        let (legacy, tagged) = (active[0][0].1, active[0][1].1);
        assert!((60..100).contains(&legacy), "{legacy}");
        assert!(tagged < legacy, "{tagged} < {legacy}");
        let mut connection = broker.get_multiplexed_async_connection().await.unwrap();
        for key in [key(&user), key(&idle)] {
            redis::cmd("DEL")
                .arg(key)
                .query_async::<()>(&mut connection)
                .await
                .unwrap();
        }
    }

    #[test]
    fn the_most_recently_used_session_alerts() {
        let sessions = |list: &[(&str, u64)]| -> Sessions {
            list.iter()
                .map(|(tag, age)| (tag.to_string(), *age))
                .collect()
        };
        // A session's newest connection counts: the desk's 900 ms beats the phone.
        let both = sessions(&[("desk", 300_000), ("phone", 60_000), ("desk", 900)]);
        assert!(
            used_more_recently_elsewhere(&both, "phone"),
            "desk's newest connection wins"
        );
        assert!(!used_more_recently_elsewhere(
            &sessions(&[("desk", 300_000), ("phone", 60_000)]),
            "phone"
        ));
        assert!(used_more_recently_elsewhere(
            &sessions(&[("desk", 300_000), ("phone", 60_000)]),
            "desk"
        ));
        // No active connection of its own: anything active elsewhere is newer.
        assert!(used_more_recently_elsewhere(
            &sessions(&[("desk", 500_000)]),
            "phone"
        ));
        assert!(!used_more_recently_elsewhere(
            &sessions(&[("phone", 1)]),
            "phone"
        ));
        assert!(!used_more_recently_elsewhere(&[], "phone"));
        // Same input age is not "more recent".
        assert!(!used_more_recently_elsewhere(
            &sessions(&[("desk", 5), ("phone", 5)]),
            "phone"
        ));
    }

    #[test]
    fn key_ttl_is_bounded_independently_of_idle_timeout() {
        let idle_timeout = Duration::from_secs(600);
        assert!(LEASE.saturating_add(KEY_GRACE) < idle_timeout);
        assert_eq!(milliseconds(LEASE.saturating_add(KEY_GRACE)), 80_000);
    }

    async fn disposable() -> (Presence, redis::Client, String) {
        let url = std::env::var("TEST_VALKEY_URL")
            .expect("set TEST_VALKEY_URL to a disposable Valkey instance");
        let broker = redis::Client::open(url).unwrap();
        let user = format!("presence{}", uuid::Uuid::new_v4().simple());
        let presence = Presence::new(&broker, Duration::from_millis(100))
            .await
            .unwrap();
        (presence, broker, user)
    }

    async fn kill_connection(presence: &Presence, broker: &redis::Client) {
        let mut connection = presence.connection().await;
        let id: i64 = redis::cmd("CLIENT")
            .arg("ID")
            .query_async(&mut connection)
            .await
            .unwrap();
        let mut admin = broker.get_multiplexed_async_connection().await.unwrap();
        assert_eq!(
            redis::cmd("CLIENT")
                .arg("KILL")
                .arg("ID")
                .arg(id)
                .query_async::<i64>(&mut admin)
                .await
                .unwrap(),
            1
        );
    }

    #[tokio::test]
    #[ignore = "requires disposable TEST_VALKEY_URL"]
    async fn aggregates_independent_sessions_and_preserves_activity_age() {
        let (presence, broker, user) = disposable().await;
        assert_eq!(
            presence
                .statuses(std::slice::from_ref(&user))
                .await
                .unwrap(),
            vec![json!({"userId": user, "status": "offline"})]
        );

        presence.renew(&user, "old-socket", 80).await.unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert_eq!(
            presence
                .statuses(std::slice::from_ref(&user))
                .await
                .unwrap()[0]["status"],
            "idle"
        );

        presence.renew(&user, "new-socket", 0).await.unwrap();
        assert_eq!(
            presence
                .statuses(std::slice::from_ref(&user))
                .await
                .unwrap()[0]["status"],
            "online"
        );

        let mut connection = broker.get_multiplexed_async_connection().await.unwrap();
        redis::cmd("HSET")
            .arg(key(&user))
            .arg("old-socket")
            .arg("0:0")
            .query_async::<()>(&mut connection)
            .await
            .unwrap();
        // Expiring the old socket must not erase the independently leased one.
        assert_eq!(
            presence
                .statuses(std::slice::from_ref(&user))
                .await
                .unwrap()[0]["status"],
            "online"
        );
        redis::cmd("DEL")
            .arg(key(&user))
            .query_async::<()>(&mut connection)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires disposable TEST_VALKEY_URL"]
    async fn pipelines_ordered_statuses_and_rejects_a_thirty_third_session() {
        let (presence, broker, user) = disposable().await;
        for index in 0..MAX_SESSIONS {
            presence
                .renew(&user, &format!("socket-{index}"), 0)
                .await
                .unwrap();
        }
        let error = presence
            .renew(&user, "socket-over-limit", 0)
            .await
            .unwrap_err();
        assert_eq!(error.status, StatusCode::TOO_MANY_REQUESTS);

        let offline = format!("presence{}", uuid::Uuid::new_v4().simple());
        assert_eq!(
            presence
                .statuses(&[offline.clone(), user.clone()])
                .await
                .unwrap(),
            vec![
                json!({"userId": offline, "status": "offline"}),
                json!({"userId": user, "status": "online"}),
            ]
        );
        let mut connection = broker.get_multiplexed_async_connection().await.unwrap();
        redis::cmd("DEL")
            .arg(key(&user))
            .query_async::<()>(&mut connection)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires disposable TEST_VALKEY_URL"]
    async fn publishes_only_aggregate_transitions_including_sweep_to_offline() {
        let (presence, broker, user) = disposable().await;
        let mut subscriber = broker.get_async_pubsub().await.unwrap();
        subscriber.subscribe(CHANGES_TOPIC).await.unwrap();
        // Other tests share the topic: keep only this user's transitions.
        let messages = subscriber.on_message().filter_map(|message| {
            let user = user.clone();
            async move {
                let payload = message.get_payload::<String>().ok()?;
                let value = serde_json::from_str::<Value>(&payload).ok()?;
                (value["userId"] == user.as_str()).then_some(value)
            }
        });
        let mut messages = std::pin::pin!(messages);

        presence.renew(&user, "socket", 0).await.unwrap();
        let online = tokio::time::timeout(Duration::from_secs(1), messages.next())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(online, json!({"userId": user, "status": "online"}));

        presence.renew(&user, "socket", 0).await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(20), messages.next())
                .await
                .is_err()
        );

        let mut connection = broker.get_multiplexed_async_connection().await.unwrap();
        redis::cmd("HSET")
            .arg(key(&user))
            .arg("socket")
            .arg("0:0")
            .query_async::<()>(&mut connection)
            .await
            .unwrap();
        assert_eq!(
            presence
                .statuses(std::slice::from_ref(&user))
                .await
                .unwrap()[0]["status"],
            "offline"
        );
        let offline = tokio::time::timeout(Duration::from_secs(1), messages.next())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(offline, json!({"userId": user, "status": "offline"}));
    }

    #[tokio::test]
    #[ignore = "requires disposable TEST_VALKEY_URL with CLIENT KILL permission"]
    async fn repairs_after_failed_reads_and_renews_without_replaying_them() {
        let (presence, broker, user) = disposable().await;

        kill_connection(&presence, &broker).await;
        assert!(
            presence
                .statuses(std::slice::from_ref(&user))
                .await
                .is_err()
        );
        presence.renew(&user, "socket", 0).await.unwrap();
        assert_eq!(
            presence
                .statuses(std::slice::from_ref(&user))
                .await
                .unwrap()[0]["status"],
            "online"
        );

        kill_connection(&presence, &broker).await;
        assert!(presence.renew(&user, "socket", 0).await.is_err());
        assert_eq!(
            presence
                .statuses(std::slice::from_ref(&user))
                .await
                .unwrap()[0]["status"],
            "online"
        );

        let mut connection = broker.get_multiplexed_async_connection().await.unwrap();
        redis::cmd("DEL")
            .arg(key(&user))
            .query_async::<()>(&mut connection)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires disposable TEST_VALKEY_URL"]
    async fn stored_key_ttl_is_bounded_with_a_ten_minute_idle_timeout() {
        let url = std::env::var("TEST_VALKEY_URL")
            .expect("set TEST_VALKEY_URL to a disposable Valkey instance");
        let broker = redis::Client::open(url).unwrap();
        let presence = Presence::new(&broker, Duration::from_secs(600))
            .await
            .unwrap();
        let user = format!("presence{}", uuid::Uuid::new_v4().simple());
        presence.renew(&user, "socket", 0).await.unwrap();

        let mut connection = broker.get_multiplexed_async_connection().await.unwrap();
        let ttl: i64 = redis::cmd("PTTL")
            .arg(key(&user))
            .query_async(&mut connection)
            .await
            .unwrap();
        assert!(ttl > 0 && ttl <= 80_000, "unexpected TTL: {ttl}");
        redis::cmd("DEL")
            .arg(key(&user))
            .query_async::<()>(&mut connection)
            .await
            .unwrap();
    }
}
