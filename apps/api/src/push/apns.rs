//! APNs over HTTP/2 with token authentication: an ES256 JWT signed with the
//! team's `.p8` key, reused for about 40 minutes (Apple allows 20–60).
use super::{Alert, Conversation, Outcome, credentials, retry_after, safe_reason};
use aws_lc_rs::signature::EcdsaKeyPair;
use serde_json::{Value, json};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

pub(crate) const PRODUCTION: &str = "https://api.push.apple.com";
pub(crate) const SANDBOX: &str = "https://api.sandbox.push.apple.com";
pub(crate) const DEFAULT_TOPIC: &str = "chat.caper.ios";
pub(crate) const DEFAULT_MACOS_TOPIC: &str = "chat.caper.macos";
const TOKEN_LIFETIME: Duration = Duration::from_secs(40 * 60);
const TIMEOUT: Duration = Duration::from_secs(10);
const EXPIRATION_SECONDS: i64 = 24 * 60 * 60;
/// A badge refresh is stale once newer reads have happened.
const BADGE_EXPIRATION_SECONDS: i64 = 60 * 60;

pub(crate) struct Apns {
    client: reqwest::Client,
    base: String,
    topic: String,
    /// The Mac app's bundle ID. A device registered with it as its `appId`
    /// gets this topic; every other device gets `topic`.
    macos_topic: String,
    team_id: String,
    key_id: String,
    key: EcdsaKeyPair,
    token: Mutex<Option<(String, Instant)>>,
}

fn identifier(value: &str) -> bool {
    (1..=32).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn bundle_id(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_graphic())
}

impl Apns {
    /// `base` is the production or sandbox host; tests pass a mock server.
    pub(crate) fn new(
        base: &str,
        topic: &str,
        team_id: &str,
        key_id: &str,
        private_key: &str,
    ) -> Result<Self, &'static str> {
        let (team_id, key_id, topic) = (team_id.trim(), key_id.trim(), topic.trim());
        if !identifier(team_id) {
            return Err("APNS_TEAM_ID must be the 10-character team ID");
        }
        if !identifier(key_id) {
            return Err("the APNs key ID must be the 10-character key ID");
        }
        if !bundle_id(topic) {
            return Err("APNS_TOPIC must be a bundle ID");
        }
        Ok(Self {
            // APNs speaks only HTTP/2; over TLS this offers just `h2` via ALPN.
            client: crate::http_client_builder()
                .http2_prior_knowledge()
                .timeout(TIMEOUT)
                .build()
                .map_err(|_| "APNs client configuration is invalid")?,
            base: base.trim_end_matches('/').to_owned(),
            topic: topic.to_owned(),
            macos_topic: DEFAULT_MACOS_TOPIC.to_owned(),
            team_id: team_id.to_owned(),
            key_id: key_id.to_owned(),
            key: credentials::ecdsa_key(private_key)?,
            token: Mutex::new(None),
        })
    }

    /// `APNS_MACOS_TOPIC`: the Mac app's bundle ID, when not the default.
    pub(crate) fn with_macos_topic(mut self, topic: &str) -> Result<Self, &'static str> {
        let topic = topic.trim();
        if !bundle_id(topic) || topic == self.topic {
            return Err("APNS_MACOS_TOPIC must be the Mac app's bundle ID");
        }
        topic.clone_into(&mut self.macos_topic);
        Ok(self)
    }

    /// Whether a device registered with `app_id` is the Mac app.
    pub(crate) fn is_macos(&self, app_id: &str) -> bool {
        app_id == self.macos_topic
    }

    /// The device's own bundle ID when it is the Mac app; otherwise
    /// `APNS_TOPIC`, which devices without an `appId` have always used.
    fn topic(&self, app_id: &str) -> &str {
        if self.is_macos(app_id) {
            &self.macos_topic
        } else {
            &self.topic
        }
    }

    fn bearer(&self) -> Result<String, ()> {
        let mut cached = self.token.lock().unwrap();
        if let Some((token, issued)) = cached.as_ref()
            && issued.elapsed() < TOKEN_LIFETIME
        {
            return Ok(token.clone());
        }
        let token = credentials::es256(
            &self.key,
            &json!({"alg": "ES256", "kid": self.key_id}),
            &json!({"iss": self.team_id, "iat": chrono::Utc::now().timestamp()}),
        )?;
        *cached = Some((token.clone(), Instant::now()));
        Ok(token)
    }

    pub(crate) async fn send(&self, token: &str, app_id: &str, alert: &Alert) -> Outcome {
        let expiration = if alert.kind == "voice.started" {
            300
        } else {
            EXPIRATION_SECONDS
        };
        self.post(
            token,
            app_id,
            &payload(alert),
            "10",
            expiration,
            alert.collapse_id(),
        )
        .await
    }

    /// A badge-only push: iOS sets the app-icon count without a banner,
    /// sound or app launch. Newer refreshes replace older ones.
    pub(crate) async fn send_badge(&self, token: &str, app_id: &str, count: i64) -> Outcome {
        self.post(
            token,
            app_id,
            &json!({"aps": {"badge": count}, "kind": "badge.sync"}),
            "5",
            BADGE_EXPIRATION_SECONDS,
            Some("badge"),
        )
        .await
    }

    async fn post(
        &self,
        token: &str,
        app_id: &str,
        payload: &Value,
        priority: &str,
        expiration: i64,
        collapse_id: Option<&str>,
    ) -> Outcome {
        let Ok(bearer) = self.bearer() else {
            return Outcome::Abandon("apns signing failed".into());
        };
        let mut request = self
            .client
            .post(format!("{}/3/device/{token}", self.base))
            .header("authorization", format!("bearer {bearer}"))
            .header("apns-topic", self.topic(app_id))
            .header("apns-push-type", "alert")
            .header("apns-priority", priority)
            .header(
                "apns-expiration",
                (chrono::Utc::now().timestamp() + expiration).to_string(),
            )
            .json(payload);
        if let Some(id) = collapse_id {
            request = request.header("apns-collapse-id", id);
        }
        let response = request.send().await;
        let response = match response {
            Ok(response) => response,
            Err(_) => {
                return Outcome::Retry {
                    error: "apns network".into(),
                    after: None,
                };
            }
        };
        let status = response.status().as_u16();
        if response.status().is_success() {
            return Outcome::Delivered;
        }
        let after = retry_after(response.headers());
        let body: Value = response.json().await.unwrap_or(Value::Null);
        let reason = safe_reason(body["reason"].as_str().unwrap_or_default());
        if status == 403 && reason == "ExpiredProviderToken" {
            self.token.lock().unwrap().take();
        }
        outcome(status, reason, after)
    }
}

fn outcome(status: u16, reason: &str, after: Option<Duration>) -> Outcome {
    let error = format!("apns {status} {reason}").trim_end().to_owned();
    match (status, reason) {
        // 410 Unregistered or ExpiredToken, or a malformed token.
        (410, _) | (400, "BadDeviceToken") => Outcome::Revoke(error),
        // Every device answers this when `APNS_TOPIC` is wrong; revoking would
        // unregister them all after one bad configuration rollout.
        (400, "DeviceTokenNotForTopic") => {
            tracing::error!(
                "APNs rejected a device for the configured topic; check APNS_TOPIC and the key's team"
            );
            Outcome::Abandon(error)
        }
        (403, "ExpiredProviderToken" | "InvalidProviderToken") | (429, _) | (500..=599, _) => {
            Outcome::Retry { error, after }
        }
        _ => Outcome::Abandon(error),
    }
}

/// The alert the server sends, plus what clients need to open the right place.
pub(super) fn payload(alert: &Alert) -> Value {
    let mut payload = json!({
        "aps": {
            "alert": {"title": alert.title, "body": alert.body},
            "sound": "default",
            "thread-id": alert.thread(),
            "mutable-content": 1,
        },
        "kind": alert.kind,
        "sender": alert.sender,
        "senderId": alert.sender_id,
        "senderAvatarId": alert.sender_avatar_id,
    });
    if let Some(count) = alert.badge_count {
        payload["aps"]["badge"] = json!(count);
    }
    // A DM call rings with the app's ringtone; builds without it play the default sound.
    if alert.kind == "voice.started" && matches!(alert.conversation, Conversation::Direct { .. }) {
        payload["aps"]["sound"] = json!("call-ringtone.wav");
    }
    if let Some(root) = &alert.thread_root_id {
        payload["threadRootId"] = json!(root);
    }
    if alert.retracts {
        // Silently replaces the original (same `apns-collapse-id`). Without
        // `messageId`, releases that predate retraction treat it as text.
        let aps = payload["aps"].as_object_mut().expect("aps object");
        aps.remove("sound");
        aps.insert("interruption-level".into(), json!("passive"));
        payload["kind"] = json!("message.deleted");
        payload["deletedMessageId"] = json!(alert.message_id);
    } else if let Some(id) = &alert.notification_id {
        payload["notificationId"] = json!(id);
    } else {
        payload["messageId"] = json!(alert.message_id);
        // Reply and Mark as read (`NotificationActions` in the iPhone app).
        payload["aps"]["category"] = json!("caper.message");
    }
    if let Some(attachment) = &alert.attachment {
        payload["attachmentUrl"] = json!(attachment.url);
        payload["attachmentContentType"] = json!(attachment.content_type);
        payload["attachmentSize"] = json!(attachment.size);
    }
    match &alert.conversation {
        Conversation::Direct { id } => payload["conversationId"] = json!(id),
        Conversation::Channel {
            space_id,
            channel_id,
            title,
            recipient_count,
        } => {
            payload["spaceId"] = json!(space_id);
            payload["channelId"] = json!(channel_id);
            payload["conversationTitle"] = json!(title);
            payload["recipientCount"] = json!(recipient_count);
        }
        Conversation::Invitation {
            space_id,
            channel_id,
        } => {
            payload["spaceId"] = json!(space_id);
            if let Some(id) = channel_id {
                payload["channelId"] = json!(id);
            }
        }
    }
    payload
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_dead_tokens_retries_and_permanent_failures() {
        for (status, reason) in [
            (410, "Unregistered"),
            (410, "ExpiredToken"),
            (400, "BadDeviceToken"),
        ] {
            assert!(matches!(outcome(status, reason, None), Outcome::Revoke(_)));
        }
        // A configuration mistake, not a dead token: devices stay registered.
        assert_eq!(
            outcome(400, "DeviceTokenNotForTopic", None),
            Outcome::Abandon("apns 400 DeviceTokenNotForTopic".into())
        );
        for (status, reason) in [
            (429, "TooManyRequests"),
            (500, "InternalServerError"),
            (503, "ServiceUnavailable"),
            (403, "ExpiredProviderToken"),
        ] {
            assert!(matches!(
                outcome(status, reason, None),
                Outcome::Retry { .. }
            ));
        }
        assert_eq!(
            outcome(413, "PayloadTooLarge", None),
            Outcome::Abandon("apns 413 PayloadTooLarge".into())
        );
        assert_eq!(
            outcome(400, "BadTopic", None),
            Outcome::Abandon("apns 400 BadTopic".into())
        );
    }

    #[test]
    fn rejects_malformed_identifiers() {
        let (key, _) = credentials::testing::p8();
        assert!(Apns::new(PRODUCTION, DEFAULT_TOPIC, "TEAM123456", "KEY1234567", &key).is_ok());
        assert!(Apns::new(PRODUCTION, DEFAULT_TOPIC, "team id", "KEY1234567", &key).is_err());
        assert!(Apns::new(PRODUCTION, DEFAULT_TOPIC, "TEAM123456", "", &key).is_err());
        assert!(Apns::new(PRODUCTION, " ", "TEAM123456", "KEY1234567", &key).is_err());
        let apns = Apns::new(PRODUCTION, DEFAULT_TOPIC, "TEAM123456", "KEY1234567", &key).unwrap();
        assert!(
            apns.is_macos(DEFAULT_MACOS_TOPIC)
                && !apns.is_macos(DEFAULT_TOPIC)
                && !apns.is_macos("")
        );
        // The Mac topic must not swallow iPhone devices.
        let mac = |topic| {
            Apns::new(PRODUCTION, DEFAULT_TOPIC, "TEAM123456", "KEY1234567", &key)
                .unwrap()
                .with_macos_topic(topic)
        };
        assert!(mac(DEFAULT_TOPIC).is_err() && mac("").is_err());
        assert!(
            mac("chat.example.mac")
                .unwrap()
                .is_macos("chat.example.mac")
        );
    }
}
