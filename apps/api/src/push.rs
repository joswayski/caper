//! Push (APNs, FCM and browser Web Push) for invitations, DMs and channel messages, and the account,
//! space, channel and DM notification preferences that govern it.
//!
//! A committed account-authored message enqueues one `notification_jobs` row
//! in its send transaction. With `NOTIFICATIONS_ENABLED=true`, workers in the
//! API role expand each job into one notification per recipient and one
//! delivery per registered device, then send deliveries without holding a
//! database connection. Never log tokens, key material or message text.
use crate::{
    ApiError, AppState, RuntimeEnvironment, assets::CdnSigner, auth::Principal, chat::Chat,
    presence::Presence,
};
use axum::{
    Extension, Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{sync::Arc, time::Duration};
use tokio::sync::Notify;

mod actions;
mod apns;
pub(crate) mod badge;
mod credentials;
mod delivery;
mod expansion;
mod fcm;
pub(crate) mod inbox;
pub(crate) mod live;
mod retraction;
mod settings;
#[cfg(test)]
mod tests;
pub(crate) mod voice;
pub(crate) mod webpush;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Platform {
    Apns,
    ApnsSandbox,
    Fcm,
    WebPush,
}

impl Platform {
    const ALL: [Self; 4] = [Self::Apns, Self::ApnsSandbox, Self::Fcm, Self::WebPush];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Apns => "apns",
            Self::ApnsSandbox => "apnsSandbox",
            Self::Fcm => "fcm",
            Self::WebPush => "webPush",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|platform| platform.name() == value)
    }
}

/// Account default and space/channel override levels. DMs use only `Nothing`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Level {
    All,
    Mentions,
    Nothing,
}

impl Level {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "all" => Some(Self::All),
            "mentions" => Some(Self::Mentions),
            "nothing" => Some(Self::Nothing),
            _ => None,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Mentions => "mentions",
            Self::Nothing => "nothing",
        }
    }
}

/// What a provider made of one delivery attempt.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Delivered,
    /// 429, 5xx, an expired provider token or a network failure. `after` is
    /// the provider's `Retry-After`, when it sent one.
    Retry {
        error: String,
        after: Option<Duration>,
    },
    /// The provider says the token is dead: revoke the device.
    Revoke(String),
    /// Retrying would not help.
    Abandon(String),
}

/// Where a notification opens, and how clients group it.
#[derive(Clone, Debug)]
pub(crate) enum Conversation {
    Direct {
        id: String,
    },
    Channel {
        space_id: String,
        channel_id: String,
        /// `#channel (Space)`.
        title: String,
        recipient_count: i64,
    },
    Invitation {
        space_id: String,
        channel_id: Option<String>,
    },
}

/// Notification content, built at send time from the message or consent request.
#[derive(Clone, Debug)]
pub(crate) struct Alert {
    pub kind: String,
    pub message_id: String,
    pub notification_id: Option<String>,
    pub conversation: Conversation,
    pub title: String,
    pub body: String,
    pub sender: String,
    pub sender_id: String,
    pub sender_avatar_id: Option<i16>,
    pub attachment: Option<Attachment>,
    /// The thread a reply belongs to, so a notification opens it there.
    pub thread_root_id: Option<String>,
    /// Authoritative account count at delivery time; omitted by older senders.
    pub badge_count: Option<i64>,
    /// Takes back the notification already shown for `message_id`, which
    /// was deleted: Android removes it, iPhone replaces it in place.
    pub retracts: bool,
}

/// Shown in place of a deleted message's notification on iPhone.
pub(crate) const RETRACTED_BODY: &str = "This message was deleted.";

/// One existing upload object, never a notification-specific stored rendition.
#[derive(Clone, Debug)]
pub(crate) struct Attachment {
    pub url: String,
    pub content_type: String,
    pub size: u64,
}

const MAX_NOTIFICATION_ATTACHMENT_BYTES: u64 = 50_000_000;

impl Alert {
    pub(crate) fn new(
        kind: &str,
        message_id: &str,
        conversation: Conversation,
        sender: &str,
        sender_id: &str,
        sender_avatar_id: Option<i16>,
        text: &str,
    ) -> Self {
        let title = match &conversation {
            _ if kind == "feedback" => format!("{sender} · Feedback"),
            Conversation::Direct { .. } => sender.to_owned(),
            Conversation::Channel { title, .. } => format!("{sender} · {title}"),
            Conversation::Invitation { .. } => "You’re invited!".into(),
        };
        Self {
            kind: kind.to_owned(),
            message_id: message_id.to_owned(),
            notification_id: None,
            conversation,
            title,
            body: preview(text),
            sender: sender.to_owned(),
            sender_id: sender_id.to_owned(),
            sender_avatar_id: sender_avatar_id.filter(|id| (0..800).contains(id)),
            attachment: None,
            thread_root_id: None,
            badge_count: None,
            retracts: false,
        }
    }

    /// A message in a group DM is titled with the sender and the group, like a channel's.
    pub(crate) fn in_group(mut self, title: Option<&str>) -> Self {
        if let Some(title) = title
            && self.kind == "direct.message"
        {
            self.title = format!("{} · {title}", self.sender);
        }
        self
    }

    /// Replaces the notification of a deleted message: same title and
    /// conversation, no content.
    pub(crate) fn retraction(mut self) -> Self {
        self.body = RETRACTED_BODY.into();
        self.attachment = None;
        self.retracts = true;
        self
    }

    /// APNs `apns-collapse-id`: a message's notification can be replaced by
    /// its retraction. Invitations and requests are never retracted.
    pub(crate) fn collapse_id(&self) -> Option<&str> {
        (self.notification_id.is_none() && !self.message_id.is_empty())
            .then_some(self.message_id.as_str())
    }

    pub(crate) fn invitation(
        id: i64,
        space_id: &str,
        space_name: &str,
        channel: Option<(&str, &str)>,
        sender: &str,
        sender_id: &str,
        avatar: Option<i16>,
    ) -> Self {
        let (kind, target) = match channel {
            Some((_, name)) => ("channel.invitation", format!("private channel #{name}")),
            None => ("space.invitation", space_name.to_owned()),
        };
        let mut alert = Self::new(
            kind,
            "",
            Conversation::Invitation {
                space_id: space_id.into(),
                channel_id: channel.map(|(id, _)| id.into()),
            },
            sender,
            sender_id,
            avatar,
            &format!("{sender} invited you to {target}."),
        );
        alert.notification_id = Some(id.to_string());
        alert
    }

    pub(crate) fn request(
        id: i64,
        conversation: &str,
        sender: &str,
        sender_id: &str,
        avatar: Option<i16>,
    ) -> Self {
        let mut alert = Self::new(
            "direct.request",
            "",
            Conversation::Direct {
                id: conversation.into(),
            },
            sender,
            sender_id,
            avatar,
            &format!("{sender} wants to message you."),
        );
        alert.title = "Message request".into();
        alert.notification_id = Some(id.to_string());
        alert
    }

    /// Voice starting in a space channel, or a call ringing in a DM (a
    /// conversation without a space; `group_title` names a group DM).
    pub(crate) fn voice(
        id: i64,
        conversation: Conversation,
        channel_name: &str,
        group_title: Option<&str>,
        sender: &str,
        sender_id: &str,
        avatar: Option<i16>,
    ) -> Self {
        let body = match (&conversation, group_title) {
            (Conversation::Direct { .. }, Some(_)) => format!("{sender} started a call."),
            (Conversation::Direct { .. }, None) => format!("{sender} is calling you."),
            _ => format!("{sender} joined voice in #{channel_name}."),
        };
        let mut alert = Self::new(
            "voice.started",
            "",
            conversation,
            sender,
            sender_id,
            avatar,
            &body,
        );
        if let Some(title) = group_title {
            alert.title = format!("{sender} · {title}");
        }
        alert.notification_id = Some(id.to_string());
        alert
    }

    /// Call only after recipient authorization and preparing notification content.
    pub(crate) fn with_content(mut self, message: &Value, cdn: Option<&CdnSigner>) -> Self {
        self.thread_root_id = message["threadRootId"].as_str().map(str::to_owned);
        let files: Vec<&Value> = [
            "/content/attachments",
            "/forward/message/content/attachments",
        ]
        .into_iter()
        .filter_map(|path| message.pointer(path).and_then(Value::as_array))
        .flatten()
        .collect();
        if message
            .pointer("/content/text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .is_empty()
            && !files.is_empty()
        {
            self.body = if files.len() > 1 {
                format!("Sent {} files", files.len())
            } else if files[0]["spoiler"] == true {
                "Sent a file".into()
            } else {
                match files[0]["kind"].as_str() {
                    Some("image") => "Sent a photo".into(),
                    Some("video") => "Sent a video".into(),
                    Some("audio") if files[0]["voice"] == true => "Sent a voice message".into(),
                    Some("audio") => "Sent an audio file".into(),
                    _ => preview(&format!(
                        "Sent a file: {}",
                        files[0]["name"].as_str().unwrap_or("attachment")
                    )),
                }
            };
        }
        let gif = ["/content/gif", "/forward/message/content/gif"]
            .into_iter()
            .find_map(|path| message.pointer(path));
        if let Some(gif) = gif
            && message
                .pointer("/content/text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .is_empty()
            && message
                .pointer("/forward/message/content/text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .is_empty()
        {
            self.body = if gif["kind"] == "sticker" {
                "Sent a sticker".into()
            } else {
                "Sent a GIF".into()
            };
        }
        if let Some(cdn) = cdn {
            self.attachment = files.into_iter().find_map(|file| {
                if file["unavailable"] == true || file["spoiler"] == true {
                    return None;
                }
                let id = file["id"].as_str()?;
                let (key, media) = if file["kind"] == "video" {
                    (crate::assets::preview_key(id), file.get("preview")?)
                } else {
                    (crate::assets::original_key(id), file)
                };
                let content_type = media["contentType"].as_str()?;
                if crate::assets::kind(content_type) != "image" {
                    return None;
                }
                let size = media["size"].as_u64()?;
                if !(1..=MAX_NOTIFICATION_ATTACHMENT_BYTES).contains(&size) {
                    return None;
                }
                Some(Attachment {
                    url: cdn.notification_url(&key, chrono::Utc::now().timestamp()),
                    content_type: content_type.into(),
                    size,
                })
            });
        }
        self
    }

    /// APNs `thread-id`, FCM `collapse_key`; invitations never group with messages.
    pub(crate) fn thread(&self) -> String {
        match &self.conversation {
            Conversation::Direct { .. } if self.kind == "direct.request" => format!(
                "request:{}",
                self.notification_id.as_deref().unwrap_or_default()
            ),
            Conversation::Direct { id } => id.clone(),
            Conversation::Channel { channel_id, .. } => channel_id.clone(),
            Conversation::Invitation { .. } => format!(
                "invitation:{}",
                self.notification_id.as_deref().unwrap_or_default()
            ),
        }
    }
}

const PREVIEW_CHARACTERS: usize = 180;

/// Message text, trimmed and cut to 180 characters including the `…`.
/// Messages without text (a forward, say) read `Sent a message`.
pub(crate) fn preview(text: &str) -> String {
    let text = text.trim();
    if text.is_empty() {
        return "Sent a message".into();
    }
    if text.chars().count() <= PREVIEW_CHARACTERS {
        return text.into();
    }
    let mut cut: String = text.chars().take(PREVIEW_CHARACTERS - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('…');
    cut
}

/// `Retry-After` in seconds, as APNs and FCM send it.
pub(crate) fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    headers
        .get("retry-after")?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|seconds| *seconds <= 86_400)
        .map(Duration::from_secs)
}

/// Provider reasons are short identifiers; anything else is not logged.
pub(crate) fn safe_reason(value: &str) -> &str {
    if value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        value
    } else {
        ""
    }
}

#[derive(Default)]
pub(crate) struct Providers {
    pub(crate) apns: Option<apns::Apns>,
    pub(crate) apns_sandbox: Option<apns::Apns>,
    pub(crate) fcm: Option<fcm::Fcm>,
    pub(crate) web_push: Option<webpush::WebPush>,
}

/// Configured providers. `None` while `NOTIFICATIONS_ENABLED` is off.
#[derive(Clone, Default)]
pub(crate) struct Push {
    providers: Option<Arc<Providers>>,
    platforms: Vec<Platform>,
}

impl Push {
    /// Lists a platform only when it is in `PUSH_PLATFORMS` and its
    /// credentials load. Bad credentials leave that platform off rather than
    /// stopping the API, because a secret change restarts every replica.
    pub(crate) fn from_env(environment: &RuntimeEnvironment) -> Self {
        if !environment
            .get("NOTIFICATIONS_ENABLED")
            .is_some_and(|v| v == "true" || v == "1")
        {
            return Self::default();
        }
        let get = |key: &str| environment.get(key).filter(|v| !v.trim().is_empty());
        let listed = get("PUSH_PLATFORMS").unwrap_or_default();
        let mut providers = Providers::default();
        for name in listed.split(',').map(str::trim).filter(|v| !v.is_empty()) {
            let Some(platform) = Platform::parse(name) else {
                tracing::warn!(
                    event_name = "push_platform_unknown",
                    "PUSH_PLATFORMS lists an unknown platform"
                );
                continue;
            };
            let loaded = match platform {
                Platform::Apns => {
                    apns_from_env(&get, apns::PRODUCTION, "APNS_KEY_ID", "APNS_PRIVATE_KEY")
                        .map(|apns| providers.apns = Some(apns))
                }
                Platform::ApnsSandbox => apns_from_env(
                    &get,
                    apns::SANDBOX,
                    "APNS_SANDBOX_KEY_ID",
                    "APNS_SANDBOX_PRIVATE_KEY",
                )
                .map(|apns| providers.apns_sandbox = Some(apns)),
                Platform::Fcm => get("FCM_SERVICE_ACCOUNT_JSON")
                    .ok_or("credentials missing")
                    .and_then(|json| fcm::Fcm::new(fcm::API, &json))
                    .map(|fcm| providers.fcm = Some(fcm)),
                Platform::WebPush => get("VAPID_PRIVATE_KEY")
                    .ok_or("credentials missing")
                    .and_then(|key| {
                        webpush::WebPush::new(
                            &key,
                            &get("VAPID_SUBJECT")
                                .unwrap_or_else(|| webpush::DEFAULT_SUBJECT.into()),
                        )
                    })
                    .map(|web| providers.web_push = Some(web)),
            };
            if let Err(reason) = loaded {
                tracing::error!(
                    event_name = "push_platform_unavailable",
                    platform = platform.name(),
                    reason,
                    "push platform is listed but its credentials did not load"
                );
            }
        }
        Self::with_providers(providers)
    }

    pub(crate) fn with_providers(providers: Providers) -> Self {
        let platforms = Platform::ALL
            .into_iter()
            .filter(|platform| match platform {
                Platform::Apns => providers.apns.is_some(),
                Platform::ApnsSandbox => providers.apns_sandbox.is_some(),
                Platform::Fcm => providers.fcm.is_some(),
                Platform::WebPush => providers.web_push.is_some(),
            })
            .collect();
        Self {
            providers: Some(Arc::new(providers)),
            platforms,
        }
    }

    pub(crate) fn enabled(&self) -> bool {
        self.providers.is_some()
    }

    /// Advertised platforms, in a stable order.
    pub(crate) fn platforms(&self) -> &[Platform] {
        &self.platforms
    }

    /// The VAPID public key browsers subscribe with, when Web Push is offered.
    pub(crate) fn web_push_key(&self) -> Option<&str> {
        self.providers
            .as_deref()
            .and_then(|p| p.web_push.as_ref())
            .map(webpush::WebPush::public_key)
    }

    /// Whether a device is the Mac app: an APNs device whose `appId` is
    /// `APNS_MACOS_TOPIC`.
    pub(crate) fn is_macos(&self, platform: Platform, app_id: &str) -> bool {
        let providers = self.providers.as_deref();
        match platform {
            Platform::Apns => providers.and_then(|p| p.apns.as_ref()),
            Platform::ApnsSandbox => providers.and_then(|p| p.apns_sandbox.as_ref()),
            Platform::Fcm | Platform::WebPush => None,
        }
        .is_some_and(|apns| apns.is_macos(app_id))
    }

    /// Phone push. Web Push goes through [`Push::send_web`]. `app_id` is the
    /// device's registered `appId`, which picks the APNs topic.
    pub(crate) async fn send(
        &self,
        platform: Platform,
        token: &str,
        app_id: &str,
        alert: &Alert,
    ) -> Outcome {
        let providers = self.providers.as_deref();
        let sent = match platform {
            Platform::WebPush => return Outcome::Abandon("web push needs its keys".into()),
            Platform::Apns => providers.and_then(|p| p.apns.as_ref()),
            Platform::ApnsSandbox => providers.and_then(|p| p.apns_sandbox.as_ref()),
            Platform::Fcm => {
                return match providers.and_then(|p| p.fcm.as_ref()) {
                    Some(fcm) => fcm.send(token, alert).await,
                    None => Outcome::Abandon("platform unavailable".into()),
                };
            }
        };
        match sent {
            Some(apns) => apns.send(token, app_id, alert).await,
            None => Outcome::Abandon("platform unavailable".into()),
        }
    }

    /// A browser subscription: `endpoint` and its keys, for `account`.
    pub(crate) async fn send_web(
        &self,
        endpoint: &str,
        keys: &webpush::Keys<'_>,
        account: &str,
        alert: &Alert,
    ) -> Outcome {
        match self.providers.as_deref().and_then(|p| p.web_push.as_ref()) {
            Some(web) => web.send(endpoint, keys, account, alert).await,
            None => Outcome::Abandon("platform unavailable".into()),
        }
    }

    /// A badge refresh (see [`badge`]). Browsers get none.
    pub(crate) async fn send_badge(
        &self,
        platform: Platform,
        token: &str,
        app_id: &str,
        count: i64,
    ) -> Outcome {
        let providers = self.providers.as_deref();
        let unavailable = || Outcome::Abandon("platform unavailable".into());
        match platform {
            Platform::Apns => match providers.and_then(|p| p.apns.as_ref()) {
                Some(apns) => apns.send_badge(token, app_id, count).await,
                None => unavailable(),
            },
            Platform::ApnsSandbox => match providers.and_then(|p| p.apns_sandbox.as_ref()) {
                Some(apns) => apns.send_badge(token, app_id, count).await,
                None => unavailable(),
            },
            Platform::Fcm => match providers.and_then(|p| p.fcm.as_ref()) {
                Some(fcm) => fcm.send_badge(token, count).await,
                None => unavailable(),
            },
            Platform::WebPush => unavailable(),
        }
    }
}

/// Production and sandbox keys are separate; they share the team and topics.
fn apns_from_env(
    get: &impl Fn(&str) -> Option<String>,
    base: &str,
    key_id: &str,
    private_key: &str,
) -> Result<apns::Apns, &'static str> {
    let (Some(team), Some(key_id), Some(private_key)) =
        (get("APNS_TEAM_ID"), get(key_id), get(private_key))
    else {
        return Err("credentials missing");
    };
    let topic = get("APNS_TOPIC").unwrap_or_else(|| apns::DEFAULT_TOPIC.into());
    let apns = apns::Apns::new(base, &topic, &team, &key_id, &private_key)?;
    match get("APNS_MACOS_TOPIC") {
        Some(macos) => apns.with_macos_topic(&macos),
        None => Ok(apns),
    }
}

/// Shared state of the expansion and delivery workers.
#[derive(Clone)]
pub(crate) struct Workers {
    pool: PgPool,
    push: Push,
    cdn: Option<Arc<CdnSigner>>,
    broker: Option<redis::Client>,
    presence: Arc<tokio::sync::Mutex<(Option<Presence>, Option<tokio::time::Instant>)>>,
    idle_timeout: Duration,
    deliveries: Arc<Notify>,
    /// Announces new notifications to gateways.
    chat: Option<Chat>,
}

impl Workers {
    fn new(
        pool: PgPool,
        push: Push,
        broker: Option<redis::Client>,
        idle_timeout: Duration,
    ) -> Self {
        Self {
            pool,
            push,
            cdn: None,
            broker,
            presence: Arc::new(tokio::sync::Mutex::new((None, None))),
            idle_timeout,
            deliveries: Arc::new(Notify::new()),
            chat: None,
        }
    }

    /// Connects lazily, so a Valkey outage at startup does not stop the API.
    /// After a failed attempt, callers fail fast for 10s instead of serializing
    /// behind repeated 3-second timeouts.
    async fn presence(&self) -> Option<Presence> {
        let mut guard = self.presence.lock().await;
        if let Some(presence) = &guard.0 {
            return Some(presence.clone());
        }
        if guard
            .1
            .is_some_and(|failed_at| failed_at.elapsed() < Duration::from_secs(10))
        {
            return None;
        }
        if let Some(broker) = &self.broker {
            let connected = tokio::time::timeout(
                Duration::from_secs(3),
                Presence::new(broker, self.idle_timeout),
            )
            .await
            .ok()
            .and_then(Result::ok);
            if connected.is_some() {
                guard.1 = None;
                guard.0 = connected;
            } else {
                guard.1 = Some(tokio::time::Instant::now());
            }
        }
        guard.0.clone()
    }
}

fn idle_timeout(environment: &RuntimeEnvironment) -> Result<Duration, String> {
    // The gateway's activity timeout: the same value decides `online`.
    environment
        .get("PRESENCE_IDLE_TIMEOUT_SECONDS")
        .unwrap_or_else(|| "600".into())
        .parse::<u64>()
        .ok()
        .filter(|v| (1..=86400).contains(v))
        .map(Duration::from_secs)
        .ok_or_else(|| "PRESENCE_IDLE_TIMEOUT_SECONDS must be between 1 and 86400".into())
}

/// Account notifications run whenever chat is enabled. The phone flag controls
/// provider delivery only; desktop notifications need no provider credentials.
pub(crate) fn start(
    push: &Push,
    chat: Option<&Chat>,
    environment: &RuntimeEnvironment,
) -> Result<(), String> {
    let Some(chat) = chat else {
        return if push.enabled() {
            Err("NOTIFICATIONS_ENABLED requires CHAT_ENABLED".into())
        } else {
            Ok(())
        };
    };
    let mut workers = Workers::new(
        chat.pool.clone(),
        push.clone(),
        Some(chat.broker.clone()),
        idle_timeout(environment)?,
    );
    workers.cdn = chat.cdn.clone();
    workers.chat = Some(chat.clone());
    tracing::info!(
        event_name = "notifications_enabled",
        platforms = ?push.platforms().iter().map(|p| p.name()).collect::<Vec<_>>(),
        "notification workers starting"
    );
    // One statement a second finds which queues have work due and wakes
    // their workers, instead of each worker claiming from its queue every
    // second. A worker keeps claiming while it finds work, and expansion
    // wakes delivery itself.
    let expansions = Arc::new(Notify::new());
    let badges = Arc::new(Notify::new());
    let retractions = Arc::new(Notify::new());
    {
        let (pool, enabled) = (workers.pool.clone(), workers.push.enabled());
        let wake = [
            expansions.clone(),
            workers.deliveries.clone(),
            badges.clone(),
            retractions.clone(),
        ];
        tokio::spawn(async move {
            let mut backoff = Duration::from_secs(1);
            const MAX_IDLE: Duration = Duration::from_secs(10);
            loop {
                match sqlx::query_as::<_, (bool, bool, bool, bool)>(DUE)
                    .bind(enabled)
                    .fetch_one(&pool)
                    .await
                {
                    Ok(due) => {
                        let any = due.0 || due.1 || due.2 || due.3;
                        for (due, wake) in [due.0, due.1, due.2, due.3].into_iter().zip(&wake) {
                            if due {
                                wake.notify_one();
                            }
                        }
                        if any {
                            backoff = Duration::from_secs(1);
                        }
                    }
                    Err(_) => {
                        backoff = Duration::from_secs(1);
                        tracing::warn!(
                            event_name = "notification_queue_check_retry",
                            "notification queue check will retry"
                        );
                    }
                }
                tokio::select! {
                    _ = queue_wake().notified() => {
                        backoff = Duration::from_secs(1);
                    }
                    _ = tokio::time::sleep(backoff) => {
                        backoff = (backoff * 2).min(MAX_IDLE);
                    }
                }
            }
        });
    }
    let expansion = workers.clone();
    tokio::spawn(async move {
        loop {
            match expansion::expand_pending(&expansion).await {
                Ok(true) => continue,
                Ok(false) => {}
                Err(()) => tracing::warn!(
                    event_name = "notification_expansion_retry",
                    "notification expansion will retry"
                ),
            }
            expansions.notified().await;
        }
    });
    // Pruning runs beside delivery so a large backlog never delays a send.
    let pruning = workers.pool.clone();
    tokio::spawn(async move {
        loop {
            delivery::prune(&pruning).await;
            tokio::time::sleep(Duration::from_secs(600)).await;
        }
    });
    if !workers.push.enabled() {
        return Ok(());
    }
    let syncing = workers.clone();
    tokio::spawn(async move {
        loop {
            match badge::sync_pending(&syncing).await {
                Ok(true) => continue,
                Ok(false) => {}
                Err(()) => tracing::warn!(
                    event_name = "badge_sync_retry",
                    "badge sync batch will retry"
                ),
            }
            badges.notified().await;
        }
    });
    let retracting = workers.clone();
    tokio::spawn(async move {
        loop {
            match retraction::retract_pending(&retracting).await {
                Ok(true) => continue,
                Ok(false) => {}
                Err(()) => tracing::warn!(
                    event_name = "push_retraction_retry",
                    "push retraction batch will retry"
                ),
            }
            retractions.notified().await;
        }
    });
    tokio::spawn(async move {
        loop {
            // Never race a batch against a timer: cancelling one mid-send
            // could deliver a notification twice.
            match delivery::deliver_pending(&workers).await {
                Ok(true) => continue,
                Ok(false) => {}
                Err(()) => tracing::warn!(
                    event_name = "push_delivery_retry",
                    "push delivery batch will retry"
                ),
            }
            workers.deliveries.notified().await;
        }
    });
    Ok(())
}

/// Which queues hold work due now, matching each worker's claim: notification
/// jobs, then (with push enabled, `$1`) deliveries, badge syncs and
/// retractions. Each is one partial index probe.
const DUE: &str = "SELECT
    EXISTS(SELECT 1 FROM public.notification_jobs
           WHERE expanded_at IS NULL AND available_at <= now()
             AND (locked_at IS NULL OR locked_at < now() - interval '2 minutes')),
    $1 AND EXISTS(SELECT 1 FROM public.notification_deliveries
           WHERE delivered_at IS NULL AND abandoned_at IS NULL AND available_at <= now()
             AND (locked_at IS NULL OR locked_at < now() - interval '2 minutes')),
    $1 AND EXISTS(SELECT 1 FROM public.notification_badge_syncs
           WHERE pending AND available_at <= now()
             AND (locked_at IS NULL OR locked_at < now() - interval '2 minutes')),
    $1 AND EXISTS(SELECT 1 FROM public.notification_retractions
           WHERE sent_at IS NULL AND abandoned_at IS NULL AND available_at <= now()
             AND (locked_at IS NULL OR locked_at < now() - interval '2 minutes'))";

fn queue_wake() -> &'static tokio::sync::Notify {
    static WAKE: std::sync::LazyLock<tokio::sync::Notify> =
        std::sync::LazyLock::new(tokio::sync::Notify::new);
    &WAKE
}

/// Wakes the local notification-queue poller immediately after a write commits,
/// so idle polling can back off without adding delivery latency.
pub(crate) fn wake() {
    queue_wake().notify_one();
}

/// One outbox row per account-authored message, in its send transaction.
pub(crate) async fn enqueue(
    connection: &mut sqlx::PgConnection,
    message: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO public.notification_jobs (message_id) VALUES ($1)")
        .bind(message)
        .execute(connection)
        .await?;
    wake();
    Ok(())
}

/// Accounts with new notifications, `{"users":[id,…]}`, published after the
/// commit that created them. Gateways read those accounts' newest
/// notification at once instead of polling every connected account.
pub(crate) const NOTIFICATIONS_TOPIC: &str = "caper:notifications:v1";

/// Tells gateways that `users` have new notifications. Call after the commit
/// that created them. Best effort and off the caller's path: gateways also
/// check every account they serve on a slower timer.
pub(crate) fn announce(chat: Option<&Chat>, users: Vec<i64>) {
    wake();
    let Some(chat) = chat.cloned() else { return };
    if users.is_empty() {
        return;
    }
    tokio::spawn(async move {
        chat.publish(NOTIFICATIONS_TOPIC, &json!({ "users": users }))
            .await;
    });
}

/// Tells gateways that `users`' notification inboxes changed without a new
/// alert (a reaction, an item notification settings held back, a read), as
/// `{"inbox":[id,…]}` on [`NOTIFICATIONS_TOPIC`]. Gateways send each served
/// account an `inbox.changed` event so its apps refresh their counts. Gateways
/// that predate it find no `users` and ignore it. Call after the commit.
pub(crate) fn inbox_changed(chat: Option<&Chat>, users: Vec<i64>) {
    let Some(chat) = chat.cloned() else { return };
    if users.is_empty() {
        return;
    }
    tokio::spawn(async move {
        chat.publish(NOTIFICATIONS_TOPIC, &json!({ "inbox": users }))
            .await;
    });
}

/// The caller already holds the recipient lock, serializing account cursor IDs.
/// The notification and its deliveries commit atomically with the consent request.
/// Returns the accounts notified, for [`announce`] after the commit.
pub(crate) async fn consent(
    connection: &mut sqlx::PgConnection,
    recipient: i64,
    actor: i64,
    kind: &str,
    space: Option<i64>,
    channel: Option<i64>,
) -> Result<Vec<i64>, sqlx::Error> {
    consent_all(connection, &[recipient], actor, kind, space, channel).await
}

/// [`consent`] for every recipient in one statement, however many there are.
/// The caller holds each recipient's lock.
pub(crate) async fn consent_all(
    connection: &mut sqlx::PgConnection,
    recipients: &[i64],
    actor: i64,
    kind: &str,
    space: Option<i64>,
    channel: Option<i64>,
) -> Result<Vec<i64>, sqlx::Error> {
    sqlx::query_scalar(
        "WITH created AS (
           INSERT INTO public.notifications(user_id,kind,space_id,channel_id,actor_id)
           SELECT r.id,$2,$3,$4,$5 FROM unnest($1::bigint[]) AS r(id) WHERE NOT EXISTS(
             SELECT 1 FROM public.notification_settings s WHERE s.user_id=r.id
             AND (s.default_level='nothing' OR s.paused_until>now()))
             -- The app-review account never rings or alerts anyone.
             AND NOT EXISTS(SELECT 1 FROM public.users a WHERE a.id=$5 AND a.review_account)
           ORDER BY r.id RETURNING id,user_id),
         delivered AS (
           INSERT INTO public.notification_deliveries(notification_id,device_id)
           SELECT c.id,d.id FROM created c
           JOIN public.notification_devices d ON d.user_id=c.user_id
           JOIN public.account_sessions a ON a.token_hash=d.account_session_hash
           WHERE d.revoked_at IS NULL AND a.revoked_at IS NULL
             AND a.expires_at>now() AND a.user_id=d.user_id)
         SELECT user_id FROM created",
    )
    .bind(recipients)
    .bind(kind)
    .bind(space)
    .bind(channel)
    .bind(actor)
    .fetch_all(connection)
    .await
}

/// Logout ends every registration the session holds.
pub(crate) async fn revoke_session(
    connection: &mut sqlx::PgConnection,
    token_hash: &[u8],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE public.notification_devices SET revoked_at=now(),revoked_reason='logout',updated_at=now()
         WHERE account_session_hash=$1 AND revoked_at IS NULL",
    )
    .bind(token_hash)
    .execute(connection)
    .await?;
    Ok(())
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/push/config", get(config))
        .route("/api/push/devices", post(register).delete(unregister))
        .merge(settings::routes())
        .merge(inbox::routes())
        .merge(actions::routes())
}

fn unavailable() -> ApiError {
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "notifications unavailable")
}

fn database_error(_: sqlx::Error) -> ApiError {
    tracing::error!(
        event_name = "notifications_database_failed",
        "notification database operation failed"
    );
    unavailable()
}

fn pool(state: &AppState) -> Result<&PgPool, ApiError> {
    state.database.as_ref().ok_or_else(unavailable)
}

fn bad_request(message: &'static str) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, message)
}

async fn config(
    State(state): State<AppState>,
    Extension(_principal): Extension<Principal>,
) -> Json<Value> {
    let platforms: Vec<&str> = state.push.platforms().iter().map(|p| p.name()).collect();
    let mut config = json!({ "platforms": platforms });
    if let Some(key) = state.push.web_push_key() {
        config["webPushKey"] = json!(key);
    }
    Json(config)
}

#[derive(Debug, PartialEq, Eq)]
struct Device {
    platform: Platform,
    token: String,
    app_id: String,
    /// A browser subscription's `p256dh` and `auth` (base64url).
    keys: Option<(String, String)>,
}

fn visible(value: &str, max: usize) -> bool {
    (1..=max).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_graphic())
}

/// `{"platform", "token", "appId"?}`. APNs tokens are 64–200 hex characters
/// (stored lowercase); FCM tokens are 1–4096 visible characters. Web Push
/// sends the subscription's endpoint as `token` (an `https` URL on a known
/// push service) and `keys: {p256dh, auth}`.
fn device_input(body: &Value, platforms: &[Platform]) -> Result<Device, ApiError> {
    let platform = body["platform"]
        .as_str()
        .and_then(Platform::parse)
        .filter(|platform| platforms.contains(platform))
        .ok_or_else(|| bad_request("push platform unavailable"))?;
    let token = body["token"]
        .as_str()
        .filter(|token| match platform {
            Platform::Fcm => visible(token, 4096),
            Platform::WebPush => visible(token, 2048) && webpush::endpoint_allowed(token),
            Platform::Apns | Platform::ApnsSandbox => {
                (64..=200).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_hexdigit())
            }
        })
        .ok_or_else(|| bad_request("invalid push token"))?;
    let app_id = match body.get("appId") {
        None | Some(Value::Null) => "",
        Some(Value::String(app_id)) if visible(app_id, 255) => app_id,
        Some(_) => return Err(bad_request("invalid app id")),
    };
    let keys = match platform {
        Platform::WebPush => {
            let key = |name: &str| body["keys"][name].as_str().filter(|v| visible(v, 128));
            match (key("p256dh"), key("auth")) {
                (Some(p256dh), Some(auth)) if webpush::keys_valid(p256dh, auth) => {
                    Some((p256dh.to_owned(), auth.to_owned()))
                }
                _ => return Err(bad_request("invalid push keys")),
            }
        }
        _ => None,
    };
    Ok(Device {
        platform,
        token: match platform {
            Platform::Fcm | Platform::WebPush => token.to_owned(),
            Platform::Apns | Platform::ApnsSandbox => token.to_ascii_lowercase(),
        },
        app_id: app_id.to_owned(),
        keys,
    })
}

/// One registration per sign-in session, and one holder per address: a new
/// address replaces the session's previous one, and registering an address
/// another account or session holds revokes that row.
async fn register(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<Value>,
) -> Result<StatusCode, ApiError> {
    let device = device_input(&body, state.push.platforms())?;
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    // Session first, then address, so concurrent registrations cannot deadlock.
    for (namespace, key) in [
        (731_903, hex(&principal.token_hash)),
        (
            731_904,
            format!("{}:{}", device.platform.name(), device.token),
        ),
    ] {
        sqlx::query("SELECT pg_advisory_xact_lock($1, hashtext($2))")
            .bind(namespace)
            .bind(key)
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;
    }
    sqlx::query(
        "UPDATE public.notification_devices SET revoked_at=now(),revoked_reason='replaced',updated_at=now()
         WHERE revoked_at IS NULL
           AND ((transport=$1 AND address=$2 AND (account_session_hash<>$3 OR user_id<>$4))
                OR (account_session_hash=$3 AND NOT (transport=$1 AND address=$2)))",
    )
    .bind(device.platform.name())
    .bind(&device.token)
    .bind(&principal.token_hash)
    .bind(principal.user.id)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    let existing: Option<i64> = sqlx::query_scalar(
        "UPDATE public.notification_devices SET app_id=$4,web_push_p256dh=$5,web_push_auth=$6,updated_at=now()
         WHERE revoked_at IS NULL AND transport=$1 AND address=$2 AND account_session_hash=$3
         RETURNING id",
    )
    .bind(device.platform.name())
    .bind(&device.token)
    .bind(&principal.token_hash)
    .bind(&device.app_id)
    .bind(device.keys.as_ref().map(|k| &k.0))
    .bind(device.keys.as_ref().map(|k| &k.1))
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    if existing.is_none() {
        sqlx::query(
            "INSERT INTO public.notification_devices (user_id,account_session_hash,transport,app_id,address,web_push_p256dh,web_push_auth)
             VALUES ($1,$2,$3,$4,$5,$6,$7)",
        )
        .bind(principal.user.id)
        .bind(&principal.token_hash)
        .bind(device.platform.name())
        .bind(&device.app_id)
        .bind(&device.token)
        .bind(device.keys.as_ref().map(|k| &k.0))
        .bind(device.keys.as_ref().map(|k| &k.1))
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }
    tx.commit().await.map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Idempotent, and works for a platform that is no longer advertised.
async fn unregister(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<Value>,
) -> Result<StatusCode, ApiError> {
    let device = device_input(&body, &Platform::ALL)?;
    sqlx::query(
        "UPDATE public.notification_devices SET revoked_at=now(),revoked_reason='deleted',updated_at=now()
         WHERE user_id=$1 AND transport=$2 AND address=$3 AND revoked_at IS NULL",
    )
    .bind(principal.user.id)
    .bind(device.platform.name())
    .bind(&device.token)
    .execute(pool(&state)?)
    .await
    .map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
