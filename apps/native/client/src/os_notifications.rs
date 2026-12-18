//! Account notifications have their own lifetime, independent of channel navigation.
use crate::media_gateway::{Connection, Failure};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// The signed-in account's Do Not Disturb, as last loaded, saved or pushed
/// by `notifications.updated`. One account per process signs in at a time.
static PAUSED_UNTIL: Mutex<Option<String>> = Mutex::new(None);

pub fn set_paused_until(until: Option<String>) {
    *PAUSED_UNTIL.lock().unwrap() = until;
}

pub fn follow_pause(settings: &crate::model::NotificationSettings) {
    set_paused_until(settings.paused_until.clone());
}

/// Whether Do Not Disturb holds banners back at `now`. The server already
/// suppresses alerts while paused; this covers ones already on their way.
pub fn paused(now: DateTime<Utc>) -> bool {
    crate::notifications::mute(PAUSED_UNTIL.lock().unwrap().as_deref(), now).is_some()
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Alert {
    /// `mention.user`, `feedback`, `space.invitation`, … Older servers
    /// may omit it.
    pub kind: Option<String>,
    /// Absent for invitations and message requests.
    #[serde(default)]
    pub message_id: Option<String>,
    /// Invitations, message requests and voice; absent for messages.
    #[serde(default)]
    pub notification_id: Option<String>,
    /// Present when the message is a thread reply (every kind).
    #[serde(default)]
    pub thread_root_id: Option<String>,
    pub title: String,
    pub body: String,
    pub created_at: String,
    pub sender_avatar_id: Option<i32>,
    /// Who it is from, by name and account; older servers may omit them.
    #[serde(default)]
    pub sender: Option<String>,
    #[serde(default)]
    pub sender_id: Option<String>,
    pub attachment_url: Option<String>,
    pub attachment_content_type: Option<String>,
    pub attachment_size: Option<u64>,
    pub conversation_id: Option<String>,
    pub space_id: Option<String>,
    pub channel_id: Option<String>,
}

impl Alert {
    pub fn invitation(&self) -> bool {
        matches!(
            self.kind.as_deref(),
            Some("space.invitation" | "channel.invitation")
        )
    }
    /// The DM whose call just started (`voice.started` with a
    /// `conversationId` and no space): an incoming call. Space voice
    /// alerts carry `spaceId` and `channelId` instead.
    pub fn direct_call(&self) -> Option<&str> {
        if self.kind.as_deref() != Some("voice.started") || self.space_id.is_some() {
            return None;
        }
        self.conversation_id.as_deref().filter(|id| !id.is_empty())
    }
    pub fn conversation(&self) -> Option<&str> {
        if self.invitation() || self.kind.as_deref() == Some("direct.request") {
            return None;
        }
        self.conversation_id
            .as_deref()
            .or(self.channel_id.as_deref())
    }
    /// Where a click goes: `feedback` first, opening the conversation as
    /// the Caper team at the report, in its thread; then invitations; then a
    /// feedback team member's notification from a space or DM missing from
    /// their lists (`known` false), visited in the reply's thread if it was
    /// one; then the conversation as before.
    pub fn route(&self, feedback_team: bool, known: bool) -> Option<Route> {
        if let Some(direct) = self.direct_call() {
            return Some(Route::Direct(direct.to_owned()));
        }
        if self.kind.as_deref() == Some("voice.started") {
            return Some(Route::Channel {
                space: self.space_id.clone()?,
                channel: self.channel_id.clone()?,
            });
        }
        let visit = |thread: Option<String>| {
            let message = self.message_id.clone()?;
            Some(Route::Visit(crate::feedback::VisitTarget {
                channel: self
                    .conversation_id
                    .clone()
                    .or_else(|| self.channel_id.clone())?,
                thread,
                message,
                reporter: None,
            }))
        };
        if self.kind.as_deref() == Some("feedback") {
            return visit(
                self.thread_root_id
                    .clone()
                    .or_else(|| self.message_id.clone()),
            );
        }
        if self.invitation() {
            return Some(Route::Invitation {
                space: self.space_id.clone()?,
                channel: self.channel_id.clone(),
            });
        }
        if feedback_team
            && !known
            && self.kind.as_deref() != Some("direct.request")
            && let Some(route) = visit(self.thread_root_id.clone())
        {
            return Some(route);
        }
        if let Some(id) = &self.conversation_id {
            return Some(Route::Direct(id.clone()));
        }
        Some(Route::Channel {
            space: self.space_id.clone()?,
            channel: self.channel_id.clone()?,
        })
    }

    /// A message the notification can answer or mark read in place: never
    /// an invitation, a message request or voice.
    pub fn actionable(&self) -> bool {
        self.message_id.as_deref().is_some_and(|id| !id.is_empty())
            && self.notification_id.is_none()
            && !matches!(
                self.kind.as_deref(),
                Some(
                    "space.invitation" | "channel.invitation" | "direct.request" | "voice.started"
                )
            )
    }

    pub fn fresh(&self) -> bool {
        DateTime::parse_from_rfc3339(&self.created_at).is_ok_and(|date| {
            (-30..=120).contains(&(Utc::now() - date.with_timezone(&Utc)).num_seconds())
        })
    }
}

/// What a notification's own buttons ask for, without opening Caper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Reply(String),
    MarkRead,
}

impl Action {
    /// A reply typed into the notification: trimmed, and nothing when empty.
    fn reply(text: &str) -> Option<Self> {
        let text = text.trim();
        (!text.is_empty()).then(|| Self::Reply(text.to_owned()))
    }
}

/// The result of a notification's Reply or Mark as read.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionResult {
    pub badge_count: i64,
    pub message_id: Option<String>,
}

/// What clicking a notification opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Direct(String),
    Channel {
        space: String,
        channel: String,
    },
    /// A space (or private channel) invitation to answer.
    Invitation {
        space: String,
        channel: Option<String>,
    },
    Visit(crate::feedback::VisitTarget),
}

/// How long one shown notification stays up: until the account feed stops
/// (logout, account switch) or its message is deleted and the notification
/// taken back (`notification.retracted`).
#[derive(Clone)]
pub struct Lifetime {
    pub stopped: Arc<AtomicBool>,
    retracted: Arc<AtomicBool>,
}
impl Lifetime {
    pub fn ended(&self) -> bool {
        self.stopped.load(Ordering::Relaxed) || self.retracted.load(Ordering::Relaxed)
    }

    /// Resolves once this lifetime ends or `done` holds, or after `limit`.
    /// A shown notification waits here for as long as it stays up (up to a
    /// day), so it sleeps until [`wake`] instead of polling on a timer.
    async fn until(&self, limit: Duration, done: impl Fn() -> bool) {
        let _ = tokio::time::timeout(limit, async {
            loop {
                // Registered before the check, so a wake in between is kept.
                let woken = WAKE.notified();
                tokio::pin!(woken);
                woken.as_mut().enable();
                if self.ended() || done() {
                    return;
                }
                woken.await;
            }
        })
        .await;
    }
}

/// The longest a shown notification stays removable.
#[cfg_attr(not(any(target_os = "linux", target_os = "windows")), allow(dead_code))]
const SHOWN_FOR: Duration = Duration::from_secs(86_400);

/// Shared by every shown notification; each rechecks its own state.
static WAKE: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// Sends waiting notifications ([`Lifetime::until`]) to recheck after a
/// lifetime ended or a notification was clicked or dismissed.
fn wake() {
    WAKE.notify_waiters();
}

/// How long a retracted id is remembered, so an original arriving after its
/// retraction (another socket, a resumed cursor) is never shown. Alerts older
/// than this are not shown anyway (see [`Alert::fresh`]).
const RETRACTED_MEMORY: Duration = Duration::from_secs(180);

/// The notifications shown or being prepared, by message id, and recently
/// retracted ids. Owned by the account feed's thread.
#[derive(Default)]
struct Retractions {
    shown: HashMap<String, Weak<AtomicBool>>,
    recent: VecDeque<(String, Instant)>,
}
impl Retractions {
    /// The lifetime for a new alert; already ended if its message was
    /// retracted first.
    fn lifetime(&mut self, alert: &Alert, stopped: &Arc<AtomicBool>, now: Instant) -> Lifetime {
        self.forget(now);
        let retracted = Arc::new(AtomicBool::new(false));
        if let Some(id) = &alert.message_id {
            if self.recent.iter().any(|(old, _)| old == id) {
                retracted.store(true, Ordering::Relaxed);
            }
            // Finished notifications drop their lifetimes.
            self.shown.retain(|_, flag| flag.strong_count() > 0);
            self.shown.insert(id.clone(), Arc::downgrade(&retracted));
        }
        Lifetime {
            stopped: stopped.clone(),
            retracted,
        }
    }

    /// Close (or cancel before showing) the notification for `message`.
    fn retract(&mut self, message: &str, now: Instant) {
        self.forget(now);
        if let Some(flag) = self.shown.remove(message).and_then(|flag| flag.upgrade()) {
            flag.store(true, Ordering::Relaxed);
            wake();
        }
        if !self.recent.iter().any(|(old, _)| old == message) {
            self.recent.push_back((message.to_owned(), now));
        }
    }

    fn forget(&mut self, now: Instant) {
        while self
            .recent
            .front()
            .is_some_and(|(_, at)| now.duration_since(*at) >= RETRACTED_MEMORY)
        {
            self.recent.pop_front();
        }
    }
}

pub struct Control {
    stop: Arc<AtomicBool>,
    activity: Arc<Mutex<Instant>>,
    /// The feed's thread, unparked from a reconnect wait by `stop`.
    thread: std::thread::Thread,
}
impl Control {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.unpark();
        wake();
    }
    pub fn activity(&self) {
        if let Ok(mut time) = self.activity.lock() {
            *time = Instant::now();
        }
    }
}
impl Drop for Control {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The account feed: notifications, and the `profiles` subscription's live
/// profile and space changes (`profiles`), on one socket for the sign-in.
/// The feed itself handles `notification.retracted`: the notification shown
/// (or still being prepared) for that message ends, so it closes.
/// `inbox_changed` runs when the inbox count changed without an alert (a
/// reaction, a message notification settings held back, a read elsewhere).
pub fn watch(
    base: &url::Url,
    token: String,
    receive: impl Fn(Alert, Lifetime) + Send + 'static,
    inbox_changed: impl Fn() + Send + 'static,
    profiles: impl Fn(crate::gateway::ProfileEvent) + Send + 'static,
) -> Control {
    let stop = Arc::new(AtomicBool::new(false));
    let activity = Arc::new(Mutex::new(Instant::now()));
    let (control_stop, control_activity) = (stop.clone(), activity.clone());
    let mut url = base.join("api/chat/events").expect("constant gateway path");
    url.set_scheme(if base.scheme() == "https" {
        "wss"
    } else {
        "ws"
    })
    .expect("WebSocket scheme");
    let thread = std::thread::spawn(move || {
        let mut cursor: Option<u64> = None;
        let mut attempt = 0_u32;
        // Across sockets: a retraction may arrive on a different one.
        let mut retractions = Retractions::default();
        while !stop.load(Ordering::Relaxed) {
            let mut proven = false;
            let mut live = false;
            let result = (|| {
                let mut connection = Connection::open(&url, Some(&token), &stop)?;
                // Account feed has no interactive channel switches, so a 5s read
                // slice avoids 1Hz idle wakeups while staying inside the 10s heartbeat.
                connection.poll_for(Duration::from_secs(5))?;
                while !stop.load(Ordering::Relaxed) {
                    let Some(frame) = connection.read(&activity)? else {
                        continue;
                    };
                    match frame["type"].as_str() {
                        Some("heartbeat") => proven = true,
                        Some("hello") => {
                            connection.on_hello(&activity)?;
                            let mut subscription = json!({"type":"subscribe","id":"notifications","kind":"notifications","inbox":true});
                            if let Some(cursor) = cursor {
                                subscription["after"] = json!(cursor.to_string());
                            }
                            connection.send(subscription)?;
                            // Again on every socket: nothing is replayed.
                            connection.send(crate::gateway::profiles_subscription())?;
                        }
                        Some("event") if frame["id"] == crate::gateway::PROFILES => {
                            match crate::gateway::profiles_event(&frame) {
                                Some(crate::gateway::ProfileEvent::NotificationRetracted(
                                    message,
                                )) => retractions.retract(&message, Instant::now()),
                                Some(event) => {
                                    if let crate::gateway::ProfileEvent::NotificationSettings(
                                        settings,
                                    ) = &event
                                    {
                                        follow_pause(settings);
                                    }
                                    profiles(event);
                                }
                                None => {}
                            }
                        }
                        // Live from here, on every socket: what was missed
                        // meanwhile (drafts) loads again.
                        Some("subscribed") if frame["id"] == crate::gateway::PROFILES => {
                            live = true;
                            profiles(crate::gateway::ProfileEvent::Ready);
                        }
                        // An older gateway without `profiles`: live updates are
                        // unavailable on this socket; notifications carry on.
                        Some("error") if frame["id"] == crate::gateway::PROFILES => {}
                        Some("event")
                            if frame["id"] == "notifications"
                                && frame["event"]["type"] == "inbox.changed" =>
                        {
                            inbox_changed();
                        }
                        Some("event") if frame["id"] == "notifications" => {
                            let event = &frame["event"];
                            let ready = event["type"] == "ready";
                            let next = event[if ready { "cursor" } else { "seq" }]
                                .as_str()
                                .and_then(|seq| seq.parse::<u64>().ok())
                                .ok_or_else(|| {
                                    Failure::Retry("invalid notification cursor".into())
                                })?;
                            if !ready
                                && cursor.is_none_or(|old| next > old)
                                && event["type"] == "notification.created"
                            {
                                let alert: Alert = serde_json::from_value(event.clone())
                                    .map_err(|_| Failure::Retry("invalid notification".into()))?;
                                let lifetime = retractions.lifetime(&alert, &stop, Instant::now());
                                receive(alert, lifetime);
                            }
                            cursor = Some(cursor.unwrap_or(0).max(next));
                        }
                        Some("migrating") => {
                            connection.close();
                            break;
                        }
                        Some("error") if frame["id"] == "notifications" => {
                            return Err(if matches!(frame["status"].as_u64(), Some(401 | 403)) {
                                Failure::Denied("session ended".into())
                            } else {
                                Failure::Retry("notifications unavailable".into())
                            });
                        }
                        _ => {}
                    }
                }
                Ok::<(), Failure>(())
            })();
            if live {
                profiles(crate::gateway::ProfileEvent::Lost);
            }
            if matches!(result, Err(Failure::Denied(_))) {
                break;
            }
            // The chat gateway's backoff: an outage is not retried twice a
            // second for the whole sign-in, and a connection a server
            // heartbeat proved healthy starts again from the shortest wait.
            attempt = if proven { 1 } else { attempt.saturating_add(1) };
            let delay = crate::gateway::backoff_delay(attempt);
            // Parked rather than polled, so an offline wait sleeps until it
            // ends or `stop` unparks it.
            let deadline = Instant::now() + delay;
            while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                std::thread::park_timeout(left);
            }
        }
    });
    Control {
        stop: control_stop,
        activity: control_activity,
        thread: thread.thread().clone(),
    }
}

fn avatar(index: Option<i32>, directory: &std::path::Path) -> Option<std::path::PathBuf> {
    let index = crate::caper_avatar_index(index)? as usize;
    let tree = resvg::usvg::Tree::from_data(
        crate::avatar_images::svg(index)?.as_bytes(),
        &resvg::usvg::Options::default(),
    )
    .ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(128, 128)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(
            128.0 / tree.size().width(),
            128.0 / tree.size().height(),
        ),
        &mut pixmap.as_mut(),
    );
    let path = directory.join("sender.png");
    pixmap.save_png(&path).ok()?;
    Some(path)
}

fn attachment(alert: &Alert, directory: &std::path::Path) -> Option<std::path::PathBuf> {
    use std::io::{Cursor, Read};
    let url = url::Url::parse(alert.attachment_url.as_deref()?).ok()?;
    let size = alert.attachment_size?;
    let content_type = alert.attachment_content_type.as_deref()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || !["/assets/", "/original/", "/preview/"]
            .iter()
            .any(|prefix| {
                url.path().strip_prefix(prefix).is_some_and(|id| {
                    !id.is_empty()
                        && id.len() <= 64
                        && id.bytes().all(|b| b.is_ascii_alphanumeric())
                })
            })
        || !(1..=50_000_000).contains(&size)
        || !matches!(
            content_type,
            "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/avif"
        )
    {
        return None;
    }
    // One client for every alert: building one loads the TLS roots, and a
    // shared one keeps its connections to the CDN.
    static CLIENT: std::sync::OnceLock<Option<reqwest::blocking::Client>> =
        std::sync::OnceLock::new();
    let client = CLIENT
        .get_or_init(|| {
            crate::init_tls();
            reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(5))
                .pool_max_idle_per_host(2)
                .pool_idle_timeout(Duration::from_secs(30))
                .redirect(reqwest::redirect::Policy::none())
                .no_gzip()
                .no_brotli()
                .build()
                .ok()
        })
        .as_ref()?;
    let response = client.get(url).send().ok()?;
    if response.status() != reqwest::StatusCode::OK
        || response
            .content_length()
            .is_some_and(|length| length > size)
    {
        return None;
    }
    let mut bytes = Vec::new();
    response.take(size + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 != size {
        return None;
    }
    let image = if content_type != "image/avif" {
        let mut reader = image::ImageReader::new(Cursor::new(&bytes))
            .with_guessed_format()
            .ok()?;
        let mut limits = image::Limits::default();
        // The inline thumbnail decoder's budget: a 24 MP photo needs ~96 MB
        // decoded. The preview is downscaled to 1024 px below.
        limits.max_alloc = Some(512 * 1024 * 1024);
        limits.max_image_width = Some(16_384);
        limits.max_image_height = Some(16_384);
        reader.limits(limits);
        let mut decoder = reader.into_decoder().ok()?;
        let orientation = image::ImageDecoder::orientation(&mut decoder).ok()?;
        let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
        image.apply_orientation(orientation);
        image.thumbnail(1024, 1024)
    } else {
        let original = directory.join("original");
        std::fs::write(&original, bytes).ok()?;
        let image = (|| {
            let binary = crate::ffmpeg::binary()?;
            let probe = crate::ffmpeg::probe(binary, &original).ok()?;
            crate::ffmpeg::poster(binary, &original, &probe, 1024)
        })();
        let _ = std::fs::remove_file(original);
        image::DynamicImage::ImageRgb8(image?)
    };
    let output = directory.join("upload.png");
    image.save(&output).ok()?;
    Some(output)
}

/// Shows `alert` until it is clicked, dismissed or ends, and returns once it
/// is up. Reply and Mark as read (on messages, where the notification
/// service allows them) close it and run `act`; a failure is reported in a
/// notification of its own.
pub fn show(
    alert: Alert,
    lifetime: Lifetime,
    suppressed: impl Fn() -> bool,
    clicked: impl Fn() + Send + 'static,
    act: impl FnOnce(Action) -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    if lifetime.ended() || suppressed() {
        return Ok(());
    }
    let artwork =
        Artwork(std::env::temp_dir().join(format!("caper-notification-{}", uuid::Uuid::new_v4())));
    #[cfg(unix)]
    let created = {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(&artwork.0)
    };
    #[cfg(not(unix))]
    let created = std::fs::create_dir(&artwork.0);
    created.map_err(|_| "Couldn’t prepare a notification.".to_owned())?;
    let image = avatar(alert.sender_avatar_id, &artwork.0);
    let media = attachment(&alert, &artwork.0);
    // Retracted while its artwork downloaded: never shown.
    if lifetime.ended() || suppressed() {
        return Ok(());
    }
    let stopped = lifetime.stopped.clone();
    let title = alert.title.clone();
    platform_show(
        &alert,
        image.as_deref(),
        media.as_deref(),
        lifetime,
        clicked,
        move |chosen| {
            // The notification is gone: its artwork may go too.
            drop(artwork);
            // Off the waiting thread: `act` makes blocking requests.
            if let Some(action) = chosen
                && !stopped.load(Ordering::Relaxed)
            {
                std::thread::spawn(move || {
                    if let Err(error) = act(action) {
                        platform_notice(&title, &error);
                    }
                });
            }
        },
    )
}

/// A shown notification's artwork directory, removed once it is gone: the
/// notification service may read the files again while it shows.
struct Artwork(std::path::PathBuf);
impl Drop for Artwork {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The one thread every shown notification waits on, until it is clicked,
/// dismissed or ends, instead of a thread of its own each (and, on Linux, a
/// D-Bus connection with its own executor thread) for up to [`SHOWN_FOR`].
#[cfg(any(target_os = "linux", target_os = "windows"))]
fn waiting() -> Result<&'static tokio::runtime::Handle, String> {
    static RUNTIME: std::sync::OnceLock<Option<tokio::runtime::Handle>> =
        std::sync::OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .ok()?;
            let handle = runtime.handle().clone();
            std::thread::Builder::new()
                .name("caper-notifications".into())
                .spawn(move || runtime.block_on(std::future::pending::<()>()))
                .ok()?;
            Some(handle)
        })
        .as_ref()
        .ok_or_else(|| "Couldn’t prepare desktop notifications.".to_owned())
}

#[cfg(target_os = "linux")]
const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
#[cfg(target_os = "linux")]
const NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";

/// The session bus connection every notification shares.
#[cfg(target_os = "linux")]
async fn session() -> zbus::Result<zbus::Connection> {
    static SESSION: tokio::sync::OnceCell<zbus::Connection> = tokio::sync::OnceCell::const_new();
    SESSION
        .get_or_try_init(zbus::Connection::session)
        .await
        .cloned()
}

/// Servers that offer `inline-reply` (KDE Plasma) take a typed reply in the
/// notification and answer with `NotificationReplied`; elsewhere a message
/// offers Mark as read beside the default action, which opens Caper.
/// Returns once the server has it; `finish` runs with the chosen action, if
/// any, once it closes.
#[cfg(target_os = "linux")]
fn platform_show(
    alert: &Alert,
    image: Option<&std::path::Path>,
    media: Option<&std::path::Path>,
    lifetime: Lifetime,
    clicked: impl Fn() + Send + 'static,
    finish: impl FnOnce(Option<Action>) + Send + 'static,
) -> Result<(), String> {
    use futures_util::StreamExt;
    use zbus::zvariant::Value;
    let inline = alert.actionable() && inline_reply();
    let mut actions = vec!["default", "Open Caper"];
    let mut hints: HashMap<&str, Value<'static>> = HashMap::new();
    if inline {
        actions.extend(["inline-reply", "Reply"]);
        hints.insert("x-kde-reply-placeholder-text", Value::from("Reply"));
        hints.insert("x-kde-reply-submit-button-text", Value::from("Send"));
    }
    if alert.actionable() {
        actions.extend(["read", "Mark as read"]);
    }
    let icon = image
        .and_then(|path| path.to_str())
        .unwrap_or_default()
        .to_owned();
    if let Some(path) = media.or(image).and_then(|path| path.to_str()) {
        hints.insert("image-path", Value::from(path.to_owned()));
    }
    let summary = alert.title.clone();
    let body = alert
        .body
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let (shown, outcome) = std::sync::mpsc::sync_channel(1);
    waiting()?.spawn(async move {
        let showing = async {
            let connection = session().await?;
            // Listening before it shows, so no answer goes unheard.
            let rule = zbus::MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .interface(NOTIFICATIONS)?
                .build();
            let signals = zbus::MessageStream::for_match_rule(rule, &connection, None).await?;
            let id: u32 = connection
                .call_method(
                    Some(NOTIFICATIONS),
                    NOTIFICATIONS_PATH,
                    Some(NOTIFICATIONS),
                    "Notify",
                    &(
                        "Caper", 0_u32, icon, summary, body, actions, hints, 10_000_i32,
                    ),
                )
                .await?
                .body()
                .deserialize()?;
            Ok::<_, zbus::Error>((connection, signals, id))
        };
        let Ok((connection, mut signals, id)) = showing.await else {
            let _ = shown.send(false);
            return;
        };
        let _ = shown.send(true);
        let mut chosen = None;
        let ended = lifetime.until(SHOWN_FOR, || false);
        tokio::pin!(ended);
        loop {
            let signal = tokio::select! {
                signal = signals.next() => signal,
                () = &mut ended => break,
            };
            let Some(Ok(signal)) = signal else {
                break;
            };
            let body = signal.body();
            match signal.header().member().map(|member| member.as_str()) {
                Some("ActionInvoked") => {
                    if let Ok((shown, key)) = body.deserialize::<(u32, String)>()
                        && shown == id
                    {
                        if key == "default" && !lifetime.ended() {
                            clicked();
                        } else if key == "read" {
                            chosen = Some(Action::MarkRead);
                        }
                        break;
                    }
                }
                Some("NotificationClosed") => {
                    if body
                        .deserialize::<(u32, u32)>()
                        .is_ok_and(|(shown, _)| shown == id)
                    {
                        break;
                    }
                }
                Some("NotificationReplied") if inline => {
                    if let Ok((shown, text)) = body.deserialize::<(u32, String)>()
                        && shown == id
                    {
                        chosen = Action::reply(&text);
                        break;
                    }
                }
                _ => {}
            }
        }
        let _ = connection
            .call_method(
                Some(NOTIFICATIONS),
                NOTIFICATIONS_PATH,
                Some(NOTIFICATIONS),
                "CloseNotification",
                &(id,),
            )
            .await;
        finish(chosen.filter(|_| !lifetime.ended()));
    });
    match outcome.recv() {
        Ok(true) => Ok(()),
        _ => Err(
            "Desktop notifications are unavailable. Check your notification service.".to_owned(),
        ),
    }
}

/// Whether the notification server takes inline replies, asked once over
/// the session bus and remembered after it answers.
#[cfg(target_os = "linux")]
fn inline_reply() -> bool {
    static INLINE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if let Some(&inline) = INLINE.get() {
        return inline;
    }
    notify_rust::get_capabilities().is_ok_and(|capabilities| {
        *INLINE.get_or_init(|| capabilities.iter().any(|c| c == "inline-reply"))
    })
}

#[cfg(target_os = "linux")]
fn platform_notice(title: &str, body: &str) {
    let _ = notify_rust::Notification::new()
        .appname("Caper")
        .summary(title)
        .body(body)
        .timeout(10_000)
        .show();
}

#[cfg(target_os = "windows")]
fn platform_show(
    alert: &Alert,
    image: Option<&std::path::Path>,
    media: Option<&std::path::Path>,
    lifetime: Lifetime,
    clicked: impl Fn() + Send + 'static,
    finish: impl FnOnce(Option<Action>) + Send + 'static,
) -> Result<(), String> {
    use winrt_toast_reborn::{
        Action as Button, DismissalReason, Image, Toast, ToastManager,
        content::image::{ImageHintCrop, ImagePlacement},
        content::input::{Input, InputType},
        register,
    };
    const APP_ID: &str = "chat.caper.desktop";
    // Removal names the toast by group, tag and app id: a tag-only removal
    // finds nothing in a process without an explicit AppUserModelID (the
    // installer's shortcut sets none), so the toast stayed in Action Center.
    const GROUP: &str = "caper";
    register(APP_ID, "Caper", None)
        .map_err(|_| "Couldn’t register desktop notifications.".to_owned())?;
    let mut toast = Toast::new();
    let tag = if let Some(id) = &alert.notification_id {
        let prefix = if alert.kind.as_deref() == Some("direct.request") {
            "request"
        } else {
            "invitation"
        };
        format!("{prefix}:{id}")
    } else {
        alert.message_id.clone().unwrap_or_default()
    };
    toast
        .text1(&alert.title)
        .text2(&alert.body)
        .tag(&tag)
        .group(GROUP)
        // A click on the body arrives as `open`; the buttons as their own arguments.
        .launch("open");
    if alert.actionable() {
        // The process that showed the toast handles its buttons (foreground
        // activation): an unpackaged app has no COM activator, so a toast left
        // in Action Center after Caper quits only opens it again.
        toast
            .input(Input::new(REPLY, InputType::Text).with_placeholder("Reply"))
            .action(Button::new("Send", REPLY, "").with_input_id(REPLY))
            .action(Button::new("Mark as read", "read", ""));
    }
    if let Some(image) = image.and_then(|path| Image::new_local(path).ok()) {
        toast.image(
            1,
            image
                .with_placement(ImagePlacement::AppLogoOverride)
                .with_hint_crop(ImageHintCrop::Circle),
        );
    }
    if let Some(media) = media.and_then(|path| Image::new_local(path).ok()) {
        toast.image(2, media.with_placement(ImagePlacement::Hero));
    }
    const REPLY: &str = "reply";
    let activated = Arc::new(AtomicBool::new(false));
    let done = activated.clone();
    let closed = activated.clone();
    let cancelled = lifetime.clone();
    let chosen = Arc::new(Mutex::new(None));
    let choice = chosen.clone();
    let manager = ToastManager::new(APP_ID)
        .on_activated(Some(REPLY), move |activation| {
            let action = match activation.as_ref().map(|a| a.arg.as_str()) {
                Some(REPLY) => activation
                    .as_ref()
                    .and_then(|a| a.values.get(REPLY))
                    .and_then(|text| Action::reply(text.as_str())),
                Some("read") => Some(Action::MarkRead),
                _ => None,
            };
            let button = matches!(
                activation.as_ref().map(|a| a.arg.as_str()),
                Some(REPLY | "read")
            );
            if let Ok(mut chosen) = choice.lock() {
                *chosen = action;
            }
            done.store(true, Ordering::Relaxed);
            wake();
            // An empty reply only closes the toast.
            if !button && !cancelled.ended() {
                clicked();
            }
        })
        // Closed with its X: gone from Action Center too, so nothing is left
        // to retract. A timed-out toast stays there and keeps waiting.
        .on_dismissed(move |dismissed| {
            if dismissed.is_ok_and(|d| d.reason == DismissalReason::UserCanceled) {
                closed.store(true, Ordering::Relaxed);
                wake();
            }
        });
    let waiting = waiting()?;
    manager.show(&toast).map_err(|_| {
        "Couldn’t show desktop notification. Check Windows notification settings.".to_owned()
    })?;
    // The toast holds its own handlers; the manager isn't needed to wait.
    waiting.spawn(async move {
        lifetime
            .until(SHOWN_FOR, || activated.load(Ordering::Relaxed))
            .await;
        // Removing the toast also clears it from Action Center.
        let _ = ToastManager::new(APP_ID).remove_grouped_tag(GROUP, &tag);
        let chosen = chosen.lock().ok().and_then(|mut chosen| chosen.take());
        finish(chosen.filter(|_| !lifetime.ended()));
    });
    Ok(())
}

#[cfg(target_os = "windows")]
fn platform_notice(title: &str, body: &str) {
    use winrt_toast_reborn::{Toast, ToastManager};
    let mut toast = Toast::new();
    toast.text1(title).text2(body).group("caper");
    let _ = ToastManager::new("chat.caper.desktop").show(&toast);
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn platform_show(
    _: &Alert,
    _: Option<&std::path::Path>,
    _: Option<&std::path::Path>,
    _: Lifetime,
    _: impl Fn() + Send + 'static,
    _: impl FnOnce(Option<Action>) + Send + 'static,
) -> Result<(), String> {
    Err("Use the native Mac app for desktop notifications.".into())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn platform_notice(_: &str, _: &str) {}

#[cfg(test)]
#[allow(clippy::result_large_err)] // Tungstenite's handshake callback uses an unboxed HTTP response.
mod tests {
    use super::*;
    use std::{net::TcpListener, sync::mpsc, thread};
    use tungstenite::{
        Message,
        handshake::server::{Request, Response},
    };

    fn alert(value: serde_json::Value) -> Alert {
        let mut event = json!({
            "type": "notification.created", "seq": "1", "messageId": "msg000000002",
            "title": "Alice · Feedback", "body": "@feedback help", "sender": "Alice",
            "senderId": "user00000001", "createdAt": "2026-10-11T19:00:00Z"
        });
        for (key, value) in value.as_object().unwrap() {
            event[key] = value.clone();
        }
        serde_json::from_value(event).unwrap()
    }

    #[test]
    fn only_messages_offer_reply_and_mark_read() {
        assert!(alert(json!({"kind": "channel.message"})).actionable());
        assert!(
            alert(json!({"kind": "mention.user", "threadRootId": "msg000000001"})).actionable()
        );
        for consent in [
            json!({"kind": "space.invitation", "notificationId": "7", "messageId": null}),
            json!({"kind": "direct.request", "notificationId": "8", "messageId": null}),
            json!({"kind": "voice.started", "notificationId": "9", "messageId": null}),
        ] {
            assert!(!alert(consent).actionable());
        }
        assert_eq!(
            Action::reply("  On it \n"),
            Some(Action::Reply("On it".into()))
        );
        assert_eq!(Action::reply("   "), None);
    }

    #[test]
    fn voice_without_message_routes_to_channel_even_for_feedback_team() {
        let voice = alert(
            json!({"kind": "voice.started", "notificationId": "94", "messageId": null,
            "spaceId": "space0000001", "channelId": "chan00000001"}),
        );
        assert_eq!(
            voice.route(true, false),
            Some(Route::Channel {
                space: "space0000001".into(),
                channel: "chan00000001".into(),
            })
        );
    }

    #[test]
    fn a_dm_call_rings_and_opens_its_dm_while_space_voice_stays_a_channel() {
        let call = alert(json!({"kind": "voice.started", "notificationId": "95",
            "messageId": null, "title": "Maya", "body": "Maya is calling you.",
            "conversationId": "dm0000000001", "senderId": "member000001"}));
        assert_eq!(call.direct_call(), Some("dm0000000001"));
        assert_eq!(call.sender_id.as_deref(), Some("member000001"));
        assert!(!call.actionable());
        assert_eq!(
            call.route(true, false),
            Some(Route::Direct("dm0000000001".into()))
        );
        let space = alert(json!({"kind": "voice.started", "notificationId": "96",
            "messageId": null, "spaceId": "space0000001", "channelId": "chan00000001"}));
        assert_eq!(space.direct_call(), None);
        // A message in the DM is not a call.
        let message = alert(json!({"kind": "direct.message", "conversationId": "dm0000000001"}));
        assert_eq!(message.direct_call(), None);
        // Nor is a space voice alert that also names a conversation.
        let both = alert(json!({"kind": "voice.started", "notificationId": "97",
            "messageId": null, "spaceId": "space0000001", "channelId": "chan00000001",
            "conversationId": "dm0000000001"}));
        assert_eq!(both.direct_call(), None);
    }

    #[test]
    fn clicks_route_feedback_to_a_visit_and_the_rest_as_before() {
        use crate::feedback::VisitTarget;
        let visit = |channel: &str, message: &str, thread: &str| {
            Some(Route::Visit(VisitTarget {
                channel: channel.into(),
                message: message.into(),
                thread: Some(thread.into()),
                reporter: None,
            }))
        };
        let top = alert(json!({"kind": "feedback", "spaceId": "space0000001",
            "channelId": "chan00000001", "conversationTitle": "#plans"}));
        assert_eq!(
            top.route(true, true),
            visit("chan00000001", "msg000000002", "msg000000002"),
            "a top-level report opens its own thread, even in a known space"
        );
        let reply = alert(json!({"kind": "feedback", "conversationId": "dm0000000001",
            "threadRootId": "msg000000001"}));
        assert_eq!(
            reply.route(true, false),
            visit("dm0000000001", "msg000000002", "msg000000001")
        );
        let mention = alert(json!({"kind": "mention.user", "spaceId": "space0000001",
            "channelId": "chan00000001"}));
        assert_eq!(
            mention.route(true, true),
            Some(Route::Channel {
                space: "space0000001".into(),
                channel: "chan00000001".into()
            })
        );
        assert_eq!(
            mention.route(false, false),
            Some(Route::Channel {
                space: "space0000001".into(),
                channel: "chan00000001".into()
            }),
            "only the team visits"
        );
        assert_eq!(
            mention.route(true, false),
            Some(Route::Visit(VisitTarget {
                channel: "chan00000001".into(),
                message: "msg000000002".into(),
                thread: None,
                reporter: None,
            })),
            "a space the team member isn't in opens as a visit"
        );
        let threaded = alert(
            json!({"kind": "mention.user", "conversationId": "dm0000000002",
            "threadRootId": "msg000000001"}),
        );
        assert_eq!(
            threaded.route(true, false),
            visit("dm0000000002", "msg000000002", "msg000000001")
        );
        assert_eq!(
            threaded.route(true, true),
            Some(Route::Direct("dm0000000002".into()))
        );
        assert_eq!(threaded.thread_root_id.as_deref(), Some("msg000000001"));
        let old = alert(json!({"conversationId": "dm0000000003"}));
        assert_eq!(old.kind, None, "older servers omit the kind");
        assert_eq!(
            old.route(false, true),
            Some(Route::Direct("dm0000000003".into()))
        );
        assert_eq!(alert(json!({"kind": "feedback"})).route(true, true), None);
        // Main's kinds keep their routes, even for the team outside the space.
        let invitation = alert(json!({"kind": "space.invitation", "spaceId": "space0000009"}));
        assert_eq!(
            invitation.route(true, false),
            Some(Route::Invitation {
                space: "space0000009".into(),
                channel: None
            })
        );
        let request = alert(json!({"kind": "direct.request", "conversationId": "dm0000000009"}));
        assert_eq!(
            request.route(true, false),
            Some(Route::Direct("dm0000000009".into())),
            "a message request is never a visit"
        );
        assert_eq!(request.conversation(), None, "never suppressed as visible");
    }

    #[test]
    fn retractions_end_shown_and_pending_notifications_and_block_late_originals() {
        let stopped = Arc::new(AtomicBool::new(false));
        let mut retractions = Retractions::default();
        let start = Instant::now();
        let message = |id: &str| alert(json!({"messageId": id}));
        let shown = retractions.lifetime(&message("msg000000000001"), &stopped, start);
        let other = retractions.lifetime(&message("msg000000000002"), &stopped, start);
        assert!(!shown.ended() && !other.ended());
        retractions.retract("msg000000000001", start);
        assert!(shown.ended(), "the shown notification closes");
        assert!(!other.ended(), "only that message's");
        // Retracted before its original arrived: never shown.
        retractions.retract("msg000000000003", start);
        let late = retractions.lifetime(&message("msg000000000003"), &stopped, start);
        assert!(late.ended());
        // Unknown ids and repeats are harmless.
        retractions.retract("msg000000000009", start);
        retractions.retract("msg000000000003", start);
        // Remembered only briefly; finished notifications are released.
        drop((shown, late));
        let later = start + RETRACTED_MEMORY;
        let again = retractions.lifetime(&message("msg000000000003"), &stopped, later);
        assert!(!again.ended());
        assert!(retractions.recent.is_empty());
        assert_eq!(retractions.shown.len(), 2, "{:?}", retractions.shown.keys());
        // Invitations have no message id and are never tracked.
        let invitation = retractions.lifetime(
            &alert(json!({"kind": "space.invitation", "messageId": null})),
            &stopped,
            later,
        );
        assert_eq!(retractions.shown.len(), 2);
        stopped.store(true, Ordering::Relaxed);
        assert!(invitation.ended() && other.ended(), "logout ends them all");
    }

    #[test]
    fn shown_notifications_wake_when_retracted_or_the_feed_stops() {
        let stop = Arc::new(AtomicBool::new(false));
        let control = Control {
            stop: stop.clone(),
            activity: Arc::new(Mutex::new(Instant::now())),
            thread: thread::current(),
        };
        let mut retractions = Retractions::default();
        let now = Instant::now();
        let message = |id: &str| alert(json!({"messageId": id}));
        // Each waits the way a shown notification does, on its own thread.
        let wait = |lifetime: Lifetime| {
            let (finished, done) = mpsc::channel();
            thread::spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .unwrap()
                    .block_on(lifetime.until(Duration::from_secs(60), || false));
                finished.send(()).unwrap();
            });
            done
        };
        let shown = wait(retractions.lifetime(&message("msg000000000001"), &stop, now));
        let other = wait(retractions.lifetime(&message("msg000000000002"), &stop, now));
        assert!(shown.recv_timeout(Duration::from_millis(300)).is_err());
        retractions.retract("msg000000000001", now);
        shown.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(other.recv_timeout(Duration::from_millis(300)).is_err());
        control.stop();
        other.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    #[test]
    fn account_feed_retracts_notifications_from_the_profiles_feed() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (proceed, proceeded) = mpsc::channel::<()>();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            let mut send = |value: serde_json::Value| {
                socket
                    .send(Message::Text(value.to_string().into()))
                    .unwrap();
            };
            send(json!({"type":"hello","serverTime":0}));
            let initial: serde_json::Value =
                serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(initial["type"], "heartbeat");
            let mut frames = Vec::new();
            for _ in 0..2 {
                let frame: serde_json::Value =
                    serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
                frames.push(frame);
            }
            let id = frames[0]["id"].clone();
            let mut send = |value: serde_json::Value| {
                socket
                    .send(Message::Text(value.to_string().into()))
                    .unwrap();
            };
            let created = |seq: &str, message: &str| {
                json!({"type":"event","id":id,"event":{
                    "type":"notification.created","seq":seq,"messageId":message,
                    "title":"Test sender","body":message,
                    "createdAt":Utc::now().to_rfc3339(),"conversationId":"dm0000000001"}})
            };
            let retracted = |message: &str| {
                json!({"type":"event","id":"profiles","event":{
                    "type":"notification.retracted","messageId":message,
                    "conversationId":"dm0000000001"}})
            };
            send(json!({"type":"event","id":id,"event":{"type":"ready","cursor":"1"}}));
            send(created("2", "message00000001"));
            proceeded.recv_timeout(Duration::from_secs(5)).unwrap();
            // Unknown profiles events stay ignored.
            send(json!({"type":"event","id":"profiles","event":{"type":"profile.renamed"}}));
            send(retracted("message00000001"));
            send(retracted("message00000002"));
            send(created("3", "message00000002"));
            let _ = socket.read();
        });
        let (alerts, received) = mpsc::channel();
        let (profiles, received_profiles) = mpsc::channel();
        let control = watch(
            &url::Url::parse(&format!("http://{address}/")).unwrap(),
            "test-account".into(),
            move |alert, lifetime| alerts.send((alert, lifetime)).unwrap(),
            || {},
            move |event| profiles.send(event).unwrap(),
        );
        let (first, shown) = received.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(first.message_id.as_deref(), Some("message00000001"));
        assert!(!shown.ended(), "shown until retracted");
        proceed.send(()).unwrap();
        let (second, late) = received.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(second.message_id.as_deref(), Some("message00000002"));
        assert!(shown.ended(), "the shown notification closes");
        assert!(
            late.ended(),
            "an original after its retraction is never shown"
        );
        assert!(
            !shown.stopped.load(Ordering::Relaxed),
            "the feed carries on"
        );
        assert!(
            received_profiles.try_recv().is_err(),
            "retractions are not profile changes"
        );
        control.stop();
        server.join().unwrap();
    }

    #[test]
    fn invitation_is_not_a_message_or_a_focused_conversation() {
        let alert: Alert = serde_json::from_value(json!({
            "kind":"channel.invitation", "notificationId":"91", "title":"You’re invited!",
            "body":"Maya invited you to #planning in Studio.", "createdAt":Utc::now().to_rfc3339(),
            "spaceId":"space0000001", "channelId":"channel00001"
        }))
        .unwrap();
        assert!(alert.invitation());
        assert_eq!(alert.conversation(), None);
        assert!(alert.fresh());
        assert_eq!(alert.channel_id.as_deref(), Some("channel00001"));
        let request: Alert = serde_json::from_value(json!({
            "kind":"direct.request", "notificationId":"92", "title":"Message request",
            "body":"Maya wants to message you.", "createdAt":Utc::now().to_rfc3339(),
            "conversationId":"direct000001"
        }))
        .unwrap();
        assert!(!request.invitation());
        assert_eq!(request.conversation(), None);
        assert_eq!(request.conversation_id.as_deref(), Some("direct000001"));
    }

    #[test]
    fn account_feed_subscribes_to_profiles_each_socket_and_survives_an_old_gateway() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let mut kinds = Vec::new();
            for round in 0..2 {
                let (stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut socket = tungstenite::accept(stream).unwrap();
                let send = |socket: &mut tungstenite::WebSocket<_>, value: serde_json::Value| {
                    socket
                        .send(Message::Text(value.to_string().into()))
                        .unwrap();
                };
                send(&mut socket, json!({"type":"hello","serverTime":0}));
                let initial: serde_json::Value =
                    serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
                assert_eq!(initial["type"], "heartbeat");
                let mut frames = Vec::new();
                for _ in 0..2 {
                    let frame: serde_json::Value =
                        serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
                    frames.push(frame);
                }
                assert_eq!(
                    frames[1],
                    json!({"type":"subscribe","id":"profiles","kind":"profiles"}),
                    "exactly the profiles subscription, after notifications"
                );
                kinds.push(frames[0]["kind"].clone());
                let notifications = frames[0]["id"].clone();
                if round == 0 {
                    // A current gateway: live profile and space changes, then
                    // a migration to another socket.
                    send(&mut socket, json!({"type":"subscribed","id":"profiles"}));
                    send(
                        &mut socket,
                        json!({"type":"event","id":"profiles","event":{
                        "type":"profile.updated","person":{"id":"u1","username":"maya",
                        "displayName":"Maya","avatarId":3,"avatarAsset":"pic"}}}),
                    );
                    send(
                        &mut socket,
                        json!({"type":"event","id":"profiles","event":{
                        "type":"space.updated","space":{"id":"s1","name":"Friends","ownerId":"u1"}}}),
                    );
                    send(&mut socket, json!({"type":"migrating"}));
                } else {
                    // An older gateway: `profiles` is unknown; notifications
                    // carry on over the same socket.
                    send(
                        &mut socket,
                        json!({"type":"error","id":"profiles","status":400,
                        "error":"unknown subscription kind"}),
                    );
                    send(
                        &mut socket,
                        json!({"type":"event","id":notifications,"event":{"type":"ready","cursor":"1"}}),
                    );
                    send(
                        &mut socket,
                        json!({"type":"event","id":notifications,"event":{
                        "type":"notification.created","seq":"2","messageId":"message00000001",
                        "title":"Test sender","body":"after the error",
                        "createdAt":Utc::now().to_rfc3339(),"conversationId":"dm0000000001"}}),
                    );
                    let _ = socket.read();
                }
            }
            kinds
        });
        let (alerts, received_alerts) = mpsc::channel();
        let (profiles, received_profiles) = mpsc::channel();
        let control = watch(
            &url::Url::parse(&format!("http://{address}/")).unwrap(),
            "test-account".into(),
            move |alert, lifetime| {
                lifetime.stopped.store(true, Ordering::Relaxed);
                alerts.send(alert).unwrap();
            },
            || {},
            move |event| profiles.send(event).unwrap(),
        );
        assert_eq!(
            received_profiles
                .recv_timeout(Duration::from_secs(5))
                .unwrap(),
            crate::gateway::ProfileEvent::Ready,
            "the subscription's readiness comes first, so drafts reload"
        );
        let person = received_profiles
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert!(
            matches!(&person, crate::gateway::ProfileEvent::Person(person)
                if person.id == "u1" && person.avatar_asset.as_deref() == Some("pic"))
        );
        let space = received_profiles
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert!(
            matches!(&space, crate::gateway::ProfileEvent::Space(space) if space.name == "Friends")
        );
        assert_eq!(
            received_profiles
                .recv_timeout(Duration::from_secs(5))
                .unwrap(),
            crate::gateway::ProfileEvent::Lost,
            "the migration ends live changes; the old gateway never makes them live again"
        );
        let alert = received_alerts
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert_eq!(alert.body, "after the error", "the error tore nothing down");
        assert!(received_profiles.try_recv().is_err());
        control.stop();
        let kinds = server.join().unwrap();
        assert_eq!(kinds, [json!("notifications"), json!("notifications")]);
    }

    #[test]
    fn account_feed_resumes_sparse_ids_without_duplicate_alerts_or_a_ui_loop() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            for (after, sequences) in [
                (None, vec![("9007199254741001", "first")]),
                (
                    Some("9007199254741013"),
                    vec![
                        ("9007199254741001", "duplicate"),
                        ("9007199254741057", "second"),
                    ],
                ),
            ] {
                let (stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut socket =
                    tungstenite::accept_hdr(stream, |request: &Request, response: Response| {
                        assert_eq!(request.uri().path(), "/api/chat/events");
                        assert!(request.uri().query().is_none());
                        assert_eq!(request.headers()["authorization"], "Bearer test-account");
                        Ok(response)
                    })
                    .unwrap();
                socket
                    .send(Message::Text(
                        json!({"type":"hello","serverTime":0}).to_string().into(),
                    ))
                    .unwrap();
                let initial: serde_json::Value =
                    serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
                assert_eq!(initial["type"], "heartbeat");
                let subscription: serde_json::Value =
                    serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
                assert_eq!(subscription["kind"], "notifications");
                assert_eq!(subscription["inbox"], true);
                assert_eq!(subscription["after"].as_str(), after);
                // Read the profiles subscription too: unread data would turn
                // this server's close into a reset that loses the frames below.
                let profiles: serde_json::Value =
                    serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
                assert_eq!(profiles["kind"], "profiles");
                let id = subscription["id"].clone();
                socket.send(Message::Text(json!({"type":"event","id":id,"event":{"type":"ready","cursor":after.unwrap_or("700")}}).to_string().into())).unwrap();
                // Carries no cursor; the feed keeps its own and this socket.
                socket
                    .send(Message::Text(
                        json!({"type":"event","id":id,"event":{"type":"inbox.changed"}})
                            .to_string()
                            .into(),
                    ))
                    .unwrap();
                for (seq, body) in sequences {
                    socket.send(Message::Text(json!({"type":"event","id":id,"event":{
                        "type":"notification.created","seq":seq,"messageId":"message00000001",
                        "title":"Test sender","body":body,"senderAvatarId":799,
                        "createdAt":Utc::now().to_rfc3339(),"conversationId":"dm0000000001"
                    }}).to_string().into())).unwrap();
                }
                if after.is_none() {
                    // Suppressed rows also advance the ready checkpoint.
                    socket.send(Message::Text(json!({"type":"event","id":id,"event":{"type":"ready","cursor":"9007199254741013"}}).to_string().into())).unwrap();
                    socket
                        .send(Message::Text(
                            json!({"type":"migrating"}).to_string().into(),
                        ))
                        .unwrap();
                } else {
                    // The caller stops after the second alert; no UI frame is required.
                    let _ = socket.read();
                }
            }
        });
        let (send, received) = mpsc::channel();
        let (changed, inbox_changes) = mpsc::channel();
        let control = watch(
            &url::Url::parse(&format!("http://{address}/")).unwrap(),
            "test-account".into(),
            move |alert, lifetime| {
                if alert.body == "second" {
                    lifetime.stopped.store(true, Ordering::Relaxed);
                }
                send.send(alert).unwrap();
            },
            move || changed.send(()).unwrap(),
            |_| {},
        );
        let first = received.recv_timeout(Duration::from_secs(5)).unwrap();
        let second = received.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            (first.body.as_str(), second.body.as_str()),
            ("first", "second")
        );
        assert_eq!(second.sender_avatar_id, Some(799));
        assert_eq!(second.conversation(), Some("dm0000000001"));
        assert!(received.recv_timeout(Duration::from_millis(200)).is_err());
        // Once per socket: before the alerts, and again after `migrating`.
        assert_eq!(inbox_changes.try_iter().count(), 2);
        control.stop();
        server.join().unwrap();
    }
}
