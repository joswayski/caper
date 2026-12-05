//! Web Push to browsers: VAPID (RFC 8292) authentication with an ES256 JWT per
//! push service, and `aes128gcm` payload encryption (RFC 8291) to the
//! subscription's P-256 key. The browser's service worker shows the alert.
use super::{Alert, Conversation, Outcome, credentials, retry_after};
use aws_lc_rs::{
    aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    agreement::{self, ECDH_P256, UnparsedPublicKey},
    rand::{SecureRandom, SystemRandom},
    signature::{EcdsaKeyPair, KeyPair},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(10);
/// VAPID JWTs may last up to 24 hours; reuse each for an hour.
const TOKEN_LIFETIME: Duration = Duration::from_secs(60 * 60);
const RECORD_SIZE: u32 = 4096;
/// RFC 8291: at most 3993 octets of plaintext fit one 4096-octet record.
const MAX_PLAINTEXT: usize = 3993;
pub(crate) const DEFAULT_SUBJECT: &str = "https://caper.chat";

/// The browser subscription's keys (base64url, as `PushSubscription.toJSON()` gives them).
pub(crate) struct Keys<'a> {
    pub p256dh: &'a str,
    pub auth: &'a str,
}

pub(crate) struct WebPush {
    client: reqwest::Client,
    key: EcdsaKeyPair,
    /// The VAPID public key, base64url, as browsers take it in `applicationServerKey`.
    public_key: String,
    subject: String,
    tokens: Mutex<HashMap<String, (String, Instant)>>,
}

/// Push services browsers use. Subscriptions name their endpoint, so only
/// these hosts are ever contacted; anything else is refused at registration.
const SERVICES: [&str; 4] = [
    "fcm.googleapis.com",
    "push.services.mozilla.com",
    "notify.windows.com",
    "push.apple.com",
];

/// An `https` endpoint on a known push service, without credentials or an
/// unusual port.
pub(crate) fn endpoint_allowed(endpoint: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(endpoint) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && SERVICES
            .iter()
            .any(|service| host == *service || host.ends_with(&format!(".{service}")))
}

/// A subscription's `p256dh` must be an uncompressed P-256 point and `auth`
/// 16 bytes.
pub(crate) fn keys_valid(p256dh: &str, auth: &str) -> bool {
    let point = URL_SAFE_NO_PAD.decode(p256dh.trim_end_matches('='));
    let secret = URL_SAFE_NO_PAD.decode(auth.trim_end_matches('='));
    matches!((point, secret), (Ok(point), Ok(secret))
        if point.len() == 65 && point[0] == 4 && secret.len() == 16)
}

impl WebPush {
    pub(crate) fn new(private_key: &str, subject: &str) -> Result<Self, &'static str> {
        let subject = subject.trim();
        if !(subject.starts_with("mailto:") || subject.starts_with("https://"))
            || !subject.bytes().all(|b| b.is_ascii_graphic())
        {
            return Err("VAPID_SUBJECT must be a mailto: or https: URL");
        }
        let key = credentials::ecdsa_key(private_key)?;
        Ok(Self {
            client: crate::http_client_builder()
                .timeout(TIMEOUT)
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|_| "Web Push client configuration is invalid")?,
            public_key: URL_SAFE_NO_PAD.encode(key.public_key().as_ref()),
            key,
            subject: subject.to_owned(),
            tokens: Mutex::new(HashMap::new()),
        })
    }

    pub(crate) fn public_key(&self) -> &str {
        &self.public_key
    }

    /// One JWT per push service origin (its `aud`), reused for an hour.
    fn vapid(&self, audience: &str) -> Result<String, ()> {
        const MAX_CACHED_TOKENS: usize = 256;
        let mut tokens = self.tokens.lock().unwrap();
        if let Some((token, issued)) = tokens.get(audience)
            && issued.elapsed() < TOKEN_LIFETIME
        {
            return Ok(token.clone());
        }
        let token = credentials::es256(
            &self.key,
            &json!({"typ": "JWT", "alg": "ES256"}),
            &json!({
                "aud": audience,
                "exp": chrono::Utc::now().timestamp() + 12 * 60 * 60,
                "sub": self.subject,
            }),
        )?;
        if tokens.len() >= MAX_CACHED_TOKENS {
            tokens.retain(|_, (_, issued)| issued.elapsed() < TOKEN_LIFETIME);
            if tokens.len() >= MAX_CACHED_TOKENS
                && let Some(oldest) = tokens
                    .iter()
                    .min_by_key(|(_, (_, issued))| *issued)
                    .map(|(k, _)| k.clone())
            {
                tokens.remove(&oldest);
            }
        }
        tokens.insert(audience.to_owned(), (token.clone(), Instant::now()));
        Ok(token)
    }

    /// `account` is the recipient's external ID, which the worker checks
    /// before acting on Reply or Mark as read.
    pub(crate) async fn send(
        &self,
        endpoint: &str,
        keys: &Keys<'_>,
        account: &str,
        alert: &Alert,
    ) -> Outcome {
        let ttl = if alert.kind == "voice.started" {
            300
        } else {
            86_400
        };
        let Ok(url) = reqwest::Url::parse(endpoint) else {
            return Outcome::Abandon("webpush endpoint invalid".into());
        };
        let audience = url.origin().ascii_serialization();
        let Ok(jwt) = self.vapid(&audience) else {
            return Outcome::Abandon("webpush signing failed".into());
        };
        let Ok(body) = encrypt_for(&payload(alert, account), keys) else {
            return Outcome::Abandon("webpush encryption failed".into());
        };
        let mut request = self
            .client
            .post(url)
            .header(
                "authorization",
                format!("vapid t={jwt}, k={}", self.public_key),
            )
            .header("ttl", ttl.to_string())
            .header("urgency", if alert.retracts { "normal" } else { "high" })
            .header("content-encoding", "aes128gcm")
            .header("content-type", "application/octet-stream")
            .body(body);
        // A deletion replaces its original if the browser has not fetched it yet.
        if let Some(topic) = alert.collapse_id() {
            request = request.header("topic", topic);
        }
        let response = match request.send().await {
            Ok(response) => response,
            Err(_) => {
                return Outcome::Retry {
                    error: "webpush network".into(),
                    after: None,
                };
            }
        };
        outcome(response.status().as_u16(), retry_after(response.headers()))
    }
}

fn outcome(status: u16, after: Option<Duration>) -> Outcome {
    let error = format!("webpush {status}");
    match status {
        200..=299 => Outcome::Delivered,
        // The browser unsubscribed, or the subscription expired.
        404 | 410 => Outcome::Revoke(error),
        429 | 500..=599 => Outcome::Retry { error, after },
        // 403 usually means the subscription was made with another VAPID key;
        // the browser resubscribes with the current key on its next visit.
        _ => Outcome::Abandon(error),
    }
}

/// What the service worker shows. Field names match the account gateway's
/// `notification.created`, plus `accountId`.
pub(super) fn payload(alert: &Alert, account: &str) -> Value {
    let mut data = json!({
        "kind": alert.kind,
        "title": alert.title,
        "body": alert.body,
        "sender": alert.sender,
        "senderId": alert.sender_id,
        "senderAvatarId": alert.sender_avatar_id,
        "accountId": account,
    });
    if alert.retracts {
        data["kind"] = json!("message.deleted");
        data["deletedMessageId"] = json!(alert.message_id);
    } else if let Some(id) = &alert.notification_id {
        data["notificationId"] = json!(id);
    } else {
        data["messageId"] = json!(alert.message_id);
    }
    if let Some(root) = &alert.thread_root_id {
        data["threadRootId"] = json!(root);
    }
    if let Some(attachment) = &alert.attachment {
        data["attachmentUrl"] = json!(attachment.url);
        data["attachmentContentType"] = json!(attachment.content_type);
        data["attachmentSize"] = json!(attachment.size);
    }
    match &alert.conversation {
        Conversation::Direct { id } => data["conversationId"] = json!(id),
        Conversation::Channel {
            space_id,
            channel_id,
            ..
        } => {
            data["spaceId"] = json!(space_id);
            data["channelId"] = json!(channel_id);
        }
        Conversation::Invitation {
            space_id,
            channel_id,
        } => {
            data["spaceId"] = json!(space_id);
            if let Some(id) = channel_id {
                data["channelId"] = json!(id);
            }
        }
    }
    data
}

/// Encrypts to the subscription with a fresh sender key and salt. A payload
/// too large for one record drops its attachment preview first.
fn encrypt_for(payload: &Value, keys: &Keys<'_>) -> Result<Vec<u8>, ()> {
    let mut plaintext = payload.to_string().into_bytes();
    if plaintext.len() > MAX_PLAINTEXT {
        let mut smaller = payload.clone();
        if let Some(object) = smaller.as_object_mut() {
            for key in ["attachmentUrl", "attachmentContentType", "attachmentSize"] {
                object.remove(key);
            }
        }
        plaintext = smaller.to_string().into_bytes();
    }
    if plaintext.len() > MAX_PLAINTEXT {
        return Err(());
    }
    let decode = |value: &str| {
        URL_SAFE_NO_PAD
            .decode(value.trim_end_matches('='))
            .map_err(|_| ())
    };
    let random = SystemRandom::new();
    let mut salt = [0; 16];
    random.fill(&mut salt).map_err(|_| ())?;
    let sender = agreement::PrivateKey::generate(&ECDH_P256).map_err(|_| ())?;
    encrypt(
        &plaintext,
        &decode(keys.p256dh)?,
        &decode(keys.auth)?,
        &sender,
        &salt,
    )
}

fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes any key length");
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

/// RFC 8291 section 3 with one `aes128gcm` record (RFC 8188).
fn encrypt(
    plaintext: &[u8],
    ua_public: &[u8],
    auth_secret: &[u8],
    sender: &agreement::PrivateKey,
    salt: &[u8; 16],
) -> Result<Vec<u8>, ()> {
    let as_public = sender.compute_public_key().map_err(|_| ())?;
    let as_public = as_public.as_ref();
    let ecdh_secret = agreement::agree(
        sender,
        UnparsedPublicKey::new(&ECDH_P256, ua_public),
        (),
        |secret| Ok(secret.to_vec()),
    )?;
    let prk_key = hmac(auth_secret, &[&ecdh_secret]);
    let ikm = hmac(&prk_key, &[b"WebPush: info\0", ua_public, as_public, &[1]]);
    let prk = hmac(salt, &[&ikm]);
    let cek = hmac(&prk, &[b"Content-Encoding: aes128gcm\0", &[1]]);
    let nonce = hmac(&prk, &[b"Content-Encoding: nonce\0", &[1]]);
    let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &cek[..16]).map_err(|_| ())?);
    let nonce = Nonce::try_assume_unique_for_key(&nonce[..12]).map_err(|_| ())?;
    let mut record = plaintext.to_vec();
    // The last (only) record ends with the 0x02 delimiter and no padding.
    record.push(2);
    key.seal_in_place_append_tag(nonce, Aad::empty(), &mut record)
        .map_err(|_| ())?;
    let mut body = Vec::with_capacity(86 + record.len());
    body.extend_from_slice(salt);
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(u8::try_from(as_public.len()).map_err(|_| ())?);
    body.extend_from_slice(as_public);
    body.extend_from_slice(&record);
    Ok(body)
}

#[cfg(test)]
pub(super) mod testing {
    //! A browser's side of RFC 8291, to read what the sender produced.
    use super::*;
    use aws_lc_rs::aead::NONCE_LEN;

    /// A subscription key pair and auth secret: `(private, p256dh, auth)`.
    pub(crate) fn subscription() -> (agreement::PrivateKey, String, String) {
        let private = agreement::PrivateKey::generate(&ECDH_P256).unwrap();
        let public = private.compute_public_key().unwrap();
        let mut auth = [0; 16];
        SystemRandom::new().fill(&mut auth).unwrap();
        (
            private,
            URL_SAFE_NO_PAD.encode(public.as_ref()),
            URL_SAFE_NO_PAD.encode(auth),
        )
    }

    pub(crate) fn decrypt(
        body: &[u8],
        private: &agreement::PrivateKey,
        p256dh: &str,
        auth: &str,
    ) -> Option<Vec<u8>> {
        let ua_public = URL_SAFE_NO_PAD.decode(p256dh).ok()?;
        let auth = URL_SAFE_NO_PAD.decode(auth).ok()?;
        let salt = body.get(..16)?;
        if body.get(16..20)? != RECORD_SIZE.to_be_bytes() || *body.get(20)? != 65 {
            return None;
        }
        let as_public = body.get(21..86)?;
        let ecdh = agreement::agree(
            private,
            UnparsedPublicKey::new(&ECDH_P256, as_public),
            (),
            |secret| Ok(secret.to_vec()),
        )
        .ok()?;
        let prk_key = hmac(&auth, &[&ecdh]);
        let ikm = hmac(&prk_key, &[b"WebPush: info\0", &ua_public, as_public, &[1]]);
        let prk = hmac(salt, &[&ikm]);
        let cek = hmac(&prk, &[b"Content-Encoding: aes128gcm\0", &[1]]);
        let nonce = hmac(&prk, &[b"Content-Encoding: nonce\0", &[1]]);
        let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &cek[..16]).ok()?);
        let mut record = body.get(86..)?.to_vec();
        let plain = key
            .open_in_place(
                Nonce::try_assume_unique_for_key(&nonce[..NONCE_LEN]).ok()?,
                Aad::empty(),
                &mut record,
            )
            .ok()?;
        (plain.last() == Some(&2)).then(|| plain[..plain.len() - 1].to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(value: &str) -> Vec<u8> {
        URL_SAFE_NO_PAD.decode(value).unwrap()
    }

    /// The worked example in RFC 8291 sections 5 and Appendix A.
    #[test]
    fn encrypts_the_rfc_8291_example_byte_for_byte() {
        let sender = agreement::PrivateKey::from_private_key(
            &ECDH_P256,
            &b64("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw"),
        )
        .unwrap();
        let salt: [u8; 16] = b64("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
        let body = encrypt(
            b"When I grow up, I want to be a watermelon",
            &b64("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4"),
            &b64("BTBZMqHH6r4Tts7J_aSIgg"),
            &sender,
            &salt,
        )
        .unwrap();
        assert_eq!(
            URL_SAFE_NO_PAD.encode(body),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27ml\
             mlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPT\
             pK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
    }

    #[test]
    fn only_known_push_services_and_well_formed_keys_are_accepted() {
        for allowed in [
            "https://fcm.googleapis.com/fcm/send/abc:def",
            "https://updates.push.services.mozilla.com/wpush/v2/gAAA",
            "https://wns2-par02p.notify.windows.com/w/?token=x",
            "https://web.push.apple.com/QGuQ",
        ] {
            assert!(endpoint_allowed(allowed), "{allowed}");
        }
        for refused in [
            "http://fcm.googleapis.com/fcm/send/abc",
            "https://fcm.googleapis.com:8443/fcm/send/abc",
            "https://user@fcm.googleapis.com/fcm/send/abc",
            "https://evilfcm.googleapis.com.example/x",
            "https://notpush.apple.com/x",
            "https://169.254.169.254/latest/meta-data",
            "https://localhost/x",
            "not a url",
        ] {
            assert!(!endpoint_allowed(refused), "{refused}");
        }
        let point = "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
        assert!(keys_valid(point, "BTBZMqHH6r4Tts7J_aSIgg"));
        assert!(keys_valid(&format!("{point}="), "BTBZMqHH6r4Tts7J_aSIgg=="));
        assert!(!keys_valid(&point[..40], "BTBZMqHH6r4Tts7J_aSIgg"));
        assert!(!keys_valid(point, "BTBZMqHH6r4Tts7J"));
        assert!(!keys_valid("not base64!", "BTBZMqHH6r4Tts7J_aSIgg"));
    }

    #[test]
    fn subscriptions_read_what_was_sent_and_oversized_previews_are_dropped() {
        let (private, p256dh, auth) = testing::subscription();
        let keys = Keys {
            p256dh: &p256dh,
            auth: &auth,
        };
        let payload = json!({"title": "Alice", "body": "hi", "attachmentUrl": "https://cdn/x"});
        let body = encrypt_for(&payload, &keys).unwrap();
        let plain = testing::decrypt(&body, &private, &p256dh, &auth).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&plain).unwrap(), payload);
        // A fresh sender key and salt every time.
        assert_ne!(encrypt_for(&payload, &keys).unwrap()[..86], body[..86]);
        let (other, ..) = testing::subscription();
        assert!(testing::decrypt(&body, &other, &p256dh, &auth).is_none());

        let long = json!({"body": "x".repeat(3970), "attachmentUrl": "https://cdn/x"});
        let plain = testing::decrypt(
            &encrypt_for(&long, &keys).unwrap(),
            &private,
            &p256dh,
            &auth,
        )
        .unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&plain).unwrap(),
            json!({"body": "x".repeat(3970)})
        );
        assert!(encrypt_for(&json!({"body": "x".repeat(4000)}), &keys).is_err());
    }

    #[test]
    fn classifies_push_service_replies() {
        assert_eq!(outcome(201, None), Outcome::Delivered);
        assert_eq!(outcome(410, None), Outcome::Revoke("webpush 410".into()));
        assert_eq!(outcome(404, None), Outcome::Revoke("webpush 404".into()));
        assert_eq!(
            outcome(429, Some(Duration::from_secs(9))),
            Outcome::Retry {
                error: "webpush 429".into(),
                after: Some(Duration::from_secs(9))
            }
        );
        assert!(matches!(outcome(503, None), Outcome::Retry { .. }));
        assert_eq!(outcome(403, None), Outcome::Abandon("webpush 403".into()));
        assert_eq!(outcome(413, None), Outcome::Abandon("webpush 413".into()));
    }
}
