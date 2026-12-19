use super::{credentials::testing, *};
use crate::{Cloudflare, Config, auth::random_id, presence};
use axum::{
    body::{Body, to_bytes},
    http::{Request, Version},
    response::{IntoResponse, Response},
};
use chrono::{TimeDelta, Utc};
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    future::IntoFuture,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use tower::ServiceExt;
use uuid::Uuid;

// ---- Mock APNs and FCM -----------------------------------------------------

struct Recorded {
    path: String,
    version: Version,
    headers: axum::http::HeaderMap,
    body: Value,
    raw: Vec<u8>,
}

/// One loopback server plays APNs (HTTP/2 without TLS) or FCM and Google's
/// token endpoint. Replies are scripted in order; the default is 200.
#[derive(Default)]
struct Mock {
    requests: Mutex<Vec<Recorded>>,
    replies: Mutex<VecDeque<(u16, Value, Option<u64>)>>,
    assertions: Mutex<Vec<String>>,
}

impl Mock {
    fn reply(&self, status: u16, body: Value, retry_after: Option<u64>) {
        self.replies
            .lock()
            .unwrap()
            .push_back((status, body, retry_after));
    }

    fn take(&self) -> Vec<Recorded> {
        std::mem::take(&mut self.requests.lock().unwrap())
    }
}

async fn mock() -> (String, Arc<Mock>) {
    let mock = Arc::new(Mock::default());
    let router = Router::new()
        .route("/token", post(token_endpoint))
        .fallback(provider_endpoint)
        .with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(axum::serve(listener, router).into_future());
    (format!("http://{address}"), mock)
}

async fn token_endpoint(State(mock): State<Arc<Mock>>, body: String) -> Json<Value> {
    let mut assertions = mock.assertions.lock().unwrap();
    assert!(body.contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer"));
    assertions.push(
        body.split('&')
            .find_map(|pair| pair.strip_prefix("assertion="))
            .unwrap()
            .to_owned(),
    );
    Json(json!({
        "access_token": format!("access-{}", assertions.len()),
        "expires_in": 3599,
        "token_type": "Bearer",
    }))
}

async fn provider_endpoint(
    State(mock): State<Arc<Mock>>,
    request: axum::extract::Request,
) -> Response {
    let (parts, body) = request.into_parts();
    let body = to_bytes(body, 64 * 1024).await.unwrap();
    mock.requests.lock().unwrap().push(Recorded {
        path: parts.uri.path().to_owned(),
        version: parts.version,
        headers: parts.headers,
        body: serde_json::from_slice(&body).unwrap_or(Value::Null),
        raw: body.to_vec(),
    });
    let (status, body, retry_after) =
        mock.replies
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or((200, json!({}), None));
    let mut response = (StatusCode::from_u16(status).unwrap(), Json(body)).into_response();
    if let Some(seconds) = retry_after {
        response
            .headers_mut()
            .insert("retry-after", seconds.to_string().parse().unwrap());
    }
    response
}

fn service_account(base: &str, private_key: &str) -> String {
    json!({
        "type": "service_account",
        "project_id": "caper-test",
        "private_key_id": "key-1",
        "private_key": private_key,
        "client_email": "caper-push@caper-test.iam.gserviceaccount.com",
        "token_uri": format!("{base}/token"),
    })
    .to_string()
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn channel_alert(text: &str) -> Alert {
    Alert::new(
        "mention.user",
        "message00000001",
        Conversation::Channel {
            space_id: "space0000001".into(),
            channel_id: "chan00000001".into(),
            title: "#general (Studio)".into(),
            recipient_count: 2,
        },
        "Alice",
        "alice0000001",
        Some(317),
        text,
    )
}

#[test]
fn dm_calls_ring_with_the_ringtone_on_apple_devices() {
    let call = |kind: &str| {
        apns::payload(&Alert::new(
            kind,
            "m",
            Conversation::Direct {
                id: "dm0000000001".into(),
            },
            "Alice",
            "alice0000001",
            None,
            "Calling you",
        ))
    };
    assert_eq!(call("voice.started")["aps"]["sound"], "call-ringtone.wav");
    assert_eq!(call("direct.message")["aps"]["sound"], "default");
}

const APNS_TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

// ---- Content and configuration ---------------------------------------------

#[test]
fn previews_trim_truncate_to_180_characters_and_name_empty_messages() {
    assert_eq!(preview("  hello \n"), "hello");
    assert_eq!(preview(" \n "), "Sent a message");
    let exact = "é".repeat(180);
    assert_eq!(preview(&exact), exact);
    let long = format!("{} tail", "🙂".repeat(200));
    let cut = preview(&long);
    assert_eq!(cut.chars().count(), 180);
    assert!(cut.ends_with("🙂…"));
    // No space before the ellipsis when the cut lands after one.
    let spaced = format!("{} b", "a".repeat(178));
    assert_eq!(
        preview(&format!("{spaced}{}", "c".repeat(10))),
        format!("{}…", "a".repeat(178))
    );
    let alert = channel_alert("hi");
    assert_eq!(alert.title, "Alice · #general (Studio)");
    let direct = Alert::new(
        "direct.message",
        "m",
        Conversation::Direct {
            id: "dm0000000001".into(),
        },
        "Alice",
        "a",
        None,
        "",
    );
    assert_eq!(
        (direct.title.as_str(), direct.body.as_str(), direct.thread()),
        ("Alice", "Sent a message", "dm0000000001".to_owned())
    );
}

#[test]
fn gif_notifications_name_the_gif_unless_captioned() {
    let gif = json!({"provider":"klipy","kind":"gif","slug":"hi","width":1,"height":1,"gif":"https://static.klipy.com/a.gif"});
    let mut sticker = gif.clone();
    sticker["kind"] = json!("sticker");
    for (message, expected) in [
        (json!({"content":{"text":"","gif":gif}}), "Sent a GIF"),
        (
            json!({"content":{"text":" ","gif":sticker}}),
            "Sent a sticker",
        ),
        (json!({"content":{"text":"lol","gif":gif}}), "lol"),
        (
            json!({"content":{"text":""},"forward":{"message":{"content":{"text":"","gif":gif}}}}),
            "Sent a GIF",
        ),
    ] {
        let text = message["content"]["text"].as_str().unwrap();
        let alert = apns::payload(&channel_alert(text).with_content(&message, None));
        assert_eq!(alert["aps"]["alert"]["body"], expected);
        assert!(alert.get("attachmentUrl").is_none());
    }
}

#[test]
fn file_notifications_use_one_original_and_keep_text_without_media() {
    let signer = CdnSigner::new("https://cdn.test".into(), vec![7; 32]);
    let photo = json!({"id":"photo1","kind":"image","contentType":"image/webp","size":50_000_000});
    let document = json!({"id":"doc1","kind":"file","contentType":"application/pdf","size":400,"name":"plan.pdf"});
    let mut oversized = photo.clone();
    oversized["size"] = json!(50_000_001);
    let mut deleted = photo.clone();
    deleted["unavailable"] = json!(true);
    let mut spoiler_photo = photo.clone();
    spoiler_photo["spoiler"] = json!(true);
    let mut spoiler_document = document.clone();
    spoiler_document["spoiler"] = json!(true);
    for (text, files, expected, media) in [
        ("", vec![spoiler_photo.clone()], "Sent a file", false),
        ("", vec![spoiler_document], "Sent a file", false),
        ("caption", vec![spoiler_photo.clone()], "caption", false),
        ("", vec![spoiler_photo, photo.clone()], "Sent 2 files", true),
        ("", vec![photo.clone()], "Sent a photo", true),
        (
            "Sent a message",
            vec![photo.clone()],
            "Sent a message",
            true,
        ),
        ("", vec![document.clone()], "Sent a file: plan.pdf", false),
        ("", vec![document, photo.clone()], "Sent 2 files", true),
        ("", vec![oversized], "Sent a photo", false),
        ("", vec![deleted], "Sent a photo", false),
    ] {
        let message = json!({"content":{"text":text,"attachments":files}});
        let alert = channel_alert(text).with_content(&message, Some(&signer));
        let apns = apns::payload(&alert);
        let fcm = fcm::message("device", &alert)["message"]["data"].clone();
        assert_eq!(apns["aps"]["alert"]["body"], expected);
        assert_eq!(fcm["body"], expected);
        if media {
            let url = apns["attachmentUrl"].as_str().unwrap();
            assert!(url.starts_with("https://cdn.test/assets/photo1?exp="));
            let expires: i64 = url
                .split("exp=")
                .nth(1)
                .unwrap()
                .split('&')
                .next()
                .unwrap()
                .parse()
                .unwrap();
            assert!((899..=900).contains(&(expires - now())));
            assert_eq!(fcm["attachmentUrl"], url);
            assert_eq!(apns["attachmentContentType"], "image/webp");
            assert_eq!(apns["attachmentSize"], 50_000_000);
            assert_eq!(fcm["attachmentSize"], "50000000");
        } else {
            assert!(apns.get("attachmentUrl").is_none());
            assert!(fcm.get("attachmentUrl").is_none());
        }
        let unsigned = apns::payload(&channel_alert(text).with_content(&message, None));
        assert_eq!(unsigned["aps"]["alert"]["body"], expected);
        assert!(unsigned.get("attachmentUrl").is_none());
    }
    let forwarded = json!({"forward":{"message":{"content":{"attachments":[photo]}}}});
    let alert = apns::payload(&channel_alert("").with_content(&forwarded, Some(&signer)));
    assert_eq!(alert["aps"]["alert"]["body"], "Sent a photo");
    assert!(
        alert["attachmentUrl"]
            .as_str()
            .unwrap()
            .contains("/assets/photo1?")
    );
    let video = json!({"id":"video1","kind":"video","contentType":"video/mp4","size":120_000_000,
        "preview":{"contentType":"image/jpeg","size":321}});
    for forwarded in [false, true] {
        let message = if forwarded {
            json!({"forward":{"message":{"content":{"attachments":[video.clone()]}}}})
        } else {
            json!({"content":{"attachments":[video.clone()]}})
        };
        let alert = channel_alert("").with_content(&message, Some(&signer));
        let apns = apns::payload(&alert);
        let fcm = fcm::message("device", &alert)["message"]["data"].clone();
        assert_eq!(apns["aps"]["alert"]["body"], "Sent a video");
        assert!(
            apns["attachmentUrl"]
                .as_str()
                .unwrap()
                .contains("/preview/video1?")
        );
        assert_eq!(apns["attachmentContentType"], "image/jpeg");
        assert_eq!(apns["attachmentSize"], 321);
        assert_eq!(fcm["attachmentUrl"], apns["attachmentUrl"]);
        assert_eq!(fcm["attachmentSize"], "321");
        let mut hidden = message;
        let pointer = if forwarded {
            "/forward/message/content/attachments/0"
        } else {
            "/content/attachments/0"
        };
        // The marker is per-message, including forwarded source snapshots.
        let attachment = hidden.pointer_mut(pointer).unwrap();
        attachment["spoiler"] = json!(true);
        let hidden = apns::payload(&channel_alert("").with_content(&hidden, Some(&signer)));
        assert_eq!(hidden["aps"]["alert"]["body"], "Sent a file");
        assert!(hidden.get("attachmentUrl").is_none());
    }
    let without_poster = json!({"content":{"attachments":[{"id":"video1","kind":"video","contentType":"video/mp4","size":400}]}});
    let fallback = apns::payload(&channel_alert("").with_content(&without_poster, Some(&signer)));
    assert_eq!(fallback["aps"]["alert"]["body"], "Sent a video");
    assert!(fallback.get("attachmentUrl").is_none());
}

#[test]
fn platforms_need_the_flag_the_list_and_credentials_that_load() {
    let (p8, _) = testing::p8();
    let (rsa, _) = testing::rsa();
    let escaped = p8.replace('\n', "\\n");
    let account = service_account("https://oauth2.example", &rsa);
    let names = |push: &Push| {
        push.platforms()
            .iter()
            .map(|p| p.name())
            .collect::<Vec<_>>()
    };
    let listed = RuntimeEnvironment::from_values_for_test([
        ("NOTIFICATIONS_ENABLED", "true"),
        ("PUSH_PLATFORMS", " fcm, apns,apnsSandbox, webpush"),
        ("APNS_TEAM_ID", "TEAM123456"),
        ("APNS_KEY_ID", "KEY1234567"),
        ("APNS_PRIVATE_KEY", &escaped),
        ("FCM_SERVICE_ACCOUNT_JSON", &account),
    ]);
    let push = Push::from_env(&listed);
    assert!(push.enabled());
    // apnsSandbox is listed but has no key of its own.
    assert_eq!(names(&push), ["apns", "fcm"]);
    let sandbox = RuntimeEnvironment::from_values_for_test([
        ("NOTIFICATIONS_ENABLED", "1"),
        ("PUSH_PLATFORMS", "apnsSandbox,fcm"),
        ("APNS_TEAM_ID", "TEAM123456"),
        ("APNS_SANDBOX_KEY_ID", "KEY7654321"),
        ("APNS_SANDBOX_PRIVATE_KEY", &p8),
        ("FCM_SERVICE_ACCOUNT_JSON", "{\"project_id\":\"caper\"}"),
    ]);
    assert_eq!(names(&Push::from_env(&sandbox)), ["apnsSandbox"]);
    let off = RuntimeEnvironment::from_values_for_test([
        ("PUSH_PLATFORMS", "apns,fcm"),
        ("APNS_TEAM_ID", "TEAM123456"),
        ("APNS_KEY_ID", "KEY1234567"),
        ("APNS_PRIVATE_KEY", &p8),
    ]);
    assert!(!Push::from_env(&off).enabled());
    assert!(Push::from_env(&off).platforms().is_empty());
    let unlisted = RuntimeEnvironment::from_values_for_test([
        ("NOTIFICATIONS_ENABLED", "true"),
        ("APNS_TEAM_ID", "TEAM123456"),
        ("APNS_KEY_ID", "KEY1234567"),
        ("APNS_PRIVATE_KEY", &p8),
    ]);
    assert!(Push::from_env(&unlisted).platforms().is_empty());
}

#[test]
fn device_input_checks_platform_token_shape_and_app_id() {
    let all = Platform::ALL;
    let error =
        |body: Value, platforms: &[Platform]| device_input(&body, platforms).unwrap_err().message;
    assert_eq!(
        device_input(&json!({"platform": "apns", "token": APNS_TOKEN.to_uppercase(), "appId": "chat.caper.ios"}), &all).unwrap(),
        Device { platform: Platform::Apns, token: APNS_TOKEN.into(), app_id: "chat.caper.ios".into(), keys: None }
    );
    let (_, p256dh, auth) = webpush::testing::subscription();
    let endpoint = "https://fcm.googleapis.com/fcm/send/abc:def";
    assert_eq!(
        device_input(&json!({"platform": "webPush", "token": endpoint, "keys": {"p256dh": p256dh, "auth": auth}}), &all).unwrap(),
        Device { platform: Platform::WebPush, token: endpoint.into(), app_id: String::new(), keys: Some((p256dh.clone(), auth.clone())) }
    );
    // Only known push services are ever contacted.
    assert_eq!(
        error(
            json!({"platform": "webPush", "token": "https://10.0.0.1/x", "keys": {"p256dh": p256dh, "auth": auth}}),
            &all
        ),
        "invalid push token"
    );
    for keys in [
        json!(null),
        json!({"p256dh": p256dh}),
        json!({"p256dh": "AAAA", "auth": auth}),
    ] {
        assert_eq!(
            error(
                json!({"platform": "webPush", "token": endpoint, "keys": keys}),
                &all
            ),
            "invalid push keys"
        );
    }
    assert_eq!(
        error(json!({"platform": "fcm", "token": "t"}), &[Platform::Apns]),
        "push platform unavailable"
    );
    assert_eq!(
        error(json!({"platform": "webpush", "token": "t"}), &all),
        "push platform unavailable"
    );
    assert_eq!(
        error(json!({"token": "t"}), &all),
        "push platform unavailable"
    );
    for token in [
        json!("ab".repeat(31)),
        json!("zz".repeat(32)),
        json!("a".repeat(201)),
        json!(42),
    ] {
        assert_eq!(
            error(json!({"platform": "apnsSandbox", "token": token}), &all),
            "invalid push token"
        );
    }
    assert!(device_input(&json!({"platform": "apns", "token": "a".repeat(200)}), &all).is_ok());
    for token in ["", "has space", "tab\t", "é"] {
        assert_eq!(
            error(json!({"platform": "fcm", "token": token}), &all),
            "invalid push token"
        );
    }
    assert_eq!(
        error(json!({"platform": "fcm", "token": "x".repeat(4097)}), &all),
        "invalid push token"
    );
    assert!(
        device_input(
            &json!({"platform": "fcm", "token": "x:y".repeat(1365), "appId": null}),
            &all
        )
        .is_ok()
    );
    assert_eq!(
        error(
            json!({"platform": "fcm", "token": "t", "appId": "a b"}),
            &all
        ),
        "invalid app id"
    );
}

#[tokio::test]
async fn config_requires_an_account_and_lists_only_available_platforms() {
    let (rsa, _) = testing::rsa();
    let fcm_only = Push::with_providers(Providers {
        fcm: Some(
            fcm::Fcm::new(
                "http://127.0.0.1:9",
                &service_account("http://127.0.0.1:9", &rsa),
            )
            .unwrap(),
        ),
        ..Providers::default()
    });
    for (auth_fixture, push, expected) in [
        (false, Push::default(), (StatusCode::UNAUTHORIZED, None)),
        (
            true,
            Push::default(),
            (StatusCode::OK, Some(json!({"platforms": []}))),
        ),
        (
            true,
            fcm_only,
            (StatusCode::OK, Some(json!({"platforms": ["fcm"]}))),
        ),
    ] {
        let mut config = Config::test(false);
        config.auth_fixture = auth_fixture;
        let mut state = AppState::new(config, Arc::new(Cloudflare::new()));
        state.push = push;
        let response = crate::app(state)
            .oneshot(
                Request::builder()
                    .uri("/api/push/config")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        assert_eq!(
            (
                status,
                expected
                    .1
                    .is_some()
                    .then(|| serde_json::from_slice::<Value>(&body).unwrap())
            ),
            expected
        );
    }
}

// ---- Providers against mock servers ----------------------------------------

#[tokio::test]
async fn config_offers_the_vapid_key_with_web_push() {
    let (vapid, public) = testing::p8();
    let push = Push::with_providers(Providers {
        web_push: Some(webpush::WebPush::new(&vapid, "mailto:push@caper.chat").unwrap()),
        ..Providers::default()
    });
    assert_eq!(
        push.platforms()
            .iter()
            .map(|p| p.name())
            .collect::<Vec<_>>(),
        ["webPush"]
    );
    let mut config = Config::test(false);
    config.auth_fixture = true;
    let mut state = AppState::new(config, Arc::new(Cloudflare::new()));
    state.push = push;
    let response = crate::app(state)
        .oneshot(
            Request::builder()
                .uri("/api/push/config")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024).await.unwrap()).unwrap();
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    assert_eq!(
        body,
        json!({"platforms": ["webPush"], "webPushKey": URL_SAFE_NO_PAD.encode(public)})
    );
    assert!(webpush::WebPush::new(&vapid, "caper.chat").is_err());
}

#[tokio::test]
async fn apns_sends_http2_alerts_with_a_cached_es256_token_and_classifies_replies() {
    let (base, mock) = mock().await;
    let (p8, public_key) = testing::p8();
    let apns = apns::Apns::new(
        &base,
        "chat.caper.ios",
        "TEAM123456",
        "KEY1234567",
        &p8.replace('\n', "\\n"),
    )
    .unwrap();
    let alert = channel_alert("Hello @bob");
    assert_eq!(apns.send(APNS_TOKEN, "", &alert).await, Outcome::Delivered);
    assert_eq!(apns.send(APNS_TOKEN, "", &alert).await, Outcome::Delivered);
    let requests = mock.take();
    assert_eq!(requests.len(), 2);
    let first = &requests[0];
    assert_eq!(first.version, Version::HTTP_2);
    assert_eq!(first.path, format!("/3/device/{APNS_TOKEN}"));
    let header = |name: &str| first.headers[name].to_str().unwrap().to_owned();
    assert_eq!(header("apns-topic"), "chat.caper.ios");
    assert_eq!(header("apns-push-type"), "alert");
    assert_eq!(header("apns-priority"), "10");
    let expiration: i64 = header("apns-expiration").parse().unwrap();
    assert!((expiration - now() - 86_400).abs() <= 5, "{expiration}");
    let bearer = header("authorization");
    let jwt = bearer.strip_prefix("bearer ").unwrap();
    let (jwt_header, claims) = testing::verify(jwt, &public_key, true).unwrap();
    assert_eq!(jwt_header, json!({"alg": "ES256", "kid": "KEY1234567"}));
    assert_eq!(claims["iss"], "TEAM123456");
    assert!((claims["iat"].as_i64().unwrap() - now()).abs() <= 5);
    assert_eq!(
        requests[1].headers["authorization"],
        bearer.as_str(),
        "the provider token is reused"
    );
    assert_eq!(
        first.body,
        json!({
            "aps": {"alert": {"title": "Alice · #general (Studio)", "body": "Hello @bob"}, "sound": "default", "thread-id": "chan00000001", "mutable-content": 1, "category": "caper.message"},
            "kind": "mention.user", "messageId": "message00000001", "spaceId": "space0000001", "channelId": "chan00000001",
            "sender": "Alice", "senderId": "alice0000001", "senderAvatarId": 317,
            "conversationTitle": "#general (Studio)", "recipientCount": 2,
        })
    );

    // The Mac app registers with its own bundle ID, which is its topic.
    for app_id in ["chat.caper.macos", "chat.caper.ios", ""] {
        assert_eq!(
            apns.send(APNS_TOKEN, app_id, &alert).await,
            Outcome::Delivered
        );
    }
    let topics: Vec<_> = mock
        .take()
        .iter()
        .map(|r| r.headers["apns-topic"].to_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        topics,
        ["chat.caper.macos", "chat.caper.ios", "chat.caper.ios"]
    );

    let direct = Alert::new(
        "direct.message",
        "message00000002",
        Conversation::Direct {
            id: "dm0000000001".into(),
        },
        "Alice",
        "alice0000001",
        None,
        "hi",
    );
    apns.send(APNS_TOKEN, "", &direct).await;
    let body = &mock.take()[0].body;
    assert_eq!(body["conversationId"], "dm0000000001");
    assert_eq!(body["aps"]["thread-id"], "dm0000000001");
    assert!(body.get("spaceId").is_none() && body.get("channelId").is_none());

    for (status, reason, retry_after, expected) in [
        (
            410,
            "Unregistered",
            None,
            Outcome::Revoke("apns 410 Unregistered".into()),
        ),
        (
            400,
            "BadDeviceToken",
            None,
            Outcome::Revoke("apns 400 BadDeviceToken".into()),
        ),
        (
            429,
            "TooManyRequests",
            Some(7),
            Outcome::Retry {
                error: "apns 429 TooManyRequests".into(),
                after: Some(Duration::from_secs(7)),
            },
        ),
        (
            503,
            "ServiceUnavailable",
            None,
            Outcome::Retry {
                error: "apns 503 ServiceUnavailable".into(),
                after: None,
            },
        ),
        (
            400,
            "PayloadTooLarge",
            None,
            Outcome::Abandon("apns 400 PayloadTooLarge".into()),
        ),
    ] {
        mock.reply(status, json!({"reason": reason}), retry_after);
        assert_eq!(apns.send(APNS_TOKEN, "", &alert).await, expected);
    }
    mock.take();
    // An expired provider token is replaced before the retry.
    mock.reply(403, json!({"reason": "ExpiredProviderToken"}), None);
    assert!(matches!(
        apns.send(APNS_TOKEN, "", &alert).await,
        Outcome::Retry { .. }
    ));
    assert_eq!(apns.send(APNS_TOKEN, "", &alert).await, Outcome::Delivered);
    let requests = mock.take();
    assert_eq!(requests[0].headers["authorization"], bearer.as_str());
    assert_ne!(requests[1].headers["authorization"], bearer.as_str());

    // Nothing listening: a network failure is retried.
    let gone = apns::Apns::new(
        "http://127.0.0.1:9",
        "chat.caper.ios",
        "TEAM123456",
        "KEY1234567",
        &p8,
    )
    .unwrap();
    assert!(
        matches!(gone.send(APNS_TOKEN, "", &alert).await, Outcome::Retry { error, .. } if error == "apns network")
    );
}

#[tokio::test]
async fn fcm_sends_data_messages_with_a_cached_oauth_token_and_classifies_replies() {
    let (base, mock) = mock().await;
    let (rsa, public_key) = testing::rsa();
    let fcm = fcm::Fcm::new(&base, &service_account(&base, &rsa.replace('\n', "\\n"))).unwrap();
    let alert = channel_alert(&"x".repeat(300));
    assert_eq!(fcm.send("fcm:token", &alert).await, Outcome::Delivered);
    assert_eq!(fcm.send("fcm:token", &alert).await, Outcome::Delivered);
    let assertions = mock.assertions.lock().unwrap().clone();
    assert_eq!(assertions.len(), 1, "the access token is cached");
    let (header, claims) = testing::verify(&assertions[0], &public_key, false).unwrap();
    assert_eq!(
        header,
        json!({"alg": "RS256", "typ": "JWT", "kid": "key-1"})
    );
    assert_eq!(
        claims["iss"],
        "caper-push@caper-test.iam.gserviceaccount.com"
    );
    assert_eq!(
        claims["scope"],
        "https://www.googleapis.com/auth/firebase.messaging"
    );
    assert_eq!(claims["aud"], format!("{base}/token"));
    assert_eq!(
        claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap(),
        3600
    );
    let requests = mock.take();
    assert_eq!(requests[0].path, "/v1/projects/caper-test/messages:send");
    assert_eq!(requests[0].headers["authorization"], "Bearer access-1");
    assert_eq!(
        requests[0].body,
        json!({"message": {
            "token": "fcm:token",
            "data": {
                "kind": "mention.user", "messageId": "message00000001",
                "title": "Alice · #general (Studio)", "body": format!("{}…", "x".repeat(179)),
                "sender": "Alice", "senderId": "alice0000001", "senderAvatarId": "317",
                "spaceId": "space0000001", "channelId": "chan00000001", "conversationTitle": "#general (Studio)",
            },
            "android": {"priority": "HIGH", "ttl": "86400s", "collapse_key": "chan00000001"},
        }})
    );
    let direct = Alert::new(
        "direct.message",
        "message00000002",
        Conversation::Direct {
            id: "dm0000000001".into(),
        },
        "Alice",
        "alice0000001",
        None,
        "hi",
    );
    fcm.send("fcm:token", &direct).await;
    let data = mock.take()[0].body["message"]["data"].clone();
    assert_eq!(data["conversationId"], "dm0000000001");
    assert!(data.get("conversationTitle").is_none() && data.get("spaceId").is_none());

    let error = |status: u16, code: &str, field: Option<&str>| {
        let mut details = vec![
            json!({"@type": "type.googleapis.com/google.firebase.fcm.v1.FcmError", "errorCode": code}),
        ];
        if let Some(field) = field {
            details.push(json!({"@type": "type.googleapis.com/google.rpc.BadRequest", "fieldViolations": [{"field": field}]}));
        }
        json!({"error": {"code": status, "status": code, "details": details}})
    };
    for (status, body, retry_after, expected) in [
        (
            404,
            error(404, "UNREGISTERED", None),
            None,
            Outcome::Revoke("fcm 404 UNREGISTERED".into()),
        ),
        (
            400,
            error(400, "INVALID_ARGUMENT", Some("message.token")),
            None,
            Outcome::Revoke("fcm 400 INVALID_ARGUMENT".into()),
        ),
        (
            400,
            error(400, "INVALID_ARGUMENT", Some("message.android.ttl")),
            None,
            Outcome::Abandon("fcm 400 INVALID_ARGUMENT".into()),
        ),
        (
            429,
            error(429, "QUOTA_EXCEEDED", None),
            Some(30),
            Outcome::Retry {
                error: "fcm 429 QUOTA_EXCEEDED".into(),
                after: Some(Duration::from_secs(30)),
            },
        ),
        (
            503,
            error(503, "UNAVAILABLE", None),
            None,
            Outcome::Retry {
                error: "fcm 503 UNAVAILABLE".into(),
                after: None,
            },
        ),
    ] {
        mock.reply(status, body, retry_after);
        assert_eq!(fcm.send("fcm:token", &alert).await, expected);
    }
    // A rejected access token is refreshed for the retry.
    mock.reply(401, json!({"error": {"status": "UNAUTHENTICATED"}}), None);
    assert!(matches!(
        fcm.send("fcm:token", &alert).await,
        Outcome::Retry { .. }
    ));
    assert_eq!(fcm.send("fcm:token", &alert).await, Outcome::Delivered);
    assert_eq!(mock.assertions.lock().unwrap().len(), 2);
    assert_eq!(
        mock.take().last().unwrap().headers["authorization"],
        "Bearer access-2"
    );
}

// ---- Database and broker integration ----------------------------------------

struct Person {
    id: i64,
    external_id: String,
    token: String,
    hash: Vec<u8>,
    chat: String,
}

struct Harness {
    app: Router,
    workers: Workers,
    presence: Presence,
    apns: Arc<Mock>,
    fcm: Arc<Mock>,
}

async fn harness(pool: &PgPool) -> Harness {
    let (apns_base, apns_mock) = mock().await;
    let (fcm_base, fcm_mock) = mock().await;
    let (p8, _) = testing::p8();
    let (rsa, _) = testing::rsa();
    let push = Push::with_providers(Providers {
        apns: Some(
            apns::Apns::new(
                &apns_base,
                "chat.caper.ios",
                "TEAM123456",
                "KEY1234567",
                &p8,
            )
            .unwrap(),
        ),
        apns_sandbox: None,
        fcm: Some(fcm::Fcm::new(&fcm_base, &service_account(&fcm_base, &rsa)).unwrap()),
        web_push: None,
    });
    let broker = redis::Client::open(std::env::var("CHAT_TEST_VALKEY_URL").unwrap()).unwrap();
    let mut config = Config::test(false);
    config.auth_fixture = false;
    let mut state =
        AppState::with_database(config, Arc::new(Cloudflare::new()), Some(pool.clone()));
    state.chat = Some(Chat::new(pool.clone(), broker.clone()));
    state.push = push.clone();
    Harness {
        app: crate::app(state),
        workers: Workers::new(
            pool.clone(),
            push,
            Some(broker.clone()),
            Duration::from_secs(600),
        ),
        presence: Presence::new(&broker, Duration::from_secs(600))
            .await
            .unwrap(),
        apns: apns_mock,
        fcm: fcm_mock,
    }
}

async fn person(pool: &PgPool, name: &str) -> Person {
    let external_id = random_id(12);
    let mut display = name.to_owned();
    display[..1].make_ascii_uppercase();
    let id: i64 = sqlx::query_scalar("INSERT INTO public.users (external_id,username,display_name) VALUES ($1,$2,$3) RETURNING id")
        .bind(&external_id).bind(name).bind(&display).fetch_one(pool).await.unwrap();
    let (token, hash) = session(pool, id).await;
    let chat = format!("chat-{name}-{}", Uuid::new_v4());
    sqlx::query("INSERT INTO public.chat_sessions (external_id,token_hash,user_id,account_session_hash,name) VALUES ($1,$2,$3,$4,$5)")
        .bind(random_id(12)).bind(Sha256::digest(chat.as_bytes()).to_vec()).bind(id).bind(&hash).bind(&display)
        .execute(pool).await.unwrap();
    Person {
        id,
        external_id,
        token,
        hash,
        chat,
    }
}

/// Another sign-in for the same account, as a second device would have.
async fn session(pool: &PgPool, user: i64) -> (String, Vec<u8>) {
    let token = format!("account-{}", Uuid::new_v4());
    let hash = Sha256::digest(token.as_bytes()).to_vec();
    sqlx::query("INSERT INTO public.account_sessions (token_hash,user_id,expires_at) VALUES ($1,$2,now()+interval '1 day')")
        .bind(&hash).bind(user).execute(pool).await.unwrap();
    (token, hash)
}

async fn space(pool: &PgPool, owner: &Person, members: &[&Person]) -> (i64, String) {
    let external = random_id(12);
    let id: i64 = sqlx::query_scalar("INSERT INTO public.spaces (external_id,name,owner_id) VALUES ($1,'Studio',$2) RETURNING id")
        .bind(&external).bind(owner.id).fetch_one(pool).await.unwrap();
    for member in std::iter::once(&owner).chain(members) {
        sqlx::query("INSERT INTO public.space_members (space_id,user_id) VALUES ($1,$2)")
            .bind(id)
            .bind(member.id)
            .execute(pool)
            .await
            .unwrap();
    }
    (id, external)
}

async fn channel(
    pool: &PgPool,
    space: i64,
    name: &str,
    private: bool,
    joined: &[&Person],
) -> String {
    let external = random_id(12);
    let id: i64 = sqlx::query_scalar("INSERT INTO public.channels (external_id,space_id,name,private) VALUES ($1,$2,$3,$4) RETURNING id")
        .bind(&external).bind(space).bind(name).bind(private).fetch_one(pool).await.unwrap();
    for person in joined {
        sqlx::query("INSERT INTO public.channel_joins (channel_id,user_id) VALUES ($1,$2)")
            .bind(id)
            .bind(person.id)
            .execute(pool)
            .await
            .unwrap();
    }
    external
}

async fn call(
    app: &Router,
    method: &str,
    path: &str,
    account: Option<&str>,
    chat: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json");
    if let Some(account) = account {
        request = request.header("authorization", format!("Bearer {account}"));
    }
    if let Some(chat) = chat {
        request = request.header("x-caper-chat-token", chat);
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

async fn send(
    h: &Harness,
    author: &Person,
    channel: &str,
    text: &str,
    root: Option<&str>,
) -> String {
    let mut body = json!({"clientMessageId": Uuid::new_v4(), "text": text});
    if let Some(root) = root {
        body["threadRootId"] = json!(root);
    }
    let (status, message) = call(
        &h.app,
        "POST",
        &format!("/api/chat/channels/{channel}/messages"),
        None,
        Some(&author.chat),
        body,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{message}");
    message["id"].as_str().unwrap().to_owned()
}

async fn direct(h: &Harness, from: &Person, username: &str) -> String {
    let (status, conversation) = call(
        &h.app,
        "POST",
        "/api/dms",
        Some(&from.token),
        None,
        json!({"username": username}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{conversation}");
    let id = conversation["id"].as_str().unwrap().to_owned();
    // Every new DM is a request. People who share a space here stand for
    // people who already talk, so the recipient has accepted it.
    sqlx::query(
        "UPDATE public.direct_conversations d SET accepted_at=now() FROM public.channels c
         WHERE c.id=d.channel_id AND c.external_id=$1 AND d.accepted_at IS NULL
           AND EXISTS(SELECT 1 FROM public.space_members a JOIN public.space_members b ON b.space_id=a.space_id
                      WHERE a.user_id=d.low_user_id AND b.user_id=d.high_user_id
                        AND a.deleted_at IS NULL AND b.deleted_at IS NULL)",
    )
    .bind(&id)
    .execute(&h.workers.pool)
    .await
    .unwrap();
    id
}

async fn expand(h: &Harness) {
    while expansion::expand_pending(&h.workers).await.unwrap() {}
}

async fn deliver(h: &Harness) {
    while delivery::deliver_pending(&h.workers).await.unwrap() {}
}

/// `(username, kind)` of everyone notified about a message.
async fn notified(pool: &PgPool, message: &str) -> Vec<(String, String)> {
    sqlx::query_as(
        "SELECT u.username, n.kind FROM public.notifications n JOIN public.users u ON u.id=n.user_id
         JOIN public.messages m ON m.id=n.message_id WHERE m.external_id=$1 ORDER BY u.username",
    )
    .bind(message)
    .fetch_all(pool)
    .await
    .unwrap()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect()
}

async fn register(h: &Harness, person: &Person, token: &str, platform: &str, device: &str) {
    let (status, body) = call(
        &h.app,
        "POST",
        "/api/push/devices",
        Some(token),
        None,
        json!({"platform": platform, "token": device}),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "{} {body}",
        person.external_id
    );
}

/// Marks a gateway connection on the given session as in use right now.
async fn active(h: &Harness, person: &Person, session_hash: &[u8]) -> String {
    let connection = presence::connection_id(Some(session_hash));
    h.presence
        .renew(&person.external_id, &connection, 0)
        .await
        .unwrap();
    connection
}

async fn clear_presence(person: &Person) {
    let broker = redis::Client::open(std::env::var("CHAT_TEST_VALKEY_URL").unwrap()).unwrap();
    let mut connection = broker.get_multiplexed_async_connection().await.unwrap();
    redis::cmd("DEL")
        .arg(format!(
            "caper:presence:v1:{{{}}}:sessions",
            person.external_id
        ))
        .query_async::<()>(&mut connection)
        .await
        .unwrap();
}

async fn post_device(app: &Router, token: &str, body: Value) -> (StatusCode, Value) {
    call(app, "POST", "/api/push/devices", Some(token), None, body).await
}

async fn get_settings(app: &Router, token: &str) -> (StatusCode, Value) {
    call(
        app,
        "GET",
        "/api/notifications/settings",
        Some(token),
        None,
        Value::Null,
    )
    .await
}

async fn put_json(app: &Router, path: &str, token: &str, body: Value) -> (StatusCode, Value) {
    call(app, "PUT", path, Some(token), None, body).await
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn device_settings_and_override_routes_validate_and_logout_revokes(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let carol = person(&pool, "carol").await;
    let (space_id, space_external) = space(&pool, &alice, &[&bob]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob]).await;
    let secret = channel(&pool, space_id, "secret", true, &[&alice]).await;
    let (other_space, _) = space(&pool, &carol, &[&alice]).await;
    let elsewhere = channel(&pool, other_space, "elsewhere", false, &[&carol]).await;
    let app = &h.app;

    assert_eq!(
        call(app, "GET", "/api/push/config", None, None, Value::Null)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(
            app,
            "GET",
            "/api/push/config",
            Some(&alice.token),
            None,
            Value::Null
        )
        .await,
        (StatusCode::OK, json!({"platforms": ["apns", "fcm"]}))
    );
    let devices = |user: i64| {
        let pool = pool.clone();
        async move {
            sqlx::query_as::<_, (String, String, String, Option<String>)>(
                "SELECT transport,address,app_id,revoked_reason FROM public.notification_devices WHERE user_id=$1 ORDER BY id",
            )
            .bind(user)
            .fetch_all(&pool)
            .await
            .unwrap()
        }
    };
    assert_eq!(
        post_device(
            app,
            &alice.token,
            json!({"platform": "apnsSandbox", "token": APNS_TOKEN})
        )
        .await,
        (
            StatusCode::BAD_REQUEST,
            json!({"error": "push platform unavailable"})
        )
    );
    assert_eq!(
        post_device(
            app,
            &alice.token,
            json!({"platform": "apns", "token": "abc"})
        )
        .await,
        (
            StatusCode::BAD_REQUEST,
            json!({"error": "invalid push token"})
        )
    );
    assert_eq!(
        call(
            app,
            "POST",
            "/api/push/devices",
            None,
            None,
            json!({"platform": "fcm", "token": "t"})
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    for _ in 0..2 {
        assert_eq!(post_device(app, &alice.token, json!({"platform": "apns", "token": APNS_TOKEN.to_uppercase(), "appId": "chat.caper.ios"})).await.0, StatusCode::NO_CONTENT);
    }
    assert_eq!(
        devices(alice.id).await,
        vec![(
            "apns".into(),
            APNS_TOKEN.into(),
            "chat.caper.ios".into(),
            None
        )],
        "re-registering is idempotent"
    );
    // Bob registering the same address takes it over.
    assert_eq!(
        post_device(
            app,
            &bob.token,
            json!({"platform": "apns", "token": APNS_TOKEN})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(devices(alice.id).await[0].3.as_deref(), Some("replaced"));
    // A new token for the same session replaces the previous registration.
    post_device(
        app,
        &alice.token,
        json!({"platform": "fcm", "token": "fcm:alice-1"}),
    )
    .await;
    post_device(
        app,
        &alice.token,
        json!({"platform": "fcm", "token": "fcm:alice-2"}),
    )
    .await;
    let rows = devices(alice.id).await;
    assert_eq!(
        rows.iter()
            .map(|row| (row.1.as_str(), row.3.as_deref()))
            .collect::<Vec<_>>(),
        [
            (APNS_TOKEN, Some("replaced")),
            ("fcm:alice-1", Some("replaced")),
            ("fcm:alice-2", None)
        ]
    );
    // A second sign-in keeps its own registration.
    let (alice_phone, _) = session(&pool, alice.id).await;
    post_device(
        app,
        &alice_phone,
        json!({"platform": "fcm", "token": "fcm:alice-phone"}),
    )
    .await;
    // DELETE revokes only the caller's own device, idempotently, even for a platform no longer advertised.
    assert_eq!(
        call(
            app,
            "DELETE",
            "/api/push/devices",
            Some(&carol.token),
            None,
            json!({"platform": "apns", "token": APNS_TOKEN})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(devices(bob.id).await[0].3, None);
    for _ in 0..2 {
        assert_eq!(
            call(
                app,
                "DELETE",
                "/api/push/devices",
                Some(&alice.token),
                None,
                json!({"platform": "fcm", "token": "fcm:alice-2"})
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
    }
    assert_eq!(devices(alice.id).await[2].3.as_deref(), Some("deleted"));
    assert_eq!(
        call(
            app,
            "DELETE",
            "/api/push/devices",
            Some(&alice.token),
            None,
            json!({"platform": "apnsSandbox", "token": APNS_TOKEN})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );

    // Account settings.
    assert_eq!(
        get_settings(app, &alice.token).await,
        (
            StatusCode::OK,
            json!({"level": "all", "mobile": "whenInactive", "voiceStarted": true, "pausedUntil": null, "presence": "online", "overrides": []})
        )
    );
    for (body, error) in [
        (
            json!({"level": null}),
            "level must be all, mentions or nothing",
        ),
        (
            json!({"mobile": "never"}),
            "mobile must be always or whenInactive",
        ),
        (
            json!({"level": "all", "other": 1}),
            "invalid notification settings",
        ),
    ] {
        assert_eq!(
            put_json(app, "/api/notifications/settings", &alice.token, body).await,
            (StatusCode::BAD_REQUEST, json!({"error": error}))
        );
    }
    assert_eq!(
        put_json(
            app,
            "/api/notifications/settings",
            &alice.token,
            json!({"level": "mentions"})
        )
        .await
        .1,
        json!({"level": "mentions", "mobile": "whenInactive", "voiceStarted": true, "pausedUntil": null, "presence": "online", "overrides": []})
    );
    assert_eq!(
        put_json(
            app,
            "/api/notifications/settings",
            &alice.token,
            json!({"mobile": "always"})
        )
        .await
        .1,
        json!({"level": "mentions", "mobile": "always", "voiceStarted": true, "pausedUntil": null, "presence": "online", "overrides": []})
    );

    // Do Not Disturb: forever, a time (whole seconds, UTC), then off again,
    // leaving the other account settings alone.
    let token = alice.token.as_str();
    let pause = |body: Value| async move {
        put_json(app, "/api/notifications/settings", token, body).await
    };
    for until in [
        json!("soon"),
        json!(true),
        json!(now() - 1),
        json!(
            chrono::DateTime::from_timestamp(now() - 60, 0)
                .unwrap()
                .to_rfc3339()
        ),
        json!(
            chrono::DateTime::from_timestamp(now() + 367 * 86400, 0)
                .unwrap()
                .to_rfc3339()
        ),
    ] {
        assert_eq!(
            pause(json!({"pausedUntil": until})).await,
            (
                StatusCode::BAD_REQUEST,
                json!({"error": "pausedUntil must be forever or a time within the next year"})
            )
        );
    }
    let mut feed = redis::Client::open(std::env::var("CHAT_TEST_VALKEY_URL").unwrap())
        .unwrap()
        .get_async_pubsub()
        .await
        .unwrap();
    feed.subscribe(crate::chat::PROFILE_TOPIC).await.unwrap();
    assert_eq!(
        pause(json!({"pausedUntil": "forever"})).await.1["pausedUntil"],
        "forever"
    );
    // Alice's other sessions hear about it, without the overrides.
    let published: Value = loop {
        let message = tokio::time::timeout(Duration::from_secs(5), feed.on_message().next())
            .await
            .unwrap()
            .unwrap();
        let update: Value =
            serde_json::from_str(&message.get_payload::<String>().unwrap()).unwrap();
        // Other tests share the channel.
        if update["event"]["type"] == "notifications.updated"
            && update["audience"] == json!([alice.id])
        {
            break update;
        }
    };
    assert_eq!(
        published,
        json!({"audience": [alice.id], "event": {"type": "notifications.updated", "settings":
            {"level": "mentions", "mobile": "always", "voiceStarted": true, "pausedUntil": "forever", "presence": "online"}}})
    );
    drop(feed);
    let paused_until = chrono::DateTime::from_timestamp(now() + 1800, 0).unwrap();
    assert_eq!(
        pause(json!({"pausedUntil": paused_until.with_timezone(&chrono::FixedOffset::west_opt(5 * 3600).unwrap()).to_rfc3339()}))
            .await
            .1,
        json!({"level": "mentions", "mobile": "always", "voiceStarted": true,
               "pausedUntil": paused_until.to_rfc3339_opts(chrono::SecondsFormat::Secs, true), "presence": "online", "overrides": []})
    );
    assert_eq!(
        get_settings(app, &alice.token).await.1["pausedUntil"],
        paused_until.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    );
    // Other changes keep the pause.
    assert_eq!(
        pause(json!({"level": "mentions"})).await.1["pausedUntil"],
        paused_until.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    );
    // An elapsed pause reads as off.
    sqlx::query("UPDATE public.notification_settings SET paused_until=now()-interval '1 second' WHERE user_id=$1")
        .bind(alice.id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        get_settings(app, &alice.token).await.1["pausedUntil"],
        Value::Null
    );
    pause(json!({"pausedUntil": "forever"})).await;
    assert_eq!(
        pause(json!({"pausedUntil": null})).await.1["pausedUntil"],
        Value::Null
    );

    // The status menu: one save picks a status and ends Do Not Disturb.
    assert_eq!(
        pause(json!({"presence": "away"})).await,
        (
            StatusCode::BAD_REQUEST,
            json!({"error": "presence must be online, idle or invisible"})
        )
    );
    pause(json!({"pausedUntil": "forever"})).await;
    let chosen = pause(json!({"presence": "invisible", "pausedUntil": null}))
        .await
        .1;
    assert_eq!(
        (&chosen["presence"], &chosen["pausedUntil"]),
        (&json!("invisible"), &Value::Null)
    );
    assert_eq!(
        pause(json!({"level": "mentions"})).await.1["presence"],
        "invisible",
        "other changes keep the status"
    );
    assert_eq!(
        pause(json!({"presence": "online"})).await.1["presence"],
        "online"
    );

    // Overrides.
    let space_path = format!("/api/spaces/{space_external}/notifications");
    let channel_path =
        |channel: &str| format!("/api/spaces/{space_external}/channels/{channel}/notifications");
    let soon = chrono::DateTime::from_timestamp(now() + 3600, 0).unwrap();
    let soon_text = soon.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    assert_eq!(
        put_json(app, &space_path, &alice.token, json!({"level": "mentions"})).await,
        (
            StatusCode::OK,
            json!({"spaceId": space_external, "level": "mentions", "mutedUntil": null, "voiceStarted": null, "hideMutedChannels": null})
        )
    );
    assert_eq!(
        put_json(
            app,
            &space_path,
            &alice.token,
            json!({"mutedUntil": soon.to_rfc3339()})
        )
        .await
        .1,
        json!({"spaceId": space_external, "level": "mentions", "mutedUntil": soon_text, "voiceStarted": null, "hideMutedChannels": null})
    );
    // Hide muted channels is space-only, and null resets it.
    assert_eq!(
        put_json(
            app,
            &space_path,
            &alice.token,
            json!({"hideMutedChannels": true})
        )
        .await
        .1["hideMutedChannels"],
        json!(true)
    );
    assert_eq!(
        put_json(
            app,
            &space_path,
            &alice.token,
            json!({"hideMutedChannels": "yes"})
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        put_json(
            app,
            &channel_path(&general),
            &alice.token,
            json!({"hideMutedChannels": true})
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        put_json(
            app,
            &space_path,
            &alice.token,
            json!({"hideMutedChannels": null})
        )
        .await
        .1["hideMutedChannels"],
        Value::Null
    );
    assert_eq!(
        put_json(app, &space_path, &alice.token, json!({"level": "loud"})).await,
        (
            StatusCode::BAD_REQUEST,
            json!({"error": "level must be all, mentions, nothing or null"})
        )
    );
    assert_eq!(
        put_json(
            app,
            &space_path,
            &alice.token,
            json!({"mutedUntil": "2020-01-01T00:00:00Z"})
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        put_json(app, &space_path, &carol.token, json!({})).await,
        (StatusCode::NOT_FOUND, json!({"error": "space not found"}))
    );
    assert_eq!(
        put_json(
            app,
            &channel_path(&general),
            &bob.token,
            json!({"mutedUntil": "forever"})
        )
        .await
        .1,
        json!({"spaceId": space_external, "channelId": general, "level": null, "mutedUntil": "forever"})
    );
    assert_eq!(
        put_json(
            app,
            &channel_path(&secret),
            &bob.token,
            json!({"level": "all"})
        )
        .await,
        (StatusCode::NOT_FOUND, json!({"error": "channel not found"})),
        "no grant"
    );
    assert_eq!(
        put_json(
            app,
            &channel_path(&secret),
            &alice.token,
            json!({"level": "all"})
        )
        .await
        .0,
        StatusCode::OK,
        "the owner can read it"
    );
    assert_eq!(
        put_json(app, &channel_path(&elsewhere), &alice.token, json!({}))
            .await
            .0,
        StatusCode::NOT_FOUND,
        "a channel of another space"
    );
    let conversation = direct(&h, &alice, "bob").await;
    let dm_path = format!("/api/dms/{conversation}/notifications");
    assert_eq!(
        put_json(app, &dm_path, &alice.token, json!({"level": "mentions"})).await,
        (
            StatusCode::BAD_REQUEST,
            json!({"error": "level must be nothing or null"})
        )
    );
    assert_eq!(
        put_json(app, &dm_path, &carol.token, json!({})).await,
        (
            StatusCode::NOT_FOUND,
            json!({"error": "conversation not found"})
        )
    );
    assert_eq!(
        put_json(
            app,
            &format!("/api/dms/{general}/notifications"),
            &alice.token,
            json!({})
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        put_json(
            app,
            &dm_path,
            &alice.token,
            json!({"level": "nothing", "mutedUntil": "forever"})
        )
        .await
        .1,
        json!({"conversationId": conversation, "level": "nothing", "mutedUntil": "forever"})
    );
    assert_eq!(
        get_settings(app, &alice.token).await.1["overrides"],
        json!([
            {"spaceId": space_external, "level": "mentions", "mutedUntil": soon_text, "voiceStarted": null, "hideMutedChannels": null},
            {"spaceId": space_external, "channelId": secret, "level": "all", "mutedUntil": null},
            {"conversationId": conversation, "level": "nothing", "mutedUntil": "forever"},
        ])
    );
    // Null resets; an override with nothing left, or an expired mute, is omitted.
    assert_eq!(
        put_json(
            app,
            &dm_path,
            &alice.token,
            json!({"level": null, "mutedUntil": null})
        )
        .await
        .1,
        json!({"conversationId": conversation, "level": null, "mutedUntil": null})
    );
    sqlx::query("UPDATE public.notification_overrides SET muted_until=now()-interval '1 minute' WHERE user_id=$1 AND channel_id IS NOT NULL")
        .bind(bob.id).execute(&pool).await.unwrap();
    assert_eq!(
        get_settings(app, &bob.token).await.1["overrides"],
        json!([])
    );
    // Scopes the account can no longer read are omitted.
    sqlx::query(
        "UPDATE public.space_members SET deleted_at=now() WHERE user_id=$1 AND space_id=$2",
    )
    .bind(alice.id)
    .bind(space_id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        get_settings(app, &alice.token).await.1["overrides"],
        json!([])
    );

    // Logout revokes the session's registrations, and only that session's.
    assert_eq!(
        call(
            app,
            "POST",
            "/api/auth/logout",
            Some(&alice_phone),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    let rows = devices(alice.id).await;
    assert_eq!(rows.last().unwrap().3.as_deref(), Some("logout"));
    assert_eq!(
        call(
            app,
            "POST",
            "/api/auth/logout",
            Some(&bob.token),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(devices(bob.id).await[0].3.as_deref(), Some("logout"));
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn sends_and_forwards_enqueue_in_their_transaction_and_edits_do_not(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let (space_id, _) = space(&pool, &alice, &[&bob]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob]).await;
    let jobs = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT m.external_id FROM public.notification_jobs j JOIN public.messages m ON m.id=j.message_id ORDER BY j.id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let first = send(&h, &alice, &general, "hello", None).await;
    let reply = send(&h, &bob, &general, "in a thread", Some(&first)).await;
    assert_eq!(jobs().await, [first.clone(), reply.clone()]);
    let (status, _) = call(
        &h.app,
        "PUT",
        &format!("/api/chat/channels/{general}/messages/{first}"),
        None,
        Some(&alice.chat),
        json!({"text": "hello again", "expectedRevision": 1}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, forward) = call(&h.app, "POST", &format!("/api/chat/channels/{general}/forwards"), None, Some(&bob.chat), json!({"sourceChannelId": general, "sourceMessageId": first, "clientMessageId": Uuid::new_v4()})).await;
    assert_eq!(status, StatusCode::OK, "{forward}");
    assert_eq!(
        jobs().await,
        [
            first.clone(),
            reply,
            forward["id"].as_str().unwrap().to_owned()
        ],
        "edits never enqueue"
    );
    // A send that fails after the message insert leaves neither message nor job.
    sqlx::query("ALTER TABLE public.channel_events ADD CONSTRAINT reject_push CHECK (seq < 5)")
        .execute(&pool)
        .await
        .unwrap();
    let (status, _) = call(
        &h.app,
        "POST",
        &format!("/api/chat/channels/{general}/messages"),
        None,
        Some(&alice.chat),
        json!({"clientMessageId": Uuid::new_v4(), "text": "rolled back"}),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(jobs().await.len(), 3);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM public.messages")
            .fetch_one(&pool)
            .await
            .unwrap(),
        3
    );
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn forward_notes_show_mentions_without_notifying_them(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let carol = person(&pool, "carol").await;
    let (space_id, _) = space(&pool, &alice, &[&bob, &carol]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob, &carol]).await;
    // Only a mention can reach carol.
    let (status, _) = call(
        &h.app,
        "PUT",
        "/api/notifications/settings",
        Some(&carol.token),
        None,
        json!({"level": "mentions"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let first = send(&h, &alice, &general, "hello", None).await;
    let (status, forward) = call(
        &h.app,
        "POST",
        &format!("/api/chat/channels/{general}/forwards"),
        None,
        Some(&bob.chat),
        json!({"sourceChannelId": general, "sourceMessageId": first,
               "clientMessageId": Uuid::new_v4(), "text": "look @carol @everyone"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{forward}");
    // The note's mentions are resolved, so clients highlight them and open cards.
    assert_eq!(
        forward["content"]["mentions"],
        json!([
            {"type":"user","id":carol.external_id,"username":"carol"},
            {"type":"everyone"},
        ])
    );
    let message = send(&h, &bob, &general, "look @carol", None).await;
    expand(&h).await;
    let forwarded = notified(&pool, forward["id"].as_str().unwrap()).await;
    assert!(
        !forwarded.iter().any(|(user, _)| user == "carol"),
        "a forward's note never notifies its mentions: {forwarded:?}"
    );
    // The forward itself still notifies like a message, and the same text in
    // a message mentions her.
    assert!(forwarded.iter().any(|(user, _)| user == "alice"));
    assert_eq!(
        notified(&pool, &message).await,
        pairs(&[("alice", "channel.message"), ("carol", "mention.user")])
    );
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn recipients_follow_requests_blocks_mutes_levels_mentions_and_threads(pool: PgPool) {
    let h = harness(&pool).await;
    let names = [
        "alice", "bob", "carol", "dave", "erin", "grace", "ivan", "frank", "judy", "kate",
    ];
    let mut people = Vec::new();
    for name in names {
        people.push(person(&pool, name).await);
    }
    let [
        alice,
        bob,
        carol,
        dave,
        erin,
        grace,
        ivan,
        _frank,
        judy,
        kate,
    ] = &people[..]
    else {
        unreachable!()
    };
    let (space_id, _) = space(
        &pool,
        alice,
        &[bob, carol, dave, erin, grace, ivan, judy, kate],
    )
    .await;
    // ivan can read #general but never joined it: only direct @mentions reach him.
    let general = channel(
        &pool,
        space_id,
        "general",
        false,
        &[alice, bob, carol, dave, erin, grace, judy, kate],
    )
    .await;
    let secret = channel(&pool, space_id, "secret", true, &[alice, bob]).await;
    sqlx::query("INSERT INTO public.channel_members (channel_id,user_id) SELECT id,$2 FROM public.channels WHERE external_id=$1")
        .bind(&secret).bind(bob.id).execute(&pool).await.unwrap();
    let settings = |token: &str, path: String, body: Value| {
        let app = h.app.clone();
        let token = token.to_owned();
        async move {
            let (status, value) = call(&app, "PUT", &path, Some(&token), None, body).await;
            assert_eq!(status, StatusCode::OK, "{value}");
        }
    };
    let space_external: String =
        sqlx::query_scalar("SELECT external_id FROM public.spaces WHERE id=$1")
            .bind(space_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    // carol: only @mentions. dave: space muted. erin: #general off. grace blocked
    // alice, and judy does too before the jobs expand. kate: notifications off.
    settings(
        &carol.token,
        "/api/notifications/settings".into(),
        json!({"level": "mentions"}),
    )
    .await;
    settings(
        &dave.token,
        format!("/api/spaces/{space_external}/notifications"),
        json!({"mutedUntil": "forever"}),
    )
    .await;
    settings(
        &erin.token,
        format!("/api/spaces/{space_external}/channels/{general}/notifications"),
        json!({"level": "nothing"}),
    )
    .await;
    settings(
        &kate.token,
        "/api/notifications/settings".into(),
        json!({"level": "nothing"}),
    )
    .await;
    call(
        &h.app,
        "PUT",
        &format!("/api/blocks/{}", alice.external_id),
        Some(&grace.token),
        None,
        Value::Null,
    )
    .await;

    let plain = send(&h, alice, &general, "hello", None).await;
    let named = send(
        &h,
        alice,
        &general,
        "@carol @dave @erin @kate @frank @ivan look",
        None,
    )
    .await;
    let everyone = send(&h, alice, &general, "@everyone standup", None).await;
    let thread = send(&h, alice, &general, "@bob thanks", Some(&plain)).await;
    let private = send(&h, alice, &secret, "just us", None).await;
    let rest = send(&h, alice, &general, "carol unmuted", None).await;
    let channel_message = |name: &'static str| (name, "channel.message");
    // A muted DM, a request, a later block, personal notes and an account that is off.
    let with_carol = direct(&h, alice, "carol").await;
    let with_ivan = direct(&h, alice, "ivan").await;
    settings(
        &ivan.token,
        format!("/api/dms/{with_ivan}/notifications"),
        json!({"mutedUntil": "forever"}),
    )
    .await;
    let with_frank = direct(&h, alice, "frank").await;
    let with_judy = direct(&h, alice, "judy").await;
    let notes = direct(&h, alice, "alice").await;
    let with_kate = direct(&h, alice, "kate").await;
    let to_carol = send(&h, alice, &with_carol, "hi carol", None).await;
    let to_ivan = send(&h, alice, &with_ivan, "hi ivan", None).await;
    let to_frank = send(&h, alice, &with_frank, "hi stranger", None).await;
    let to_judy = send(&h, alice, &with_judy, "hi judy", None).await;
    let note = send(&h, alice, &notes, "remember", None).await;
    let to_kate = send(&h, alice, &with_kate, "hi kate", None).await;
    call(
        &h.app,
        "PUT",
        &format!("/api/blocks/{}", alice.external_id),
        Some(&judy.token),
        None,
        Value::Null,
    )
    .await;
    expand(&h).await;

    assert_eq!(
        notified(&pool, &plain).await,
        pairs(&[channel_message("bob")]),
        "ivan hasn't joined #general"
    );
    assert_eq!(
        notified(&pool, &named).await,
        pairs(&[
            channel_message("bob"),
            ("carol", "mention.user"),
            ("dave", "mention.user"),
            ("ivan", "mention.user")
        ]),
        "a direct @mention ignores dave's mute and reaches ivan without a join; erin's #general is off; kate is off; frank is not a reader"
    );
    assert_eq!(
        notified(&pool, &everyone).await,
        pairs(&[("bob", "mention.everyone"), ("carol", "mention.everyone")])
    );
    assert_eq!(
        notified(&pool, &thread).await,
        pairs(&[("bob", "mention.user")]),
        "thread replies notify only the people they mention"
    );
    assert_eq!(
        notified(&pool, &private).await,
        pairs(&[channel_message("bob")])
    );
    assert_eq!(notified(&pool, &rest).await.len(), 1);
    assert_eq!(
        notified(&pool, &to_carol).await,
        pairs(&[("carol", "direct.message")]),
        "DMs notify under mentions"
    );
    for message in [&to_ivan, &to_frank, &to_judy, &note, &to_kate] {
        assert_eq!(notified(&pool, message).await, vec![], "{message}");
    }

    // @here reaches joined readers who are online; for others it is a channel message.
    active(&h, bob, &bob.hash).await;
    active(&h, carol, &carol.hash).await;
    let here = send(&h, alice, &general, "@here quick one", None).await;
    expand(&h).await;
    assert_eq!(
        notified(&pool, &here).await,
        pairs(&[("bob", "mention.everyone"), ("carol", "mention.everyone")]),
    );
    clear_presence(carol).await;
    let here_again = send(&h, alice, &general, "@here again", None).await;
    expand(&h).await;
    assert_eq!(
        notified(&pool, &here_again).await,
        pairs(&[("bob", "mention.everyone")]),
        "offline carol only wants mentions"
    );
    clear_presence(bob).await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM public.notification_jobs WHERE expanded_at IS NULL"
        )
        .fetch_one(&pool)
        .await
        .unwrap(),
        0
    );
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn phone_push_waits_while_active_elsewhere_and_rechecks_at_send_time(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let (phone, phone_hash) = session(&pool, bob.id).await;
    register(&h, &bob, &phone, "apns", APNS_TOKEN).await;
    // Sharing a space makes the DM accepted rather than a message request.
    space(&pool, &alice, &[&bob]).await;
    let conversation = direct(&h, &alice, "bob").await;
    let deliveries = |message: String| {
        let pool = pool.clone();
        async move {
            sqlx::query_as::<_, (bool, bool, Option<String>, bool)>(
                "SELECT d.held, d.available_at > now() + interval '50 seconds', d.last_error, d.delivered_at IS NOT NULL
                 FROM public.notification_deliveries d JOIN public.notifications n ON n.id=d.notification_id
                 JOIN public.messages m ON m.id=n.message_id WHERE m.external_id=$1",
            )
            .bind(message)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    let release = || async {
        sqlx::query("UPDATE public.notification_deliveries SET available_at=now() WHERE delivered_at IS NULL AND abandoned_at IS NULL")
            .execute(&pool).await.unwrap();
    };

    // Active on the desktop (another session): held for 60 s, then dropped
    // because bob is still active there.
    active(&h, &bob, &bob.hash).await;
    let first = send(&h, &alice, &conversation, "one", None).await;
    expand(&h).await;
    assert_eq!(deliveries(first.clone()).await, (true, true, None, false));
    deliver(&h).await;
    assert!(h.apns.take().is_empty(), "held deliveries wait");
    release().await;
    deliver(&h).await;
    assert_eq!(
        deliveries(first).await,
        (true, false, Some("active elsewhere".into()), false)
    );
    assert!(h.apns.take().is_empty());

    // Read on the desktop before the hold ends: dropped.
    let second = send(&h, &alice, &conversation, "two", None).await;
    expand(&h).await;
    clear_presence(&bob).await;
    let (status, _) = call(
        &h.app,
        "POST",
        &format!("/api/dms/{conversation}/read"),
        Some(&bob.token),
        None,
        json!({"seq": "2"}),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    release().await;
    deliver(&h).await;
    assert_eq!(deliveries(second).await.2.as_deref(), Some("read"));

    // Went idle without reading: sent when the hold ends.
    active(&h, &bob, &bob.hash).await;
    let third = send(&h, &alice, &conversation, "three", None).await;
    expand(&h).await;
    clear_presence(&bob).await;
    release().await;
    deliver(&h).await;
    assert_eq!(deliveries(third).await, (true, false, None, true));
    assert_eq!(h.apns.take().len(), 1);

    // Active only in the phone app itself: not held.
    active(&h, &bob, &phone_hash).await;
    let fourth = send(&h, &alice, &conversation, "four", None).await;
    expand(&h).await;
    assert!(!deliveries(fourth.clone()).await.0);
    deliver(&h).await;
    assert!(deliveries(fourth).await.3);
    clear_presence(&bob).await;

    // The desktop used five minutes ago, the phone just now: the phone alerts.
    h.presence
        .renew(
            &bob.external_id,
            &presence::connection_id(Some(&bob.hash)),
            300_000,
        )
        .await
        .unwrap();
    active(&h, &bob, &phone_hash).await;
    let recent = send(&h, &alice, &conversation, "phone in hand", None).await;
    expand(&h).await;
    assert!(
        !deliveries(recent.clone()).await.0,
        "the phone was used last"
    );
    deliver(&h).await;
    assert!(deliveries(recent).await.3);
    clear_presence(&bob).await;

    // An older gateway's connection ID (no session tag) counts as elsewhere.
    h.presence
        .renew(&bob.external_id, &Uuid::new_v4().to_string(), 0)
        .await
        .unwrap();
    let fifth = send(&h, &alice, &conversation, "five", None).await;
    expand(&h).await;
    assert!(deliveries(fifth).await.0);

    // `always` never holds.
    let (status, _) = call(
        &h.app,
        "PUT",
        "/api/notifications/settings",
        Some(&bob.token),
        None,
        json!({"mobile": "always"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let sixth = send(&h, &alice, &conversation, "six", None).await;
    expand(&h).await;
    assert!(!deliveries(sixth).await.0);
    clear_presence(&bob).await;
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn queued_push_rechecks_channel_access_and_consent(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let cases = [
        (
            "member",
            "UPDATE public.space_members SET deleted_at=now() WHERE user_id=$1",
        ),
        (
            "grant",
            "UPDATE public.channel_members SET deleted_at=now() WHERE user_id=$1",
        ),
        (
            "joined",
            "UPDATE public.channel_joins SET deleted_at=now() WHERE user_id=$1",
        ),
        (
            "blocked",
            "INSERT INTO public.user_blocks(blocker_id,blocked_id) SELECT $1,id FROM public.users WHERE username='alice'",
        ),
        (
            "deleted",
            "UPDATE public.users SET deleted_at=now() WHERE id=$1",
        ),
    ];
    for (name, revoke) in cases {
        let bob = person(&pool, name).await;
        let (space_id, _) = space(&pool, &alice, &[&bob]).await;
        let channel = channel(&pool, space_id, name, true, &[&alice, &bob]).await;
        sqlx::query("INSERT INTO public.channel_members(channel_id,user_id) SELECT id,$2 FROM public.channels WHERE external_id=$1")
            .bind(&channel).bind(bob.id).execute(&pool).await.unwrap();
        register(&h, &bob, &bob.token, "fcm", &format!("fcm:{name}")).await;
        let message = send(&h, &alice, &channel, "queued private content", None).await;
        expand(&h).await;
        assert_eq!(
            notified(&pool, &message).await,
            pairs(&[(name, "channel.message")])
        );
        sqlx::query(revoke)
            .bind(bob.id)
            .execute(&pool)
            .await
            .unwrap();
        deliver(&h).await;
        assert!(
            h.fcm.take().is_empty(),
            "{name}: revoked eligibility must prevent provider delivery"
        );
        let abandoned: bool = sqlx::query_scalar("SELECT abandoned_at IS NOT NULL FROM public.notification_deliveries d JOIN public.notifications n ON n.id=d.notification_id JOIN public.messages m ON m.id=n.message_id WHERE m.external_id=$1")
            .bind(&message).fetch_one(&pool).await.unwrap();
        assert!(
            abandoned,
            "{name}: a revoked delivery must not remain retryable"
        );
    }
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn queued_push_rechecks_preferences_without_silencing_direct_mentions(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    for (name, mention, setting, allowed) in [
        ("off", true, "account-off", false),
        ("paused", true, "pause", false),
        ("channeloff", true, "channel-off", false),
        ("spacemute", false, "space-mute", false),
        ("channelmute", false, "channel-mute", false),
        ("mentions", false, "mentions", false),
        ("named", true, "space-mute", true),
        ("unjoined", true, "leave", true),
    ] {
        let bob = person(&pool, name).await;
        let (space_id, _) = space(&pool, &alice, &[&bob]).await;
        let channel = channel(&pool, space_id, name, false, &[&alice, &bob]).await;
        register(&h, &bob, &bob.token, "fcm", &format!("fcm:{name}")).await;
        let text = if mention {
            format!("@{name} queued mention")
        } else {
            "queued message".into()
        };
        let message = send(&h, &alice, &channel, &text, None).await;
        expand(&h).await;
        assert_eq!(
            notified(&pool, &message).await,
            pairs(&[(
                name,
                if mention {
                    "mention.user"
                } else {
                    "channel.message"
                }
            )])
        );
        match setting {
            "account-off" | "mentions" => {
                sqlx::query(
                    "INSERT INTO public.notification_settings(user_id,default_level) VALUES($1,$2)",
                )
                .bind(bob.id)
                .bind(if setting == "account-off" {
                    "nothing"
                } else {
                    "mentions"
                })
                .execute(&pool)
                .await
                .unwrap();
            }
            "pause" => {
                sqlx::query("INSERT INTO public.notification_settings(user_id,paused_until) VALUES($1,now()+interval '1 hour')")
                    .bind(bob.id).execute(&pool).await.unwrap();
            }
            "space-mute" => {
                sqlx::query("INSERT INTO public.notification_overrides(user_id,space_id,muted_until) VALUES($1,$2,now()+interval '1 hour')")
                    .bind(bob.id).bind(space_id).execute(&pool).await.unwrap();
            }
            "channel-off" | "channel-mute" => {
                sqlx::query("INSERT INTO public.notification_overrides(user_id,channel_id,level,muted_until) SELECT $1,id,$3,CASE WHEN $3::text IS NULL THEN now()+interval '1 hour' END FROM public.channels WHERE external_id=$2")
                    .bind(bob.id).bind(&channel).bind(if setting == "channel-off" { Some("nothing") } else { None }).execute(&pool).await.unwrap();
            }
            "leave" => {
                sqlx::query("UPDATE public.channel_joins SET deleted_at=now() WHERE user_id=$1")
                    .bind(bob.id)
                    .execute(&pool)
                    .await
                    .unwrap();
            }
            _ => unreachable!(),
        }
        deliver(&h).await;
        let requests = h.fcm.take();
        assert_eq!(
            requests.len(),
            usize::from(allowed),
            "{name}: send-time notification policy"
        );
        if allowed {
            assert_eq!(requests[0].body["message"]["data"]["messageId"], message);
        }
    }
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn queued_dm_push_rechecks_blocks_in_both_directions(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    for (name, sender_blocks) in [("bob", false), ("carol", true)] {
        let recipient = person(&pool, name).await;
        space(&pool, &alice, &[&recipient]).await;
        let conversation = direct(&h, &alice, name).await;
        register(
            &h,
            &recipient,
            &recipient.token,
            "fcm",
            &format!("fcm:{name}"),
        )
        .await;
        let message = send(&h, &alice, &conversation, "queued DM", None).await;
        expand(&h).await;
        assert_eq!(
            notified(&pool, &message).await,
            pairs(&[(name, "direct.message")])
        );
        if sender_blocks {
            h.fcm
                .reply(503, json!({"error": {"status": "UNAVAILABLE"}}), None);
            deliver(&h).await;
            assert_eq!(
                h.fcm.take().len(),
                1,
                "the first authorized attempt reaches FCM"
            );
            sqlx::query("UPDATE public.notification_deliveries SET available_at=now() WHERE delivered_at IS NULL AND abandoned_at IS NULL")
                .execute(&pool).await.unwrap();
        }
        let (blocker, blocked) = if sender_blocks {
            (alice.id, recipient.id)
        } else {
            (recipient.id, alice.id)
        };
        sqlx::query("INSERT INTO public.user_blocks(blocker_id,blocked_id) VALUES($1,$2)")
            .bind(blocker)
            .bind(blocked)
            .execute(&pool)
            .await
            .unwrap();
        deliver(&h).await;
        assert!(
            h.fcm.take().is_empty(),
            "{name}: either direction of a DM block must suppress queued push"
        );
    }
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn review_account_messages_and_calls_alert_nobody(pool: PgPool) {
    let h = harness(&pool).await;
    let grok = person(&pool, "grok").await;
    let review = person(&pool, "review").await;
    let bob = person(&pool, "bob").await;
    space(&pool, &grok, &[&review, &bob]).await;
    let from_review = direct(&h, &review, "grok").await;
    let from_bob = direct(&h, &bob, "grok").await;
    sqlx::query("UPDATE public.users SET review_account=true WHERE id=$1")
        .bind(review.id)
        .execute(&pool)
        .await
        .unwrap();
    // Only the review account learns it is one, so clients can say why it's limited.
    for (who, flagged) in [(&review, true), (&bob, false)] {
        let (_, me) = call(
            &h.app,
            "GET",
            "/api/account/me",
            Some(&who.token),
            None,
            json!(null),
        )
        .await;
        assert_eq!(me.get("reviewAccount") == Some(&json!(true)), flagged);
    }
    let quiet = send(&h, &review, &from_review, "are you up?", None).await;
    let heard = send(&h, &bob, &from_bob, "are you up?", None).await;
    expand(&h).await;
    assert_eq!(notified(&pool, &quiet).await, pairs(&[]));
    assert_eq!(
        notified(&pool, &heard).await,
        pairs(&[("grok", "direct.message")])
    );
    // Calls ring through `consent_all`; the reviewer's never do.
    for (caller, conversation, rings) in [(&review, &from_review, false), (&bob, &from_bob, true)] {
        let channel: i64 =
            sqlx::query_scalar("SELECT id FROM public.channels WHERE external_id=$1")
                .bind(conversation)
                .fetch_one(&pool)
                .await
                .unwrap();
        let mut connection = pool.acquire().await.unwrap();
        let rang = super::consent_all(
            &mut connection,
            &[grok.id],
            caller.id,
            "voice.started",
            None,
            Some(channel),
        )
        .await
        .unwrap();
        assert_eq!(rang == [grok.id], rings);
    }
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn fanout_preserves_per_device_holds_for_mixed_recipients(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let carol = person(&pool, "carol").await;
    let dave = person(&pool, "dave").await;
    let (space_id, _) = space(&pool, &alice, &[&bob, &carol, &dave]).await;
    let general = channel(
        &pool,
        space_id,
        "general",
        false,
        &[&alice, &bob, &carol, &dave],
    )
    .await;
    register(&h, &bob, &bob.token, "fcm", "bob-active").await;
    let (other_phone, _) = session(&pool, bob.id).await;
    register(&h, &bob, &other_phone, "fcm", "bob-held").await;
    register(&h, &carol, &carol.token, "fcm", "carol-always").await;
    sqlx::query("INSERT INTO public.notification_settings(user_id,mobile) VALUES($1,'always')")
        .bind(carol.id)
        .execute(&pool)
        .await
        .unwrap();
    active(&h, &bob, &bob.hash).await;
    let (_, carol_desktop) = session(&pool, carol.id).await;
    active(&h, &carol, &carol_desktop).await;
    let message = send(&h, &alice, &general, "mixed devices", None).await;
    expand(&h).await;
    assert_eq!(
        notified(&pool, &message).await.len(),
        3,
        "Dave is notified but has no phone"
    );
    let deliveries: Vec<(String, bool)> = sqlx::query_as("SELECT dev.address,d.held FROM public.notification_deliveries d JOIN public.notification_devices dev ON dev.id=d.device_id ORDER BY dev.address")
        .fetch_all(&pool).await.unwrap();
    assert_eq!(
        deliveries,
        vec![
            ("bob-active".into(), false),
            ("bob-held".into(), true),
            ("carol-always".into(), false)
        ]
    );
    clear_presence(&bob).await;
    clear_presence(&carol).await;
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn deliveries_reach_providers_revoke_dead_tokens_and_retry_with_backoff(pool: PgPool) {
    let mut h = harness(&pool).await;
    h.workers.cdn = Some(Arc::new(CdnSigner::new(
        "https://cdn.test".into(),
        vec![7; 32],
    )));
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let carol = person(&pool, "carol").await;
    let (space_id, space_external) = space(&pool, &alice, &[&bob, &carol]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob, &carol]).await;
    register(&h, &bob, &bob.token, "apns", APNS_TOKEN).await;
    register(&h, &carol, &carol.token, "fcm", "fcm:carol").await;
    let state = |message: String, user: i64| {
        let pool = pool.clone();
        async move {
            sqlx::query_as::<_, (i16, Option<String>, bool, bool, i64)>(
                "SELECT d.attempts, d.last_error, d.delivered_at IS NOT NULL, d.abandoned_at IS NOT NULL,
                        GREATEST(0, EXTRACT(EPOCH FROM d.available_at - now()))::bigint
                 FROM public.notification_deliveries d JOIN public.notifications n ON n.id=d.notification_id
                 JOIN public.messages m ON m.id=n.message_id WHERE m.external_id=$1 AND n.user_id=$2",
            )
            .bind(message)
            .bind(user)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    let release = || async {
        sqlx::query("UPDATE public.notification_deliveries SET available_at=now() WHERE delivered_at IS NULL AND abandoned_at IS NULL")
            .execute(&pool).await.unwrap();
    };

    let long = format!("  {}  ", "word ".repeat(60));
    let first = send(&h, &alice, &general, &long, None).await;
    // An old snapshot only has preview:{}; use the existing poster's database metadata,
    // not the 120 MB video, and do not change the stored message to hydrate it.
    sqlx::query("INSERT INTO public.assets(external_id,owner_id,purpose,channel_id,message_id,kind,content_type,filename,byte_size,preview_content_type,preview_byte_size,uploaded_at)
        SELECT 'pushvideo0001',$1,'attachment',channel_id,id,'video','video/mp4','clip.mp4',120000000,'image/png',123,now()
        FROM public.messages WHERE external_id=$2")
        .bind(alice.id).bind(&first).execute(&pool).await.unwrap();
    sqlx::query("UPDATE public.messages SET payload=jsonb_set(payload,'{content,attachments}',$2) WHERE external_id=$1")
        .bind(&first).bind(json!([{"id":"pushvideo0001","kind":"video","contentType":"video/mp4","size":120000000,"name":"clip.mp4","preview":{}}]))
        .execute(&pool).await.unwrap();
    expand(&h).await;
    // Profile changes after sending must not use a historical message avatar.
    sqlx::query("UPDATE public.users SET avatar_id=317 WHERE id=$1")
        .bind(alice.id)
        .execute(&pool)
        .await
        .unwrap();
    deliver(&h).await;
    let apns_requests = h.apns.take();
    assert_eq!(apns_requests.len(), 1);
    assert_eq!(apns_requests[0].path, format!("/3/device/{APNS_TOKEN}"));
    let body = &apns_requests[0].body;
    assert_eq!(body["aps"]["alert"]["title"], "Alice · #general (Studio)");
    assert_eq!(body["aps"]["mutable-content"], 1);
    assert_eq!(body["aps"]["badge"], 1);
    assert_eq!(body["senderAvatarId"], 317);
    assert_eq!(body["recipientCount"], 2);
    assert!(
        body["attachmentUrl"]
            .as_str()
            .unwrap()
            .starts_with("https://cdn.test/preview/pushvideo0001?")
    );
    assert_eq!(body["attachmentContentType"], "image/png");
    assert_eq!(body["attachmentSize"], 123);
    let preview = body["aps"]["alert"]["body"].as_str().unwrap();
    assert_eq!(preview.chars().count(), 180);
    assert!(preview.ends_with('…') && !preview.starts_with(' '));
    assert_eq!(
        (
            body["kind"].as_str(),
            body["messageId"].as_str(),
            body["spaceId"].as_str(),
            body["channelId"].as_str()
        ),
        (
            Some("channel.message"),
            Some(first.as_str()),
            Some(space_external.as_str()),
            Some(general.as_str())
        )
    );
    let fcm_requests = h.fcm.take();
    let data = &fcm_requests[0].body["message"]["data"];
    assert_eq!(fcm_requests[0].body["message"]["token"], "fcm:carol");
    assert_eq!(data["senderAvatarId"], "317");
    assert!(
        data["attachmentUrl"]
            .as_str()
            .unwrap()
            .starts_with("https://cdn.test/preview/pushvideo0001?")
    );
    assert_eq!(data["attachmentContentType"], "image/png");
    assert_eq!(data["attachmentSize"], "123");
    assert_eq!(
        (
            data["sender"].as_str(),
            data["senderId"].as_str(),
            data["conversationTitle"].as_str()
        ),
        (
            Some("Alice"),
            Some(alice.external_id.as_str()),
            Some("#general (Studio)")
        )
    );
    assert!(state(first.clone(), bob.id).await.2);

    let head: i64 = sqlx::query_scalar("SELECT max(id) FROM public.notifications WHERE user_id=$1")
        .bind(bob.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let events = live::read(&pool, bob.id, 0, head, h.workers.cdn.as_deref())
        .await
        .unwrap();
    assert!(
        events[0].1.as_ref().unwrap()["attachmentUrl"]
            .as_str()
            .unwrap()
            .contains("/preview/pushvideo0001?")
    );
    assert_eq!(events[0].1.as_ref().unwrap()["attachmentSize"], 123);
    let stored: Value =
        sqlx::query_scalar("SELECT payload FROM public.messages WHERE external_id=$1")
            .bind(&first)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stored["content"]["attachments"][0]["preview"], json!({}));
    // No poster metadata means text only, even when the original exists.
    sqlx::query("UPDATE public.assets SET preview_content_type=NULL,preview_byte_size=NULL WHERE external_id='pushvideo0001'")
        .execute(&pool).await.unwrap();
    let events = live::read(&pool, bob.id, 0, head, h.workers.cdn.as_deref())
        .await
        .unwrap();
    assert!(events[0].1.as_ref().unwrap().get("attachmentUrl").is_none());
    sqlx::query("UPDATE public.assets SET preview_content_type='image/png',preview_byte_size=123,deleted_at=now() WHERE external_id='pushvideo0001'")
        .execute(&pool)
        .await
        .unwrap();
    let events = live::read(&pool, bob.id, 0, head, h.workers.cdn.as_deref())
        .await
        .unwrap();
    assert!(events[0].1.as_ref().unwrap().get("attachmentUrl").is_none());

    // A dead APNs token revokes bob's device; FCM throttling is retried after
    // Retry-After, then a 5xx doubles the backoff, then it goes through.
    h.apns.reply(410, json!({"reason": "Unregistered"}), None);
    h.fcm.reply(429, json!({"error": {"status": "RESOURCE_EXHAUSTED", "details": [{"errorCode": "QUOTA_EXCEEDED"}]}}), Some(120));
    let second = send(&h, &alice, &general, "second", None).await;
    expand(&h).await;
    deliver(&h).await;
    assert_eq!(
        state(second.clone(), bob.id).await,
        (1, Some("apns 410 Unregistered".into()), false, true, 0)
    );
    assert_eq!(
        sqlx::query_scalar::<_, Option<String>>(
            "SELECT revoked_reason FROM public.notification_devices WHERE user_id=$1"
        )
        .bind(bob.id)
        .fetch_one(&pool)
        .await
        .unwrap()
        .as_deref(),
        Some("apns 410 Unregistered")
    );
    let retry = state(second.clone(), carol.id).await;
    assert_eq!(
        (retry.0, retry.1.as_deref(), retry.2, retry.3),
        (1, Some("fcm 429 QUOTA_EXCEEDED"), false, false)
    );
    assert!((115..=120).contains(&retry.4), "{retry:?}");
    h.fcm
        .reply(503, json!({"error": {"status": "UNAVAILABLE"}}), None);
    release().await;
    deliver(&h).await;
    let retry = state(second.clone(), carol.id).await;
    assert_eq!(
        (retry.0, retry.1.as_deref()),
        (2, Some("fcm 503 UNAVAILABLE"))
    );
    assert!(
        (25..=30).contains(&retry.4),
        "second attempt waits 30 s: {retry:?}"
    );
    release().await;
    deliver(&h).await;
    assert!(state(second, carol.id).await.2);
    h.fcm.take();
    h.apns.take();

    // Revoked devices get nothing new.
    let third = send(&h, &alice, &general, "third", None).await;
    expand(&h).await;
    assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM public.notification_deliveries d JOIN public.notifications n ON n.id=d.notification_id WHERE n.user_id=$1 AND n.message_id=(SELECT id FROM public.messages WHERE external_id=$2)").bind(bob.id).bind(&third).fetch_one(&pool).await.unwrap(), 0);
    deliver(&h).await;
    h.fcm.take();

    // Retries stop a day after the message.
    let fourth = send(&h, &alice, &general, "fourth", None).await;
    expand(&h).await;
    sqlx::query("UPDATE public.messages SET created_at=now()-interval '23 hours 59 minutes 50 seconds' WHERE external_id=$1").bind(&fourth).execute(&pool).await.unwrap();
    h.fcm
        .reply(500, json!({"error": {"status": "INTERNAL"}}), None);
    deliver(&h).await;
    assert_eq!(
        state(fourth, carol.id).await,
        (1, Some("fcm 500 INTERNAL".into()), false, true, 0)
    );
    let fifth = send(&h, &alice, &general, "fifth", None).await;
    expand(&h).await;
    sqlx::query(
        "UPDATE public.messages SET created_at=now()-interval '25 hours' WHERE external_id=$1",
    )
    .bind(&fifth)
    .execute(&pool)
    .await
    .unwrap();
    deliver(&h).await;
    assert_eq!(state(fifth, carol.id).await.1.as_deref(), Some("expired"));
    assert_eq!(h.fcm.take().len(), 1, "only the fourth message reached FCM");

    // A session that signs out before the send drops its pending deliveries.
    let sixth = send(&h, &alice, &general, "sixth", None).await;
    expand(&h).await;
    sqlx::query("UPDATE public.account_sessions SET revoked_at=now() WHERE token_hash=$1")
        .bind(&carol.hash)
        .execute(&pool)
        .await
        .unwrap();
    deliver(&h).await;
    assert_eq!(
        state(sixth, carol.id).await.1.as_deref(),
        Some("session ended")
    );
    assert!(h.fcm.take().is_empty());
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn invitations_notify_without_grants_and_recheck_consent_before_delivery(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    register(&h, &bob, &bob.token, "apns", APNS_TOKEN).await;
    let (android_session, _) = session(&pool, bob.id).await;
    register(&h, &bob, &android_session, "fcm", "fcm:invite-bob").await;
    assert_eq!(
        put_json(
            &h.app,
            "/api/notifications/settings",
            &bob.token,
            json!({"level":"mentions"})
        )
        .await
        .0,
        StatusCode::OK
    );
    let (space_id, space_external) = space(&pool, &alice, &[]).await;
    let path = format!("/api/spaces/{space_external}/members");
    assert_eq!(
        call(
            &h.app,
            "POST",
            &path,
            Some(&alice.token),
            None,
            json!({"username":"bob"})
        )
        .await
        .0,
        StatusCode::CREATED
    );
    assert_eq!(
        call(
            &h.app,
            "POST",
            &path,
            Some(&alice.token),
            None,
            json!({"username":"bob"})
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let first: i64 = sqlx::query_scalar("SELECT id FROM public.notifications WHERE user_id=$1")
        .bind(bob.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let events = live::read(&pool, bob.id, 0, first, None).await.unwrap();
    let event = events[0].1.as_ref().unwrap();
    assert_eq!(event["kind"], "space.invitation");
    assert_eq!(event["notificationId"], first.to_string());
    assert_eq!(event["spaceId"], space_external);
    assert_eq!(event["body"], "Alice invited you to Studio.");
    assert!(event.get("messageId").is_none() && event.get("channelId").is_none());
    assert!(
        live::read(&pool, alice.id, 0, first, None)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        call(
            &h.app,
            "GET",
            &format!("/api/spaces/{space_external}"),
            Some(&bob.token),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    deliver(&h).await;
    let apns = h.apns.take();
    let fcm = h.fcm.take();
    assert_eq!((apns.len(), fcm.len()), (1, 1));
    assert_eq!(apns[0].body["notificationId"], first.to_string());
    assert_eq!(
        apns[0].body["aps"]["thread-id"],
        format!("invitation:{first}")
    );
    assert_eq!(apns[0].body["aps"]["alert"]["title"], "You’re invited!");
    assert!(
        apns[0].body["aps"].get("category").is_none(),
        "nothing to reply to"
    );
    assert_eq!(fcm[0].body["message"]["data"]["kind"], "space.invitation");
    assert_eq!(
        call(
            &h.app,
            "POST",
            &format!("/api/spaces/{space_external}/invitation"),
            Some(&bob.token),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::OK
    );
    assert!(
        live::read(&pool, bob.id, 0, first, None).await.unwrap()[0]
            .1
            .is_none()
    );

    let secret = channel(&pool, space_id, "planning", true, &[]).await;
    let channel_path = format!("/api/spaces/{space_external}/channels/{secret}");
    let invite_path = format!("{channel_path}/members");
    let invite = || {
        call(
            &h.app,
            "POST",
            &invite_path,
            Some(&alice.token),
            None,
            json!({"username":"bob"}),
        )
    };
    // A muted/nothing channel silences messages, not a new consent request.
    assert_eq!(
        put_json(
            &h.app,
            &format!("{channel_path}/notifications"),
            &bob.token,
            json!({"level":"nothing","mutedUntil":"forever"})
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        put_json(
            &h.app,
            &format!("/api/spaces/{space_external}/notifications"),
            &bob.token,
            json!({"level":"nothing","mutedUntil":"forever"})
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(invite().await.0, StatusCode::CREATED);
    assert_eq!(
        call(
            &h.app,
            "GET",
            &format!("/api/chat/channels/{secret}/messages"),
            Some(&bob.token),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let second: i64 =
        sqlx::query_scalar("SELECT max(id) FROM public.notifications WHERE user_id=$1")
            .bind(bob.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let event = live::read(&pool, bob.id, first, second, None)
        .await
        .unwrap()[0]
        .1
        .clone()
        .unwrap();
    assert_eq!(event["kind"], "channel.invitation");
    assert_eq!(event["channelId"], secret);
    assert_eq!(
        event["body"],
        "Alice invited you to private channel #planning."
    );
    // A provider retry must recheck cancellation, not preserve old consent.
    h.apns
        .reply(503, json!({"reason":"ServiceUnavailable"}), None);
    deliver(&h).await;
    assert_eq!(h.apns.take().len(), 1);
    assert_eq!(h.fcm.take().len(), 1);
    assert_eq!(
        call(
            &h.app,
            "DELETE",
            &format!("{channel_path}/members/{}", bob.external_id),
            Some(&alice.token),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    sqlx::query(
        "UPDATE public.notification_deliveries SET available_at=now() WHERE delivered_at IS NULL",
    )
    .execute(&pool)
    .await
    .unwrap();
    deliver(&h).await;
    assert!(h.apns.take().is_empty());
    // Cooldown elapsed: a new invitation cannot revive the old retry/event.
    sqlx::query("UPDATE public.channel_invitations SET updated_at=now()-interval '25 hours' WHERE user_id=$1")
        .bind(bob.id).execute(&pool).await.unwrap();
    assert_eq!(invite().await.0, StatusCode::CREATED);
    let third: i64 =
        sqlx::query_scalar("SELECT max(id) FROM public.notifications WHERE user_id=$1")
            .bind(bob.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let replay = live::read(&pool, bob.id, first, third, None).await.unwrap();
    assert_eq!(replay.len(), 2);
    assert!(replay[0].1.is_none() && replay[1].1.is_some());
    // Block after enqueue suppresses both the gateway and both providers.
    assert_eq!(
        put_json(
            &h.app,
            &format!("/api/blocks/{}", alice.external_id),
            &bob.token,
            json!({})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    deliver(&h).await;
    assert!(h.apns.take().is_empty() && h.fcm.take().is_empty());
    assert!(
        live::read(&pool, bob.id, second, third, None)
            .await
            .unwrap()[0]
            .1
            .is_none()
    );
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn invitation_delivery_respects_account_pause_presence_and_expired_consent(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let (space_id, external) = space(&pool, &alice, &[]).await;
    let invite_path = format!("/api/spaces/{external}/members");
    for case in [
        "off", "paused", "held", "idle", "always", "declined", "expired", "logout",
    ] {
        let recipient = person(&pool, case).await;
        register(
            &h,
            &recipient,
            &recipient.token,
            "fcm",
            &format!("fcm:{case}"),
        )
        .await;
        let settings = match case {
            "off" => json!({"level":"nothing"}),
            "always" => json!({"mobile":"always"}),
            _ => json!({"level":"mentions"}),
        };
        assert_eq!(
            put_json(
                &h.app,
                "/api/notifications/settings",
                &recipient.token,
                settings
            )
            .await
            .0,
            StatusCode::OK
        );
        if case == "paused" {
            let until = chrono::DateTime::from_timestamp(now() + 3600, 0).unwrap();
            assert_eq!(
                put_json(
                    &h.app,
                    "/api/notifications/settings",
                    &recipient.token,
                    json!({"pausedUntil": until.to_rfc3339()})
                )
                .await
                .0,
                StatusCode::OK
            );
        }
        assert_eq!(
            call(
                &h.app,
                "POST",
                &invite_path,
                Some(&alice.token),
                None,
                json!({"username":case})
            )
            .await
            .0,
            StatusCode::CREATED
        );
        let notification: Option<i64> =
            sqlx::query_scalar("SELECT id FROM public.notifications WHERE user_id=$1")
                .bind(recipient.id)
                .fetch_optional(&pool)
                .await
                .unwrap();
        if case == "off" || case == "paused" {
            assert!(notification.is_none(), "{case} must not enqueue alerts");
            continue;
        }
        let notification = notification.unwrap();
        if matches!(case, "held" | "idle" | "always") {
            let (_, desktop_hash) = session(&pool, recipient.id).await;
            active(&h, &recipient, &desktop_hash).await;
            deliver(&h).await;
            if case == "always" {
                assert_eq!(h.fcm.take().len(), 1, "always sends despite active desktop");
            } else {
                assert!(h.fcm.take().is_empty(), "whenInactive waits");
                let held: bool = sqlx::query_scalar("SELECT held AND available_at>now()+interval '50 seconds' FROM public.notification_deliveries WHERE notification_id=$1")
                    .bind(notification).fetch_one(&pool).await.unwrap();
                assert!(held);
                if case == "idle" {
                    clear_presence(&recipient).await;
                }
                sqlx::query("UPDATE public.notification_deliveries SET available_at=now() WHERE notification_id=$1")
                    .bind(notification).execute(&pool).await.unwrap();
                deliver(&h).await;
                assert_eq!(h.fcm.take().len(), usize::from(case == "idle"));
            }
            clear_presence(&recipient).await;
            continue;
        }
        match case {
            "declined" => assert_eq!(
                call(
                    &h.app,
                    "DELETE",
                    &format!("/api/spaces/{external}/invitation"),
                    Some(&recipient.token),
                    None,
                    Value::Null
                )
                .await
                .0,
                StatusCode::NO_CONTENT
            ),
            "expired" => {
                // Keep the generation timestamps identical, but outside the consent lifetime.
                let old = Utc::now() - TimeDelta::days(8);
                sqlx::query("UPDATE public.space_invitations SET updated_at=$1 WHERE space_id=$2 AND user_id=$3")
                    .bind(old).bind(space_id).bind(recipient.id).execute(&pool).await.unwrap();
                sqlx::query("UPDATE public.notifications SET created_at=$1 WHERE id=$2")
                    .bind(old)
                    .bind(notification)
                    .execute(&pool)
                    .await
                    .unwrap();
            }
            "logout" => {
                assert_eq!(
                    call(
                        &h.app,
                        "POST",
                        "/api/auth/logout",
                        Some(&recipient.token),
                        None,
                        Value::Null
                    )
                    .await
                    .0,
                    StatusCode::NO_CONTENT
                );
            }
            _ => unreachable!(),
        }
        deliver(&h).await;
        assert!(
            h.fcm.take().is_empty(),
            "{case} must suppress pending delivery"
        );
        if case != "logout" {
            assert!(
                live::read(&pool, recipient.id, 0, notification, None)
                    .await
                    .unwrap()[0]
                    .1
                    .is_none()
            );
        }
    }
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn new_message_requests_notify_once_and_recheck_consent(pool: PgPool) {
    let h = harness(&pool).await;
    for case in [
        "allow",
        "accepted",
        "declined",
        "blocked",
        "senderblocked",
        "off",
        "paused",
        "offlater",
        "held",
        "idle",
        "always",
        "logout",
        "expired",
        "nobody",
        "spaces",
        "shared",
        "notes",
    ] {
        let sender_name = if case == "allow" {
            "alice".to_owned()
        } else {
            format!("from_{case}")
        };
        let sender = person(&pool, &sender_name).await;
        let recipient = person(&pool, case).await;
        register(
            &h,
            &recipient,
            &recipient.token,
            "fcm",
            &format!("fcm:{case}"),
        )
        .await;
        if case == "allow" {
            let (ios_session, _) = session(&pool, recipient.id).await;
            register(&h, &recipient, &ios_session, "apns", APNS_TOKEN).await;
        }
        assert_eq!(put_json(&h.app, "/api/notifications/settings", &recipient.token,
            json!({"level":if case == "off" {"nothing"} else {"mentions"}, "mobile":if case == "always" {"always"} else {"whenInactive"}})).await.0, StatusCode::OK);
        if case == "paused" {
            sqlx::query("UPDATE public.notification_settings SET paused_until=now()+interval '1 hour' WHERE user_id=$1").bind(recipient.id).execute(&pool).await.unwrap();
        }
        if matches!(case, "nobody" | "spaces") {
            assert_eq!(
                put_json(
                    &h.app,
                    "/api/account/privacy",
                    &recipient.token,
                    json!({"directMessages":case})
                )
                .await
                .0,
                StatusCode::OK
            );
        }
        if case == "shared" {
            space(&pool, &sender, &[&recipient]).await;
        }
        let target = if case == "notes" { &sender_name } else { case };
        let (status, response) = call(
            &h.app,
            "POST",
            "/api/dms",
            Some(&sender.token),
            None,
            json!({"username":target}),
        )
        .await;
        if matches!(case, "nobody" | "spaces") {
            assert_eq!(status, StatusCode::FORBIDDEN);
            assert!(
                sqlx::query_scalar::<_, i64>(
                    "SELECT id FROM public.notifications WHERE user_id=$1"
                )
                .bind(recipient.id)
                .fetch_optional(&pool)
                .await
                .unwrap()
                .is_none()
            );
            continue;
        }
        assert_eq!(status, StatusCode::OK, "{case}: {response}");
        let conversation = response["id"].as_str().unwrap();
        let notification: Option<i64> =
            sqlx::query_scalar("SELECT id FROM public.notifications WHERE user_id=$1")
                .bind(if case == "notes" {
                    sender.id
                } else {
                    recipient.id
                })
                .fetch_optional(&pool)
                .await
                .unwrap();
        // Sharing a space no longer skips the request, so "shared" alerts too.
        if matches!(case, "off" | "paused" | "notes") {
            assert!(
                notification.is_none(),
                "{case} must not create request alerts"
            );
            continue;
        }
        let notification = notification.unwrap();
        assert_eq!(response["status"], "outgoing");
        if case == "allow" {
            assert_eq!(direct(&h, &sender, case).await, conversation);
            send(&h, &sender, conversation, "private first message", None).await;
            send(&h, &sender, conversation, "private second message", None).await;
            expand(&h).await;
            assert_eq!(
                sqlx::query_scalar::<_, i64>(
                    "SELECT count(*) FROM public.notifications WHERE user_id=$1"
                )
                .bind(recipient.id)
                .fetch_one(&pool)
                .await
                .unwrap(),
                1
            );
            assert_eq!(
                put_json(
                    &h.app,
                    &format!("/api/dms/{conversation}/notifications"),
                    &recipient.token,
                    json!({"level":"nothing","mutedUntil":"forever"})
                )
                .await
                .0,
                StatusCode::OK
            );
            let events = live::read(&pool, recipient.id, 0, notification, None)
                .await
                .unwrap();
            let event = events[0].1.as_ref().unwrap();
            assert_eq!(event["kind"], "direct.request");
            assert_eq!(event["notificationId"], notification.to_string());
            assert_eq!(event["conversationId"], conversation);
            assert_eq!(event["title"], "Message request");
            assert_eq!(event["body"], "Alice wants to message you.");
            assert!(event.get("messageId").is_none() && event.get("attachmentUrl").is_none());
            assert!(
                live::read(&pool, sender.id, 0, notification, None)
                    .await
                    .unwrap()
                    .is_empty()
            );
            let list = call(
                &h.app,
                "GET",
                "/api/dms",
                Some(&recipient.token),
                None,
                Value::Null,
            )
            .await
            .1;
            assert_eq!(
                list["conversations"][0]["status"], "incoming",
                "reading the request does not accept it"
            );
            h.apns
                .reply(503, json!({"reason":"ServiceUnavailable"}), None);
            deliver(&h).await;
            let apns = h.apns.take();
            let fcm = h.fcm.take();
            assert_eq!((apns.len(), fcm.len()), (1, 1));
            assert_eq!(
                apns[0].body["aps"]["thread-id"],
                format!("request:{notification}")
            );
            assert_eq!(apns[0].body["aps"]["alert"]["title"], "Message request");
            assert_eq!(
                fcm[0].body["message"]["data"]["body"],
                "Alice wants to message you."
            );
            assert_eq!(
                call(
                    &h.app,
                    "POST",
                    &format!("/api/dms/{conversation}/accept"),
                    Some(&recipient.token),
                    None,
                    Value::Null
                )
                .await
                .0,
                StatusCode::OK
            );
            sqlx::query("UPDATE public.notification_deliveries SET available_at=now() WHERE notification_id=$1").bind(notification).execute(&pool).await.unwrap();
            deliver(&h).await;
            assert!(
                h.apns.take().is_empty() && h.fcm.take().is_empty(),
                "acceptance suppresses the provider retry"
            );
        } else if matches!(case, "held" | "idle" | "always") {
            let (_, desktop_hash) = session(&pool, recipient.id).await;
            active(&h, &recipient, &desktop_hash).await;
            deliver(&h).await;
            if case == "always" {
                assert_eq!(h.fcm.take().len(), 1);
            } else {
                assert!(h.fcm.take().is_empty());
                assert!(sqlx::query_scalar::<_, bool>("SELECT held AND available_at>now()+interval '50 seconds' FROM public.notification_deliveries WHERE notification_id=$1").bind(notification).fetch_one(&pool).await.unwrap());
                if case == "idle" {
                    clear_presence(&recipient).await;
                }
                sqlx::query("UPDATE public.notification_deliveries SET available_at=now() WHERE notification_id=$1").bind(notification).execute(&pool).await.unwrap();
                deliver(&h).await;
                assert_eq!(h.fcm.take().len(), usize::from(case == "idle"));
            }
            clear_presence(&recipient).await;
            continue;
        } else {
            match case {
                // A request from someone in your space is answered like any other.
                "accepted" | "shared" => assert_eq!(
                    call(
                        &h.app,
                        "POST",
                        &format!("/api/dms/{conversation}/accept"),
                        Some(&recipient.token),
                        None,
                        Value::Null
                    )
                    .await
                    .0,
                    StatusCode::OK
                ),
                "declined" => assert_eq!(
                    call(
                        &h.app,
                        "POST",
                        &format!("/api/dms/{conversation}/decline"),
                        Some(&recipient.token),
                        None,
                        Value::Null
                    )
                    .await
                    .0,
                    StatusCode::NO_CONTENT
                ),
                "blocked" => assert_eq!(
                    put_json(
                        &h.app,
                        &format!("/api/blocks/{}", sender.external_id),
                        &recipient.token,
                        json!({})
                    )
                    .await
                    .0,
                    StatusCode::NO_CONTENT
                ),
                "senderblocked" => assert_eq!(
                    put_json(
                        &h.app,
                        &format!("/api/blocks/{}", recipient.external_id),
                        &sender.token,
                        json!({})
                    )
                    .await
                    .0,
                    StatusCode::NO_CONTENT
                ),
                "offlater" => assert_eq!(
                    put_json(
                        &h.app,
                        "/api/notifications/settings",
                        &recipient.token,
                        json!({"level":"nothing"})
                    )
                    .await
                    .0,
                    StatusCode::OK
                ),
                "logout" => assert_eq!(
                    call(
                        &h.app,
                        "POST",
                        "/api/auth/logout",
                        Some(&recipient.token),
                        None,
                        Value::Null
                    )
                    .await
                    .0,
                    StatusCode::NO_CONTENT
                ),
                "expired" => {
                    let old = Utc::now() - TimeDelta::hours(25);
                    sqlx::query("UPDATE public.notifications SET created_at=$1 WHERE id=$2")
                        .bind(old)
                        .bind(notification)
                        .execute(&pool)
                        .await
                        .unwrap();
                    sqlx::query("UPDATE public.direct_conversations d SET created_at=$1 FROM public.channels c WHERE c.id=d.channel_id AND c.external_id=$2").bind(old).bind(conversation).execute(&pool).await.unwrap();
                }
                _ => unreachable!(),
            }
            deliver(&h).await;
            assert!(
                h.fcm.take().is_empty(),
                "{case} must suppress pending delivery"
            );
        }
        if case != "logout" {
            assert!(
                live::read(&pool, recipient.id, 0, notification, None)
                    .await
                    .unwrap()[0]
                    .1
                    .is_none(),
                "{case} must suppress gateway replay"
            );
        }
    }
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn prune_drops_only_week_old_finished_deliveries_and_expanded_jobs(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let (space_id, _) = space(&pool, &alice, &[&bob]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob]).await;
    for device in [
        "old-delivered",
        "old-abandoned",
        "recent-delivered",
        "pending",
    ] {
        let (token, _) = session(&pool, bob.id).await;
        register(&h, &bob, &token, "fcm", device).await;
    }
    let old = send(&h, &alice, &general, "a week ago", None).await;
    expand(&h).await;
    let recent = send(&h, &alice, &general, "just now", None).await;
    // An unexpanded job stays until it is expanded and a week old.
    sqlx::query("UPDATE public.notification_jobs SET available_at=now()+interval '1 hour' WHERE message_id=(SELECT id FROM public.messages WHERE external_id=$1)")
        .bind(&recent).execute(&pool).await.unwrap();
    sqlx::query(
        "UPDATE public.notification_deliveries d SET
           delivered_at=CASE dev.address WHEN 'old-delivered' THEN now()-interval '8 days'
                                         WHEN 'recent-delivered' THEN now()-interval '6 days' END,
           abandoned_at=CASE dev.address WHEN 'old-abandoned' THEN now()-interval '8 days' END
         FROM public.notification_devices dev WHERE dev.id=d.device_id",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE public.notification_jobs SET expanded_at=now()-interval '8 days' WHERE message_id=(SELECT id FROM public.messages WHERE external_id=$1)")
        .bind(&old).execute(&pool).await.unwrap();

    assert_eq!(super::delivery::prune(&pool).await, 3);
    let kept: Vec<String> = sqlx::query_scalar("SELECT dev.address FROM public.notification_deliveries d JOIN public.notification_devices dev ON dev.id=d.device_id ORDER BY dev.address")
        .fetch_all(&pool).await.unwrap();
    assert_eq!(
        kept,
        vec!["pending".to_owned(), "recent-delivered".to_owned()]
    );
    let jobs: Vec<String> = sqlx::query_scalar("SELECT m.external_id FROM public.notification_jobs j JOIN public.messages m ON m.id=j.message_id")
        .fetch_all(&pool).await.unwrap();
    assert_eq!(
        jobs,
        vec![recent],
        "the expanded week-old job is pruned; the pending one is kept"
    );
    assert_eq!(
        super::delivery::prune(&pool).await,
        0,
        "a second pass has nothing left"
    );
}

async fn history(h: &Harness, who: &Person, channel: &str, query: &str) -> (StatusCode, Value) {
    call(
        &h.app,
        "GET",
        &format!("/api/chat/channels/{channel}/messages{query}"),
        Some(&who.token),
        None,
        json!(null),
    )
    .await
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn feedback_lets_the_team_read_and_answer_where_it_was_asked(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let jose = person(&pool, "jose").await;
    let other = person(&pool, "other").await;
    sqlx::query("INSERT INTO public.feedback_team (user_id) VALUES ($1)")
        .bind(jose.id)
        .execute(&pool)
        .await
        .unwrap();
    let (space_id, _) = space(&pool, &alice, &[&bob]).await;
    let private = channel(&pool, space_id, "Plans", true, &[&alice]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob]).await;
    sqlx::query("INSERT INTO public.channel_members (channel_id,user_id) SELECT id,$2 FROM public.channels WHERE external_id=$1")
        .bind(&private).bind(alice.id).execute(&pool).await.unwrap();
    register(&h, &jose, &jose.token, "apns", APNS_TOKEN).await;

    let (_, me) = call(
        &h.app,
        "GET",
        "/api/account/me",
        Some(&jose.token),
        None,
        json!(null),
    )
    .await;
    assert_eq!(me["feedbackTeam"], true);
    let (_, me) = call(
        &h.app,
        "GET",
        "/api/account/me",
        Some(&alice.token),
        None,
        json!(null),
    )
    .await;
    assert!(me.get("feedbackTeam").is_none());
    let (status, _) = call(
        &h.app,
        "GET",
        "/api/feedback",
        Some(&alice.token),
        None,
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "the inbox is the team's");

    // Before anyone asks, the team can't see in.
    let context = send(&h, &alice, &private, "uploads keep failing", None).await;
    assert_eq!(
        history(&h, &jose, &private, "").await.0,
        StatusCode::NOT_FOUND
    );
    expand(&h).await;
    assert!(notified(&pool, &context).await.is_empty());

    let report = send(&h, &alice, &private, "@feedback see above?", None).await;
    let (_, stored) = call(
        &h.app,
        "GET",
        &format!("/api/chat/channels/{private}/messages/{report}"),
        Some(&alice.token),
        None,
        json!(null),
    )
    .await;
    assert_eq!(stored["content"]["mentions"], json!([{"type": "feedback"}]));
    expand(&h).await;
    assert_eq!(
        notified(&pool, &report).await,
        pairs(&[("jose", "feedback")])
    );
    deliver(&h).await;
    let pushed = h.apns.take();
    assert_eq!(pushed.len(), 1);
    assert_eq!(pushed[0].body["kind"], "feedback");
    assert_eq!(pushed[0].body["aps"]["alert"]["title"], "Alice · Feedback");
    assert_eq!(pushed[0].body["channelId"], private.as_str());
    assert_eq!(pushed[0].body["messageId"], report.as_str());

    // The whole conversation is readable for context, as a visitor.
    let (status, window) = history(&h, &jose, &private, "").await;
    assert_eq!(status, StatusCode::OK, "{window}");
    assert_eq!(window["visitor"], true);
    assert_eq!(window["messages"].as_array().unwrap().len(), 2);
    assert_eq!(window["channel"]["name"], "plans");
    assert!(
        history(&h, &alice, &private, "")
            .await
            .1
            .get("visitor")
            .is_none()
    );
    // Other people, and the rest of the space, stay closed.
    assert_eq!(
        history(&h, &other, &private, "").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        history(&h, &jose, &general, "").await.0,
        StatusCode::NOT_FOUND
    );

    // The team answers in the report's thread, visibly and badged.
    let answer = send(&h, &jose, &private, "On it, @alice", Some(&report)).await;
    let (_, thread) = call(
        &h.app,
        "GET",
        &format!("/api/chat/channels/{private}/messages/{report}/thread"),
        Some(&alice.token),
        None,
        json!(null),
    )
    .await;
    assert_eq!(thread["messages"][0]["id"], answer.as_str());
    assert_eq!(thread["messages"][0]["author"]["admin"], true);
    assert_eq!(thread["root"]["thread"]["replyCount"], 1);
    expand(&h).await;
    assert_eq!(
        notified(&pool, &answer).await,
        pairs(&[("alice", "mention.user")])
    );
    let (status, _) = call(
        &h.app,
        "PUT",
        &format!("/api/chat/channels/{private}/messages/{report}/reactions"),
        None,
        Some(&jose.chat),
        json!({"emoji": "👀", "active": true}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // The team takes part like a member: pins too.
    let (status, _) = call(
        &h.app,
        "PUT",
        &format!("/api/chat/channels/{private}/messages/{report}/pin"),
        None,
        Some(&jose.chat),
        json!({"active": true}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // A thread reply that asks again reports into the same thread, and
    // mentioning a visitor by name reaches them, as feedback.
    let again = send(
        &h,
        &alice,
        &private,
        "@caper still broken, @jose",
        Some(&report),
    )
    .await;
    expand(&h).await;
    assert_eq!(
        notified(&pool, &again).await,
        pairs(&[("jose", "feedback")])
    );
    let named = send(&h, &alice, &private, "thanks @jose", Some(&report)).await;
    expand(&h).await;
    assert_eq!(
        notified(&pool, &named).await,
        pairs(&[("jose", "feedback")])
    );
    let plain = send(&h, &alice, &private, "plain channel message", None).await;
    expand(&h).await;
    assert!(
        notified(&pool, &plain).await.is_empty(),
        "visitors hear only what's for them"
    );

    let (status, inbox) = call(
        &h.app,
        "GET",
        "/api/feedback",
        Some(&jose.token),
        None,
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{inbox}");
    let reports = inbox["reports"].as_array().unwrap();
    assert_eq!(reports.len(), 2);
    assert_eq!(reports[0]["messageId"], again.as_str());
    assert_eq!(reports[0]["threadRootId"], report.as_str());
    assert_eq!(reports[0]["answered"], false);
    assert_eq!(reports[1]["messageId"], report.as_str());
    assert_eq!(reports[1]["threadRootId"], report.as_str());
    // Alice spoke last in the thread, so it waits for the team again.
    assert_eq!(reports[1]["answered"], false);
    assert_eq!(reports[1]["archived"], false);
    assert_eq!(reports[1]["reporter"]["username"], "alice");
    assert_eq!(reports[1]["channel"]["name"], "plans");
    assert_eq!(reports[1]["channel"]["direct"], false);
    assert_eq!(reports[1]["space"]["name"], "Studio");

    // The team answering last marks the whole thread answered.
    send(&h, &jose, &private, "Fixed now", Some(&report)).await;
    let inbox = |query: &'static str| {
        let app = h.app.clone();
        let token = jose.token.clone();
        async move {
            call(
                &app,
                "GET",
                &format!("/api/feedback{query}"),
                Some(&token),
                None,
                json!(null),
            )
            .await
            .1
        }
    };
    let answered: Vec<Value> = inbox("").await["reports"]
        .as_array()
        .unwrap()
        .iter()
        .map(|report| report["answered"].clone())
        .collect();
    assert_eq!(answered, [json!(true), json!(true)]);

    // Archiving hides the whole thread for the team until someone else posts in it.
    let archive = |archived: bool| {
        let app = h.app.clone();
        let token = jose.token.clone();
        let body = json!({"channelId": private.clone(), "threadRootId": report.clone(), "archived": archived});
        async move {
            call(
                &app,
                "PUT",
                "/api/feedback/archive",
                Some(&token),
                None,
                body,
            )
            .await
            .0
        }
    };
    assert_eq!(archive(true).await, StatusCode::NO_CONTENT);
    assert!(inbox("").await["reports"].as_array().unwrap().is_empty());
    assert_eq!(
        inbox("?archived=true").await["reports"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let (status, _) = call(
        &h.app,
        "PUT",
        "/api/feedback/archive",
        Some(&alice.token),
        None,
        json!({"channelId": private.clone(), "threadRootId": report.clone(), "archived": false}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "only the team archives");
    // The team posting doesn't bring it back; anyone else replying does.
    send(&h, &jose, &private, "One more note", Some(&report)).await;
    assert!(inbox("").await["reports"].as_array().unwrap().is_empty());
    let returned = send(
        &h,
        &alice,
        &private,
        "@feedback it broke again",
        Some(&report),
    )
    .await;
    let reports = inbox("").await;
    assert_eq!(reports["reports"].as_array().unwrap().len(), 3);
    assert_eq!(reports["reports"][0]["messageId"], returned.as_str());
    assert_eq!(reports["reports"][2]["archived"], false);
    assert!(
        inbox("?archived=true").await["reports"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    // Archiving again restarts the clock; a plain reply resurfaces it too.
    assert_eq!(archive(true).await, StatusCode::NO_CONTENT);
    assert!(inbox("").await["reports"].as_array().unwrap().is_empty());
    send(&h, &alice, &private, "still there?", Some(&report)).await;
    assert_eq!(inbox("").await["reports"].as_array().unwrap().len(), 3);
    assert_eq!(archive(true).await, StatusCode::NO_CONTENT);
    assert_eq!(archive(false).await, StatusCode::NO_CONTENT);
    assert_eq!(inbox("").await["reports"].as_array().unwrap().len(), 3);
    expand(&h).await;

    // Edits and forward notes never report; guests can't either.
    let later = send(&h, &bob, &general, "hello", None).await;
    let (status, edited) = call(
        &h.app,
        "PUT",
        &format!("/api/chat/channels/{general}/messages/{later}"),
        None,
        Some(&bob.chat),
        json!({"text": "hello @feedback", "expectedRevision": 1}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert!(edited["content"].get("mentions").is_none());
    assert_eq!(
        history(&h, &jose, &general, "").await.0,
        StatusCode::NOT_FOUND
    );

    // DMs, including a pending request: the team can read and reply, which
    // neither accepts the request nor lists the DM as theirs.
    let dm = direct(&h, &bob, "other").await;
    send(&h, &bob, &dm, "hi", None).await;
    assert_eq!(history(&h, &jose, &dm, "").await.0, StatusCode::NOT_FOUND);
    let dm_report = send(&h, &bob, &dm, "@feedback this request looks stuck", None).await;
    let (status, window) = history(&h, &jose, &dm, "").await;
    assert_eq!(status, StatusCode::OK, "{window}");
    assert_eq!(window["visitor"], true);
    assert_eq!(window["channel"]["direct"], true);
    assert!(["Bob & Other", "Other & Bob"].contains(&window["channel"]["name"].as_str().unwrap()));
    send(&h, &jose, &dm, "Looking", Some(&dm_report)).await;
    let accepted: bool = sqlx::query_scalar("SELECT d.accepted_at IS NOT NULL FROM public.direct_conversations d JOIN public.channels c ON c.id=d.channel_id WHERE c.external_id=$1")
        .bind(&dm).fetch_one(&pool).await.unwrap();
    assert!(!accepted);
    let (_, dms) = call(
        &h.app,
        "GET",
        "/api/dms",
        Some(&jose.token),
        None,
        json!(null),
    )
    .await;
    assert!(dms["conversations"].as_array().unwrap().is_empty());
    expand(&h).await;
    assert_eq!(
        notified(&pool, &dm_report).await,
        pairs(&[("jose", "feedback")])
    );

    // Live updates, voice and typing work as for a joined member.
    assert_eq!(
        crate::spaces::session_channel_access(&pool, None, Some(jose.id), &private)
            .await
            .unwrap(),
        (true, true)
    );
    assert!(
        crate::spaces::channel_participation(&pool, &private, Some(jose.id))
            .await
            .is_ok()
    );
    assert!(
        crate::spaces::channel_participation(&pool, &private, Some(other.id))
            .await
            .is_err()
    );

    // Leaving the team ends access everywhere.
    sqlx::query("UPDATE public.feedback_team SET deleted_at=now() WHERE user_id=$1")
        .bind(jose.id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        history(&h, &jose, &private, "").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(history(&h, &jose, &dm, "").await.0, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn messaging_caper_sends_each_new_message_to_the_team(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let jose = person(&pool, "jose").await;
    sqlx::query("INSERT INTO public.feedback_team (user_id) VALUES ($1)")
        .bind(jose.id)
        .execute(&pool)
        .await
        .unwrap();
    // Any team name opens the same, already-accepted conversation.
    let caper = direct(&h, &alice, "feedback").await;
    assert_eq!(direct(&h, &alice, "Admin").await, caper);
    let (_, dms) = call(
        &h.app,
        "GET",
        "/api/dms",
        Some(&alice.token),
        None,
        json!(null),
    )
    .await;
    assert_eq!(dms["conversations"][0]["peer"]["displayName"], "Caper");
    assert_eq!(dms["conversations"][0]["status"], "accepted");
    assert_eq!(dms["conversations"][0]["peer"]["team"], true);

    let first = send(&h, &alice, &caper, "Uploads hang at 100%", None).await;
    let (_, stored) = call(
        &h.app,
        "GET",
        &format!("/api/chat/channels/{caper}/messages/{first}"),
        Some(&alice.token),
        None,
        json!(null),
    )
    .await;
    assert_eq!(
        stored["content"]["mentions"],
        json!([{"type": "feedback"}]),
        "marked as sent to the team"
    );
    // Fixing a typo keeps the mark: the team was already told.
    let (status, edited) = call(
        &h.app,
        "PUT",
        &format!("/api/chat/channels/{caper}/messages/{first}"),
        None,
        Some(&alice.chat),
        json!({"text": "Uploads hang at 99%", "expectedRevision": 1}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(edited["content"]["mentions"], json!([{"type": "feedback"}]));
    expand(&h).await;
    assert_eq!(
        notified(&pool, &first).await,
        pairs(&[("jose", "feedback")])
    );
    let (_, inbox) = call(
        &h.app,
        "GET",
        "/api/feedback",
        Some(&jose.token),
        None,
        json!(null),
    )
    .await;
    assert_eq!(inbox["reports"][0]["messageId"], first.as_str());
    assert_eq!(inbox["reports"][0]["channel"]["name"], "Alice → Caper");
    let (_, window) = history(&h, &jose, &caper, "").await;
    assert_eq!(window["visitor"], true);

    // The team answers as itself; Alice hears it like any DM.
    let answer = send(&h, &jose, &caper, "Looking now", Some(&first)).await;
    expand(&h).await;
    assert_eq!(
        notified(&pool, &answer).await,
        pairs(&[("alice", "direct.message")])
    );
    // Replies in that thread are the same feedback; a new message is new feedback.
    let follow = send(&h, &alice, &caper, "Thanks!", Some(&first)).await;
    let second = send(&h, &alice, &caper, "Also: dark mode?", None).await;
    let (_, inbox) = call(
        &h.app,
        "GET",
        "/api/feedback",
        Some(&jose.token),
        None,
        json!(null),
    )
    .await;
    let ids: Vec<&str> = inbox["reports"]
        .as_array()
        .unwrap()
        .iter()
        .map(|report| report["messageId"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [second.as_str(), first.as_str()]);
    assert!(!ids.contains(&follow.as_str()));
    assert_eq!(inbox["reports"][1]["answered"], false, "Alice spoke last");
    // The team can also just answer in the DM; that answers what came before.
    send(&h, &jose, &caper, "Both fixed in today's build", None).await;
    let (_, inbox) = call(
        &h.app,
        "GET",
        "/api/feedback",
        Some(&jose.token),
        None,
        json!(null),
    )
    .await;
    let answered: Vec<&Value> = inbox["reports"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["answered"])
        .collect();
    assert_eq!(answered, [&json!(true), &json!(true)]);
    assert_eq!(
        inbox["reports"].as_array().unwrap().len(),
        2,
        "the team's message is no report"
    );
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn deleting_a_message_takes_back_its_delivered_pushes(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let carol = person(&pool, "carol").await;
    let (space_id, space_external) = space(&pool, &alice, &[&bob, &carol]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob, &carol]).await;
    register(&h, &bob, &bob.token, "apns", APNS_TOKEN).await;
    register(&h, &carol, &carol.token, "fcm", "fcm:carol").await;
    let remove = |message: String| {
        let app = h.app.clone();
        let chat = alice.chat.clone();
        let path = format!("/api/chat/channels/{general}/messages/{message}");
        async move {
            let (status, body) = call(&app, "DELETE", &path, None, Some(&chat), Value::Null).await;
            assert_eq!(status, StatusCode::OK, "{body}");
        }
    };
    let retract = || async { while retraction::retract_pending(&h.workers).await.unwrap() {} };

    let shown = send(&h, &alice, &general, "Wrong channel, sorry", None).await;
    expand(&h).await;
    deliver(&h).await;
    let original = h.apns.take();
    assert_eq!(original.len(), 1);
    assert_eq!(original[0].headers["apns-collapse-id"], shown.as_str());
    assert_eq!(original[0].body["aps"]["badge"], 1);
    assert_eq!(h.fcm.take().len(), 1);

    let mut profiles = redis::Client::open(std::env::var("CHAT_TEST_VALKEY_URL").unwrap())
        .unwrap()
        .get_async_pubsub()
        .await
        .unwrap();
    profiles
        .subscribe(crate::chat::PROFILE_TOPIC)
        .await
        .unwrap();
    remove(shown.clone()).await;
    // Running clients of everyone notified close what they showed.
    let published: Value = loop {
        let message = tokio::time::timeout(Duration::from_secs(5), profiles.on_message().next())
            .await
            .unwrap()
            .unwrap();
        let update: Value =
            serde_json::from_str(&message.get_payload::<String>().unwrap()).unwrap();
        if update["event"]["type"] == "notification.retracted" {
            break update;
        }
    };
    assert_eq!(
        published["event"],
        json!({"type":"notification.retracted","messageId":shown,"spaceId":space_external,"channelId":general})
    );
    let mut audience: Vec<i64> = published["audience"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_i64)
        .collect();
    audience.sort_unstable();
    let mut expected = vec![bob.id, carol.id];
    expected.sort_unstable();
    assert_eq!(audience, expected);
    retract().await;
    let apns = h.apns.take();
    assert_eq!(apns.len(), 1);
    assert_eq!(apns[0].path, format!("/3/device/{APNS_TOKEN}"));
    assert_eq!(apns[0].headers["apns-collapse-id"], shown.as_str());
    let body = &apns[0].body;
    assert_eq!(body["aps"]["alert"]["title"], "Alice · #general (Studio)");
    assert_eq!(body["aps"]["alert"]["body"], RETRACTED_BODY);
    assert_eq!(body["aps"]["interruption-level"], "passive");
    assert_eq!(body["aps"]["badge"], 0);
    assert!(body["aps"].get("sound").is_none());
    assert_eq!(body["kind"], "message.deleted");
    assert!(body["aps"].get("category").is_none());
    assert_eq!(body["deletedMessageId"], shown.as_str());
    assert!(body.get("messageId").is_none());
    let fcm = h.fcm.take();
    assert_eq!(fcm.len(), 1);
    assert_eq!(
        fcm[0].body["message"]["data"],
        json!({"kind":"message.deleted","deletedMessageId":shown,"spaceId":space_external,"channelId":general})
    );
    assert!(
        fcm[0].body["message"]["android"]
            .get("collapse_key")
            .is_none()
    );
    // Sent once: repeating the deletion or the worker sends nothing more.
    remove(shown.clone()).await;
    retract().await;
    assert!(h.apns.take().is_empty() && h.fcm.take().is_empty());

    // Deleted before its push went out: nothing to send, nothing to take back.
    let unsent = send(&h, &alice, &general, "Never mind", None).await;
    expand(&h).await;
    remove(unsent).await;
    deliver(&h).await;
    retract().await;
    assert!(h.apns.take().is_empty() && h.fcm.take().is_empty());
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn notification_inbox_reconciles_badges_reads_reactions_and_access(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let outsider = person(&pool, "outsider").await;
    register(&h, &bob, &bob.token, "fcm", "inbox-bob").await;
    let (space_id, space_external) = space(&pool, &alice, &[&bob]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob]).await;
    let secret = channel(&pool, space_id, "secret", true, &[&alice]).await;
    let root = send(&h, &bob, &general, "My post", None).await;
    let message = send(&h, &alice, &general, "Hello", None).await;
    let reply = send(&h, &alice, &general, "A reply", Some(&root)).await;
    let mention = send(&h, &alice, &general, "@bob take a look", None).await;
    send(&h, &alice, &secret, "Must not leak", None).await;
    sqlx::query("INSERT INTO public.message_reactions(message_id,emoji,user_id) SELECT id,'🎉',$2 FROM public.messages WHERE external_id=$1")
        .bind(&root).bind(alice.id).execute(&pool).await.unwrap();
    // Own reactions never appear, and inbox does not depend on push expansion.
    sqlx::query("INSERT INTO public.message_reactions(message_id,emoji,user_id) SELECT id,'👍',$2 FROM public.messages WHERE external_id=$1")
        .bind(&root).bind(bob.id).execute(&pool).await.unwrap();
    let request = direct(&h, &outsider, "bob").await;
    let inbox = |query: &str| format!("/api/notifications/inbox{query}");
    let (_, first) = call(
        &h.app,
        "GET",
        &inbox("?unread=true"),
        Some(&bob.token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(first["unreadCount"], 5, "{first}");
    assert_eq!(first["items"].as_array().unwrap().len(), 5);
    assert_eq!(
        call(
            &h.app,
            "GET",
            "/api/spaces/unread",
            Some(&bob.token),
            None,
            Value::Null
        )
        .await
        .1["badgeCount"],
        5
    );
    let find = |message: &str| {
        first["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["messageId"] == message)
            .unwrap()
            .clone()
    };
    let reply_item = find(&reply);
    assert_eq!(reply_item["threadRootId"], root);
    assert_eq!(reply_item["kind"], "reply");
    for (filter, expected) in [
        ("threads", "reply"),
        ("mentions", "mention"),
        ("reactions", "reaction"),
        ("invitations", "direct.request"),
        ("dms", "direct.request"),
    ] {
        let (status, result) = call(
            &h.app,
            "GET",
            &inbox(&format!("?filter={filter}")),
            Some(&bob.token),
            None,
            Value::Null,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{result}");
        assert_eq!(result["items"].as_array().unwrap().len(), 1, "{result}");
        assert_eq!(result["items"][0]["kind"], expected);
        assert_eq!(result["unreadCount"], 5, "filter must not change the total");
    }
    // Acknowledging a reply must not silently advance the whole channel.
    let read = call(
        &h.app,
        "POST",
        "/api/notifications/inbox/read",
        Some(&bob.token),
        None,
        json!({"ids":[reply_item["id"]]}),
    )
    .await;
    assert_eq!(read.0, StatusCode::OK, "{:?}", read);
    assert_eq!(read.1["unreadCount"], 4);
    assert_eq!(
        call(
            &h.app,
            "GET",
            &format!("/api/chat/channels/{general}/threads/unread"),
            Some(&bob.token),
            None,
            Value::Null
        )
        .await
        .1["threads"],
        json!([])
    );
    let (_, read_history) = call(
        &h.app,
        "GET",
        &inbox("?filter=threads"),
        Some(&bob.token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(read_history["items"][0]["unread"], false);
    assert_eq!(
        call(
            &h.app,
            "GET",
            &inbox("?filter=threads&unread=true"),
            Some(&bob.token),
            None,
            Value::Null
        )
        .await
        .1["items"],
        json!([])
    );
    let (_, read_messages) = call(
        &h.app,
        "POST",
        "/api/notifications/inbox/read",
        Some(&bob.token),
        None,
        json!({"ids":[find(&message)["id"],find(&mention)["id"]]}),
    )
    .await;
    assert_eq!(read_messages["unreadCount"], 2);
    assert_eq!(
        call(
            &h.app,
            "GET",
            "/api/spaces/unread",
            Some(&bob.token),
            None,
            Value::Null
        )
        .await
        .1["spaces"],
        json!([])
    );
    // Account isolation, including an attempt to acknowledge someone else's IDs.
    let (_, outside) = call(
        &h.app,
        "GET",
        &inbox(""),
        Some(&outsider.token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(outside["items"], json!([]));
    let (_, outside) = call(
        &h.app,
        "POST",
        "/api/notifications/inbox/read",
        Some(&outsider.token),
        None,
        json!({"ids":[reply_item["id"]]}),
    )
    .await;
    assert_eq!(outside["unreadCount"], 0);
    assert_eq!(
        call(&h.app, "GET", &inbox(""), None, None, Value::Null)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    // Request reads only acknowledge attention; they never accept consent.
    let request_item = first["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["conversationId"] == request)
        .unwrap();
    assert_eq!(
        call(
            &h.app,
            "POST",
            "/api/notifications/inbox/read",
            Some(&bob.token),
            None,
            json!({"ids":[request_item["id"]]})
        )
        .await
        .1["unreadCount"],
        1
    );
    let (_, directs) = call(
        &h.app,
        "GET",
        "/api/dms",
        Some(&bob.token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(directs["conversations"][0]["status"], "incoming");
    // Even expansion after the reads must not resurrect delayed OS alerts.
    expand(&h).await;
    let events = live::read(&pool, bob.id, 0, i64::MAX, h.workers.cdn.as_deref())
        .await
        .unwrap();
    assert!(events.len() >= 3, "messages and request were expanded");
    assert!(
        events.iter().all(|(_, event)| event.is_none()),
        "{events:?}"
    );
    deliver(&h).await;
    assert!(
        h.fcm.take().is_empty(),
        "read inbox items must not push later"
    );
    // Removing a reaction withdraws it, including from history.
    sqlx::query("UPDATE public.message_reactions SET deleted_at=now() WHERE user_id=$1")
        .bind(alice.id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        call(
            &h.app,
            "GET",
            &inbox("?filter=reactions"),
            Some(&bob.token),
            None,
            Value::Null
        )
        .await
        .1["items"],
        json!([])
    );
    assert_eq!(
        call(
            &h.app,
            "GET",
            "/api/spaces/unread",
            Some(&bob.token),
            None,
            Value::Null
        )
        .await
        .1["badgeCount"],
        0
    );
    // A newly arriving reply survives old acknowledgements, then a normal thread read clears it.
    send(&h, &alice, &general, "Another reply", Some(&root)).await;
    assert_eq!(
        call(
            &h.app,
            "GET",
            &inbox("?unread=true"),
            Some(&bob.token),
            None,
            Value::Null
        )
        .await
        .1["unreadCount"],
        1
    );
    call(
        &h.app,
        "PUT",
        &format!("/api/chat/channels/{general}/messages/{root}/thread/read"),
        Some(&bob.token),
        None,
        json!({"seq":"999"}),
    )
    .await;
    assert_eq!(
        call(
            &h.app,
            "GET",
            &inbox("?unread=true"),
            Some(&bob.token),
            None,
            Value::Null
        )
        .await
        .1["unreadCount"],
        0
    );
    // A reaction the reader's channel position already covers was seen there.
    let mut reaction_seqs = Vec::new();
    for emoji in ["👀", "🔥"] {
        let (status, event) = call(
            &h.app,
            "PUT",
            &format!("/api/chat/channels/{general}/messages/{root}/reactions"),
            None,
            Some(&alice.chat),
            json!({"emoji": emoji, "active": true}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{event}");
        reaction_seqs.push(event["seq"].as_str().unwrap().to_owned());
    }
    let unread_count = || async {
        call(
            &h.app,
            "GET",
            &inbox("?unread=true"),
            Some(&bob.token),
            None,
            Value::Null,
        )
        .await
        .1["unreadCount"]
            .clone()
    };
    assert_eq!(unread_count().await, 2);
    for (seq, expected) in reaction_seqs.iter().zip([1, 0]) {
        let (status, _) = call(
            &h.app,
            "POST",
            &format!("/api/spaces/{space_external}/channels/{general}/read"),
            Some(&bob.token),
            None,
            json!({ "seq": seq }),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(unread_count().await, expected, "read through {seq}");
    }
    // Read history still must disappear immediately after membership is revoked.
    sqlx::query(
        "UPDATE public.space_members SET deleted_at=now() WHERE space_id=$1 AND user_id=$2",
    )
    .bind(space_id)
    .bind(bob.id)
    .execute(&pool)
    .await
    .unwrap();
    let (_, revoked) = call(
        &h.app,
        "GET",
        &inbox(""),
        Some(&bob.token),
        None,
        Value::Null,
    )
    .await;
    assert!(
        !revoked["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["spaceId"] == space_external)
    );
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn notification_inbox_pages_equal_timestamps_without_skipping_after_reads(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let (space_id, _) = space(&pool, &alice, &[&bob]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob]).await;
    let seed = send(&h, &alice, &general, "A message", None).await;
    // Forty-five different messages deliberately share a timestamp. Read the
    // seed normally so only these copies contribute to the unread page.
    sqlx::query("INSERT INTO public.channel_reads(channel_id,user_id,seq) SELECT channel_id,$2,channel_seq FROM public.messages WHERE external_id=$1")
        .bind(&seed).bind(bob.id).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.messages(external_id,channel_id,session_id,user_id,client_message_id,request_hash,channel_seq,payload,created_at)
        SELECT lpad(n::text,15,'0'),m.channel_id,m.session_id,m.user_id,gen_random_uuid(),m.request_hash,m.channel_seq+n,m.payload,now()
        FROM public.messages m CROSS JOIN generate_series(1,45) n WHERE m.external_id=$1")
        .bind(&seed).execute(&pool).await.unwrap();
    sqlx::query("UPDATE public.channels SET last_seq=last_seq+45 WHERE external_id=$1")
        .bind(&general)
        .execute(&pool)
        .await
        .unwrap();
    let (status, first) = call(
        &h.app,
        "GET",
        "/api/notifications/inbox?unread=true",
        Some(&bob.token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["unreadCount"], 45);
    let rows = first["items"].as_array().unwrap();
    assert_eq!(rows.len(), 40);
    let ids: Vec<_> = rows.iter().map(|row| row["id"].clone()).collect();
    call(
        &h.app,
        "POST",
        "/api/notifications/inbox/read",
        Some(&bob.token),
        None,
        json!({"ids":ids}),
    )
    .await;
    sqlx::query("INSERT INTO public.messages(external_id,channel_id,session_id,user_id,client_message_id,request_hash,channel_seq,payload,created_at)
        SELECT 'newarrival00001',m.channel_id,m.session_id,m.user_id,gen_random_uuid(),m.request_hash,m.channel_seq+46,m.payload,now()
        FROM public.messages m WHERE m.external_id=$1")
        .bind(&seed).execute(&pool).await.unwrap();
    let mut next =
        reqwest::Url::parse("http://localhost/api/notifications/inbox?unread=true").unwrap();
    next.query_pairs_mut()
        .append_pair("cursor", first["nextCursor"].as_str().unwrap());
    let (status, second) = call(
        &h.app,
        "GET",
        &format!("{}?{}", next.path(), next.query().unwrap()),
        Some(&bob.token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(second["unreadCount"], 6);
    let older = second["items"].as_array().unwrap();
    assert_eq!(older.len(), 5);
    assert!(older.iter().all(|row| !ids.contains(&row["id"])));
    assert_eq!(second["nextCursor"], Value::Null);
    assert_eq!(
        call(
            &h.app,
            "GET",
            "/api/notifications/inbox?cursor=bad",
            Some(&bob.token),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn icon_badge_counts_messages_and_consent_not_events_or_deliveries(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let outsider = person(&pool, "outsider").await;
    let (space_id, space_external) = space(&pool, &alice, &[&bob]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob]).await;
    let dm = direct(&h, &alice, "bob").await;
    let assert_count = |expected| {
        let app = h.app.clone();
        let token = bob.token.clone();
        async move {
            let (status, body) = call(
                &app,
                "GET",
                "/api/spaces/unread",
                Some(&token),
                None,
                Value::Null,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["badgeCount"], expected, "{body}");
        }
    };
    assert_count(0).await;
    let root = send(&h, &bob, &general, "My thread", None).await;
    send(&h, &alice, &general, "One", None).await;
    send(&h, &alice, &general, "Two", None).await;
    send(&h, &alice, &general, "Reply", Some(&root)).await;
    send(&h, &bob, &dm, "My own message", None).await;
    send(&h, &alice, &dm, "Direct", None).await;
    assert_count(4).await;
    // Alert settings and an advanced event head cannot manufacture or hide unread messages.
    put_json(
        &h.app,
        "/api/notifications/settings",
        &bob.token,
        json!({"level":"nothing"}),
    )
    .await;
    sqlx::query("UPDATE channels SET last_seq=last_seq+20 WHERE external_id=$1")
        .bind(&general)
        .execute(&pool)
        .await
        .unwrap();
    assert_count(4).await;
    let channel_path = format!("/api/spaces/{space_external}/channels/{general}");
    assert_eq!(
        call(
            &h.app,
            "POST",
            &format!("{channel_path}/read"),
            Some(&bob.token),
            None,
            json!({"seq":"999"})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_count(2).await; // The unread thread reply survives reading its channel.
    assert_eq!(
        call(
            &h.app,
            "PUT",
            &format!("/api/chat/channels/{general}/messages/{root}/thread/read"),
            Some(&bob.token),
            None,
            json!({"seq":"999"})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_count(1).await;
    assert_eq!(
        call(
            &h.app,
            "POST",
            &format!("/api/dms/{dm}/read"),
            Some(&bob.token),
            None,
            json!({"seq":"999"})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_count(0).await;
    // A mute hides ordinary unread messages, never a direct mention. Forward
    // metadata, deleted messages and blocked authors must not keep it lit.
    put_json(
        &h.app,
        &format!("{channel_path}/notifications"),
        &bob.token,
        json!({"mutedUntil":"forever"}),
    )
    .await;
    send(&h, &alice, &general, "Muted", None).await;
    let mention = send(&h, &alice, &general, "@bob hello", None).await;
    assert_count(1).await;
    sqlx::query("UPDATE messages SET deleted_at=now() WHERE external_id=$1")
        .bind(&mention)
        .execute(&pool)
        .await
        .unwrap();
    assert_count(0).await;
    send(&h, &alice, &general, "@bob again", None).await;
    assert_count(1).await;
    assert_eq!(
        call(
            &h.app,
            "PUT",
            &format!("/api/blocks/{}", alice.external_id),
            Some(&bob.token),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_count(0).await;
    // Pending requests count once, even before any message or notification worker.
    let request = direct(&h, &outsider, "bob").await;
    send(&h, &outsider, &request, "Request preview", None).await;
    assert_count(1).await;
    assert_eq!(
        call(
            &h.app,
            "POST",
            &format!("/api/dms/{request}/decline"),
            Some(&bob.token),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_count(0).await;
    let (_, invitation) = space(&pool, &outsider, &[]).await;
    assert_eq!(
        call(
            &h.app,
            "POST",
            &format!("/api/spaces/{invitation}/members"),
            Some(&outsider.token),
            None,
            json!({"username":"bob"})
        )
        .await
        .0,
        StatusCode::CREATED
    );
    assert_count(1).await;
    sqlx::query("UPDATE space_invitations SET updated_at=now()-interval '8 days' WHERE user_id=$1")
        .bind(bob.id)
        .execute(&pool)
        .await
        .unwrap();
    assert_count(0).await;
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn voice_alerts_recheck_preferences_access_and_deliver_without_a_message(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let (space, external) = space(&pool, &alice, &[]).await;
    let channel = channel(&pool, space, "voice", false, &[&alice]).await;
    let channel_id: i64 = sqlx::query_scalar("SELECT id FROM channels WHERE external_id=$1")
        .bind(&channel)
        .fetch_one(&pool)
        .await
        .unwrap();
    let space_path = format!("/api/spaces/{external}/notifications");
    let channel_path = format!("/api/spaces/{external}/channels/{channel}/notifications");
    for case in [
        "default",
        "mentions",
        "accountoff",
        "spaceon",
        "spaceoff",
        "nothing",
        "muted",
        "channelmute",
        "revoked",
        "blocked",
        "private",
        "expired",
        "held",
        "apns",
    ] {
        let recipient = person(&pool, case).await;
        sqlx::query("INSERT INTO space_members(space_id,user_id) VALUES($1,$2)")
            .bind(space)
            .bind(recipient.id)
            .execute(&pool)
            .await
            .unwrap();
        // No channel_join: these are space members, not message subscribers.
        register(
            &h,
            &recipient,
            &recipient.token,
            if case == "apns" { "apns" } else { "fcm" },
            if case == "apns" { APNS_TOKEN } else { case },
        )
        .await;
        let mut tx = pool.begin().await.unwrap();
        consent(
            &mut tx,
            recipient.id,
            alice.id,
            "voice.started",
            Some(space),
            Some(channel_id),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let notification: i64 = sqlx::query_scalar("SELECT id FROM notifications WHERE user_id=$1")
            .bind(recipient.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        let account = match case {
            "default" => json!({}),
            "accountoff" | "spaceon" => json!({"voiceStarted":false}),
            "nothing" => json!({"level":"nothing"}),
            _ => json!({"level":"mentions"}),
        };
        assert_eq!(
            put_json(
                &h.app,
                "/api/notifications/settings",
                &recipient.token,
                account
            )
            .await
            .0,
            StatusCode::OK
        );
        assert_eq!(
            get_settings(&h.app, &recipient.token).await.1["voiceStarted"],
            !matches!(case, "accountoff" | "spaceon")
        );
        match case {
            "spaceon" | "spaceoff" => {
                let saved = put_json(
                    &h.app,
                    &space_path,
                    &recipient.token,
                    json!({"voiceStarted":case=="spaceon"}),
                )
                .await;
                assert_eq!(saved.0, StatusCode::OK);
                assert_eq!(saved.1["voiceStarted"], case == "spaceon");
                assert_eq!(
                    get_settings(&h.app, &recipient.token).await.1["overrides"][0]["voiceStarted"],
                    case == "spaceon"
                );
            }
            "muted" | "channelmute" => {
                assert_eq!(
                    put_json(
                        &h.app,
                        if case == "muted" {
                            &space_path
                        } else {
                            &channel_path
                        },
                        &recipient.token,
                        json!({"mutedUntil":"forever"})
                    )
                    .await
                    .0,
                    StatusCode::OK
                );
            }
            "revoked" => {
                sqlx::query("UPDATE space_members SET deleted_at=now() WHERE user_id=$1")
                    .bind(recipient.id)
                    .execute(&pool)
                    .await
                    .unwrap();
            }
            "blocked" => {
                sqlx::query("INSERT INTO user_blocks(blocker_id,blocked_id) VALUES($1,$2)")
                    .bind(recipient.id)
                    .bind(alice.id)
                    .execute(&pool)
                    .await
                    .unwrap();
            }
            "private" => {
                sqlx::query("UPDATE channels SET private=true WHERE id=$1")
                    .bind(channel_id)
                    .execute(&pool)
                    .await
                    .unwrap();
            }
            "expired" => {
                sqlx::query(
                    "UPDATE notifications SET created_at=now()-interval '301 seconds' WHERE id=$1",
                )
                .bind(notification)
                .execute(&pool)
                .await
                .unwrap();
            }
            "held" => {
                let (_, hash) = session(&pool, recipient.id).await;
                active(&h, &recipient, &hash).await;
            }
            _ => {}
        }
        let eligible = matches!(case, "default" | "mentions" | "spaceon" | "held" | "apns");
        let feed = live::read(&pool, recipient.id, 0, i64::MAX, None)
            .await
            .unwrap();
        assert_eq!(feed.len(), 1);
        assert_eq!(feed[0].1.is_some(), eligible, "{case}");
        deliver(&h).await;
        let fcm = h.fcm.take();
        let apns = h.apns.take();
        assert_eq!(
            fcm.len() + apns.len(),
            usize::from(eligible && case != "held"),
            "{case}"
        );
        if let Some(sent) = fcm.first() {
            let data = &sent.body["message"]["data"];
            assert_eq!(data["kind"], "voice.started");
            assert_eq!(data["body"], "Alice joined voice in #voice.");
            assert_eq!(data["notificationId"], notification.to_string());
            assert_eq!(data["channelId"], channel);
            assert!(data.get("messageId").is_none());
            assert_eq!(sent.body["message"]["android"]["ttl"], "300s");
        }
        if let Some(sent) = apns.first() {
            assert_eq!(sent.body["kind"], "voice.started");
            // Space voice is not a call, so it keeps the plain sound.
            assert_eq!(sent.body["aps"]["sound"], "default");
            assert_eq!(sent.body["notificationId"], notification.to_string());
            assert!(sent.body.get("messageId").is_none());
            let expiration: i64 = sent.headers["apns-expiration"]
                .to_str()
                .unwrap()
                .parse()
                .unwrap();
            assert!((290..=300).contains(&(expiration - Utc::now().timestamp())));
        }
        if case == "held" {
            let held: bool = sqlx::query_scalar(
                "SELECT held FROM notification_deliveries WHERE notification_id=$1",
            )
            .bind(notification)
            .fetch_one(&pool)
            .await
            .unwrap();
            assert!(held);
            clear_presence(&recipient).await;
        }
        if case == "private" {
            sqlx::query("UPDATE channels SET private=false WHERE id=$1")
                .bind(channel_id)
                .execute(&pool)
                .await
                .unwrap();
        }
        if case == "spaceoff" {
            let reset = put_json(
                &h.app,
                &space_path,
                &recipient.token,
                json!({"voiceStarted":null}),
            )
            .await;
            assert_eq!(reset.0, StatusCode::OK);
            assert_eq!(reset.1["voiceStarted"], Value::Null);
            assert_eq!(
                get_settings(&h.app, &recipient.token).await.1["overrides"],
                json!([])
            );
        }
    }
    for value in [Value::Null, json!("false"), json!(0)] {
        assert_eq!(
            put_json(
                &h.app,
                "/api/notifications/settings",
                &alice.token,
                json!({"voiceStarted":value})
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn notification_actions_reply_and_read_with_access_and_blocks(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let outsider = person(&pool, "outsider").await;
    let (space_id, _) = space(&pool, &alice, &[&bob]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob]).await;
    let secret = channel(&pool, space_id, "secret", true, &[&alice]).await;
    let first = send(&h, &alice, &general, "First", None).await;
    let second = send(&h, &alice, &general, "Second", None).await;
    let root = send(&h, &bob, &general, "My post", None).await;
    let threaded = send(&h, &alice, &general, "In the thread", Some(&root)).await;
    let hidden = send(&h, &alice, &secret, "Must not leak", None).await;
    let action =
        |message: &str, verb: &str| format!("/api/notifications/messages/{message}/{verb}");
    let unread = || async {
        call(
            &h.app,
            "GET",
            "/api/spaces/unread",
            Some(&bob.token),
            None,
            Value::Null,
        )
        .await
        .1
    };
    assert_eq!(unread().await["badgeCount"], 3);

    // Reading the first message leaves the later one unread.
    let (status, read) = call(
        &h.app,
        "POST",
        &action(&first, "read"),
        Some(&bob.token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["badgeCount"], 2);
    // A thread reply reads its thread, never the channel.
    let (_, read) = call(
        &h.app,
        "POST",
        &action(&threaded, "read"),
        Some(&bob.token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(read["badgeCount"], 1);
    let (_, threads) = call(
        &h.app,
        "GET",
        &format!("/api/chat/channels/{general}/threads/unread"),
        Some(&bob.token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(threads["threads"], json!([]));

    // A reply answers the message, reads up to it, and is idempotent on retry.
    let body = json!({"clientMessageId": Uuid::new_v4(), "text": "On it"});
    let (status, sent) = call(
        &h.app,
        "POST",
        &action(&second, "reply"),
        Some(&bob.token),
        None,
        body.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sent}");
    let reply = sent["messageId"].as_str().unwrap().to_owned();
    let (_, again) = call(
        &h.app,
        "POST",
        &action(&second, "reply"),
        Some(&bob.token),
        None,
        body,
    )
    .await;
    assert_eq!(again["messageId"], reply.as_str());
    let (_, message) = call(
        &h.app,
        "GET",
        &format!("/api/chat/channels/{general}/messages/{reply}"),
        Some(&bob.token),
        Some(&bob.chat),
        Value::Null,
    )
    .await;
    assert_eq!(message["replyTo"]["id"], second.as_str(), "{message}");
    assert!(message.get("threadRootId").is_none_or(Value::is_null));
    // Replying to a thread reply answers in the thread.
    let (_, sent) = call(
        &h.app,
        "POST",
        &action(&threaded, "reply"),
        Some(&bob.token),
        None,
        json!({"clientMessageId": Uuid::new_v4(), "text": "Thanks"}),
    )
    .await;
    let (_, message) = call(
        &h.app,
        "GET",
        &format!(
            "/api/chat/channels/{general}/messages/{}",
            sent["messageId"].as_str().unwrap()
        ),
        Some(&bob.token),
        Some(&bob.chat),
        Value::Null,
    )
    .await;
    assert_eq!(message["threadRootId"], root.as_str(), "{message}");

    // No access: another account, or a private channel without a grant.
    for (person, message) in [(&outsider, &first), (&bob, &hidden)] {
        for verb in ["read", "reply"] {
            let (status, _) = call(
                &h.app,
                "POST",
                &action(message, verb),
                Some(&person.token),
                None,
                if verb == "reply" {
                    json!({"clientMessageId": Uuid::new_v4(), "text": "Hi"})
                } else {
                    Value::Null
                },
            )
            .await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{verb}");
        }
    }
    let (status, _) = call(
        &h.app,
        "POST",
        &action(&first, "read"),
        None,
        None,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A block stops replies in a DM in either direction.
    let dm = direct(&h, &alice, "bob").await;
    let (status, _) = call(
        &h.app,
        "POST",
        &format!("/api/dms/{dm}/accept"),
        Some(&bob.token),
        None,
        Value::Null,
    )
    .await;
    assert!(status.is_success(), "{status}");
    let (_, chat) = call(
        &h.app,
        "POST",
        "/api/chat/session",
        Some(&alice.token),
        None,
        json!({"name": "Alice"}),
    )
    .await;
    let (status, dm_message) = call(
        &h.app,
        "POST",
        &format!("/api/chat/channels/{dm}/messages"),
        None,
        chat["token"].as_str(),
        json!({"clientMessageId": Uuid::new_v4(), "text": "Hey"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{dm_message}");
    let dm_message = dm_message["id"].as_str().unwrap().to_owned();
    let (status, _) = call(
        &h.app,
        "PUT",
        &format!("/api/blocks/{}", alice.external_id),
        Some(&bob.token),
        None,
        Value::Null,
    )
    .await;
    assert!(status.is_success(), "{status}");
    let (status, _) = call(
        &h.app,
        "POST",
        &action(&dm_message, "reply"),
        Some(&bob.token),
        None,
        json!({"clientMessageId": Uuid::new_v4(), "text": "Blocked"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn mark_unread_moves_reads_back_and_keeps_inbox_and_badge_in_step(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let (space_id, space_external) = space(&pool, &alice, &[&bob]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob]).await;
    let dm = direct(&h, &alice, "bob").await;
    let get = |path: String| {
        let app = h.app.clone();
        let token = bob.token.clone();
        async move {
            let (status, body) = call(&app, "GET", &path, Some(&token), None, Value::Null).await;
            assert_eq!(status, StatusCode::OK, "{path}: {body}");
            body
        }
    };
    let post = |path: String, body: Value| {
        let app = h.app.clone();
        let token = bob.token.clone();
        async move { call(&app, "POST", &path, Some(&token), None, body).await.0 }
    };
    let seq_of = |id: String| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT channel_seq FROM messages WHERE external_id=$1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    let first = send(&h, &alice, &general, "One", None).await;
    let second = send(&h, &alice, &general, "Two", None).await;
    send(&h, &alice, &general, "Three", None).await;
    let read = format!("/api/spaces/{space_external}/channels/{general}/read");
    assert_eq!(
        post(read.clone(), json!({"seq":"999"})).await,
        StatusCode::NO_CONTENT
    );
    // Acknowledge one message in the inbox as well, then read everything.
    let inbox = get("/api/notifications/inbox".into()).await;
    let second_item = inbox["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["messageId"] == second.as_str())
        .unwrap()["id"]
        .clone();
    assert_eq!(
        post(
            "/api/notifications/inbox/read".into(),
            json!({"ids":[second_item]})
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(get("/api/spaces/unread".into()).await["badgeCount"], 0);

    // An ordinary read cannot move the position back.
    let before_second = (seq_of(second.clone()).await - 1).to_string();
    assert_eq!(
        post(read.clone(), json!({"seq": before_second})).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(get("/api/spaces/unread".into()).await["badgeCount"], 0);

    // Mark unread on Two: Two and Three are unread again everywhere, including
    // Two's earlier inbox acknowledgement; One stays read.
    assert_eq!(
        post(
            read.clone(),
            json!({"seq": before_second, "markUnread": true})
        )
        .await,
        StatusCode::NO_CONTENT
    );
    let unread = get("/api/spaces/unread".into()).await;
    assert_eq!(unread["badgeCount"], 2, "{unread}");
    let entry = &unread["spaces"][0]["channels"][0];
    assert_eq!(entry["readSeq"], before_second.as_str());
    assert_eq!(entry["unreadCount"], 2);
    let inbox = get("/api/notifications/inbox?unread=true".into()).await;
    assert_eq!(inbox["unreadCount"], 2, "{inbox}");
    let unread_ids: Vec<&str> = inbox["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["messageId"].as_str().unwrap())
        .collect();
    assert!(unread_ids.contains(&second.as_str()) && !unread_ids.contains(&first.as_str()));
    // Acknowledging the revoked item again clears it.
    assert_eq!(
        post(
            "/api/notifications/inbox/read".into(),
            json!({"ids":[second_item]})
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(get("/api/spaces/unread".into()).await["badgeCount"], 1);
    // Mark unread is clamped to the head and still needs access.
    assert_eq!(
        post(
            format!("/api/spaces/{space_external}/channels/nochannel123/read"),
            json!({"seq":"0","markUnread":true})
        )
        .await,
        StatusCode::NOT_FOUND
    );

    // DMs and threads move back the same way.
    let direct_message = send(&h, &alice, &dm, "Direct", None).await;
    let dm_read = format!("/api/dms/{dm}/read");
    assert_eq!(
        post(dm_read.clone(), json!({"seq":"999"})).await,
        StatusCode::NO_CONTENT
    );
    let badge = get("/api/spaces/unread".into()).await["badgeCount"].clone();
    let before_direct = (seq_of(direct_message).await - 1).to_string();
    assert_eq!(
        post(dm_read, json!({"seq": before_direct, "markUnread": true})).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        get("/api/spaces/unread".into()).await["badgeCount"],
        badge.as_i64().unwrap() + 1
    );
    let root = send(&h, &bob, &general, "My thread", None).await;
    let reply = send(&h, &alice, &general, "Reply", Some(&root)).await;
    let thread_read = format!("/api/chat/channels/{general}/messages/{root}/thread/read");
    let put = |body: Value| {
        let app = h.app.clone();
        let token = bob.token.clone();
        let path = thread_read.clone();
        async move { call(&app, "PUT", &path, Some(&token), None, body).await.0 }
    };
    assert_eq!(put(json!({"seq":"999"})).await, StatusCode::NO_CONTENT);
    assert_eq!(
        get(format!("/api/chat/channels/{general}/threads/unread")).await["threads"],
        json!([])
    );
    let before_reply = (seq_of(reply).await - 1).to_string();
    assert_eq!(
        put(json!({"seq": before_reply, "markUnread": true})).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        get(format!("/api/chat/channels/{general}/threads/unread")).await["threads"][0]["rootId"],
        root.as_str()
    );
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn message_links_resolve_only_for_readers_of_the_original(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let outsider = person(&pool, "outsider").await;
    let (space_id, space_external) = space(&pool, &alice, &[&bob]).await;
    let private = channel(&pool, space_id, "secret", true, &[&alice]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob]).await;
    let secret = send(&h, &alice, &private, "Secret plans", None).await;
    let open = send(&h, &alice, &general, "Hello all", None).await;
    let resolve = |channel: &str, message: &str, token: Option<String>| {
        let app = h.app.clone();
        let path = format!("/api/chat/message-links/{channel}/{message}");
        async move { call(&app, "GET", &path, token.as_deref(), None, Value::Null).await }
    };
    let (status, body) = resolve(&general, &open, Some(bob.token.clone())).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["spaceId"], space_external.as_str());
    assert_eq!(body["message"]["id"], open.as_str());
    assert_eq!(body["message"]["content"]["text"], "Hello all");
    // Without access, unknown and signed out all look the same and leak nothing.
    for (channel, message, token) in [
        (&private, &secret, Some(bob.token.clone())),
        (&general, &open, Some(outsider.token.clone())),
        (&general, &open, None),
        (&general, &secret, Some(bob.token.clone())),
    ] {
        let (status, body) = resolve(channel, message, token).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        assert!(!body.to_string().contains("Secret"), "{body}");
    }
    let (status, _) = resolve(&private, &secret, Some(alice.token.clone())).await;
    assert_eq!(status, StatusCode::OK);
}

// ---- Badge sync and draft sync ----------------------------------------------

async fn sync_badges(h: &Harness, pool: &PgPool) {
    // Skip the two-second burst window.
    sqlx::query("UPDATE public.notification_badge_syncs SET available_at=now() WHERE pending")
        .execute(pool)
        .await
        .unwrap();
    while badge::sync_pending(&h.workers).await.unwrap() {}
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn reads_elsewhere_refresh_phone_badges_once_per_change(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let (space_id, space_external) = space(&pool, &alice, &[&bob]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob]).await;
    // Bob: an iPhone, an Android phone, and a desktop that does the reading.
    register(&h, &bob, &bob.token, "apns", APNS_TOKEN).await;
    let (android, _) = session(&pool, bob.id).await;
    register(&h, &bob, &android, "fcm", "fcm:bob").await;
    let (desktop, _) = session(&pool, bob.id).await;
    sqlx::query("INSERT INTO public.notification_settings(user_id,mobile) VALUES($1,'always')")
        .bind(bob.id)
        .execute(&pool)
        .await
        .unwrap();

    let first = send(&h, &alice, &general, "one", None).await;
    expand(&h).await;
    deliver(&h).await;
    assert_eq!(h.apns.take()[0].body["aps"]["badge"], 1);
    assert_eq!(h.fcm.take().len(), 1);
    let seq: String =
        sqlx::query_scalar("SELECT channel_seq::text FROM public.messages WHERE external_id=$1")
            .bind(&first)
            .fetch_one(&pool)
            .await
            .unwrap();

    // Read on the desktop: both phones hear the new count, without an alert.
    let read = |seq: String| {
        let app = h.app.clone();
        let (desktop, space, channel) = (desktop.clone(), space_external.clone(), general.clone());
        async move {
            let (status, body) = call(
                &app,
                "POST",
                &format!("/api/spaces/{space}/channels/{channel}/read"),
                Some(&desktop),
                None,
                json!({"seq": seq}),
            )
            .await;
            assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        }
    };
    read(seq.clone()).await;
    sync_badges(&h, &pool).await;
    let apns = h.apns.take();
    assert_eq!(apns.len(), 1);
    assert_eq!(apns[0].path, format!("/3/device/{APNS_TOKEN}"));
    assert_eq!(
        apns[0].body,
        json!({"aps": {"badge": 0}, "kind": "badge.sync"})
    );
    assert_eq!(apns[0].headers["apns-priority"], "5");
    assert_eq!(apns[0].headers["apns-collapse-id"], "badge");
    assert_eq!(apns[0].headers["apns-push-type"], "alert");
    let fcm = h.fcm.take();
    assert_eq!(fcm.len(), 1);
    assert_eq!(
        fcm[0].body["message"]["data"],
        json!({"kind": "badge.sync", "badgeCount": "0"})
    );
    assert_eq!(fcm[0].body["message"]["token"], "fcm:bob");
    assert_eq!(fcm[0].body["message"]["android"]["collapse_key"], "badge");
    assert_eq!(fcm[0].body["message"]["android"]["priority"], "NORMAL");

    // Reading again changes nothing: phones already show 0.
    read(seq).await;
    sync_badges(&h, &pool).await;
    assert!(h.apns.take().is_empty());
    assert!(h.fcm.take().is_empty());

    // A new message, not delivered yet. The iPhone fetches its own count;
    // only the Android phone, last given 0, needs the refresh.
    send(&h, &alice, &general, "two", None).await;
    let (status, unread) = call(
        &h.app,
        "GET",
        "/api/spaces/unread",
        Some(&bob.token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(
        (status, unread["badgeCount"].clone()),
        (StatusCode::OK, json!(1))
    );
    badge::request(&pool, None, bob.id).await;
    sync_badges(&h, &pool).await;
    assert!(h.apns.take().is_empty());
    assert_eq!(h.fcm.take()[0].body["message"]["data"]["badgeCount"], "1");

    // A failed send retries; a logged-out phone is never refreshed.
    h.fcm.reply(503, json!({}), None);
    sqlx::query("UPDATE public.notification_devices SET revoked_at=now() WHERE transport='apns'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE public.notification_badge_syncs SET badge_count=7")
        .execute(&pool)
        .await
        .unwrap();
    badge::request(&pool, None, bob.id).await;
    sync_badges(&h, &pool).await;
    assert_eq!(h.fcm.take().len(), 1);
    let pending: Vec<(String, bool, i16)> = sqlx::query_as(
        "SELECT d.transport, b.pending, b.attempts FROM public.notification_badge_syncs b
         JOIN public.notification_devices d ON d.id=b.device_id ORDER BY d.transport",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        pending,
        vec![("apns".into(), false, 0), ("fcm".into(), true, 1)]
    );
    sync_badges(&h, &pool).await;
    assert_eq!(h.fcm.take()[0].body["message"]["data"]["badgeCount"], "1");
    assert!(h.apns.take().is_empty());
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn drafts_sync_between_sessions_and_follow_access(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let carol = person(&pool, "carol").await;
    let (space_id, _) = space(&pool, &alice, &[&bob]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob]).await;
    let secret = channel(&pool, space_id, "secret", true, &[&alice]).await;
    let dm = direct(&h, &alice, "bob").await;
    let root = send(&h, &alice, &general, "thread root", None).await;
    let (phone, _) = session(&pool, alice.id).await;
    let put = |token: String, body: Value| {
        let app = h.app.clone();
        async move { call(&app, "PUT", "/api/drafts", Some(&token), None, body).await }
    };
    let list = |token: String| {
        let app = h.app.clone();
        async move {
            let (status, body) =
                call(&app, "GET", "/api/drafts", Some(&token), None, Value::Null).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            body["drafts"].as_array().unwrap().clone()
        }
    };

    let mut feed = redis::Client::open(std::env::var("CHAT_TEST_VALKEY_URL").unwrap())
        .unwrap()
        .get_async_pubsub()
        .await
        .unwrap();
    feed.subscribe(crate::chat::PROFILE_TOPIC).await.unwrap();
    let (status, saved) = put(
        alice.token.clone(),
        json!({"channelId": general, "text": "half a thought"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["threadRootId"], Value::Null);
    let at = saved["updatedAt"].as_str().unwrap().to_owned();
    assert_eq!(at.len(), "2026-11-27T18:04:05.123456Z".len(), "{at}");
    let published: Value = loop {
        let message = tokio::time::timeout(Duration::from_secs(5), feed.on_message().next())
            .await
            .unwrap()
            .unwrap();
        let update: Value =
            serde_json::from_str(&message.get_payload::<String>().unwrap()).unwrap();
        // Tests share Valkey and their account ids repeat, so match the channel too.
        if update["event"]["type"] == "draft.updated"
            && update["audience"] == json!([alice.id])
            && update["event"]["draft"]["channelId"] == general.as_str()
        {
            break update;
        }
    };
    assert_eq!(published["event"]["draft"], saved);
    drop(feed);

    // The phone (another session) sees it; Bob does not.
    assert_eq!(list(phone.clone()).await, vec![saved.clone()]);
    assert!(list(bob.token.clone()).await.is_empty());

    // Thread replies and DMs are separate drafts of the same conversation key space.
    let (status, reply) = put(
        phone.clone(),
        json!({"channelId": general, "threadRootId": root, "text": "reply"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    let (status, _) = put(phone.clone(), json!({"channelId": dm, "text": "dm draft"})).await;
    assert_eq!(status, StatusCode::OK);
    // Updating replaces in place and moves the time forward; clearing keeps an empty row.
    let (_, cleared) = put(
        alice.token.clone(),
        json!({"channelId": general, "text": ""}),
    )
    .await;
    assert!(cleared["updatedAt"].as_str().unwrap() > at.as_str());
    let drafts = list(alice.token.clone()).await;
    let texts: Vec<(&str, &str)> = drafts
        .iter()
        .map(|d| {
            (
                d["threadRootId"].as_str().unwrap_or("-"),
                d["text"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        texts,
        vec![("-", ""), ("-", "dm draft"), (root.as_str(), "reply")]
    );

    // Access: unreadable channels, unknown roots and over-long text are refused.
    let (status, body) = put(bob.token.clone(), json!({"channelId": secret, "text": "x"})).await;
    assert_eq!(
        (status, body["error"].clone()),
        (StatusCode::NOT_FOUND, json!("conversation not found"))
    );
    let (status, _) = put(carol.token.clone(), json!({"channelId": dm, "text": "x"})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = put(
        alice.token.clone(),
        json!({"channelId": general, "threadRootId": "nosuchroot0000", "text": "x"}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, body) = put(
        alice.token.clone(),
        json!({"channelId": general, "text": "a".repeat(16_001)}),
    )
    .await;
    assert_eq!(
        (status, body["error"].clone()),
        (
            StatusCode::BAD_REQUEST,
            json!("draft must be at most 16000 characters")
        )
    );
    let (status, _) = put(
        alice.token.clone(),
        json!({"channelId": general, "text": "a".repeat(16_000)}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Bob's draft in general disappears from his list once he leaves the space.
    put(
        bob.token.clone(),
        json!({"channelId": general, "text": "bob's"}),
    )
    .await;
    assert_eq!(list(bob.token.clone()).await.len(), 1);
    sqlx::query("UPDATE public.space_members SET deleted_at=now() WHERE user_id=$1")
        .bind(bob.id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(list(bob.token.clone()).await.is_empty());
    let (status, _) = call(&h.app, "GET", "/api/drafts", None, None, Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn draft_files_sync_survive_cleanup_and_still_send(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let (space_id, _) = space(&pool, &alice, &[&bob]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob]).await;
    let random = channel(&pool, space_id, "random", false, &[&alice, &bob]).await;
    // Ready, unsent uploads: Alice's two in #general, one in #random, Bob's one.
    let upload = |owner: i64, channel: String, uploaded_ago: &'static str| {
        let pool = pool.clone();
        async move {
            let id = random_id(12);
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "INSERT INTO public.assets(external_id,owner_id,purpose,channel_id,kind,content_type,filename,byte_size,uploaded_at)
                 SELECT $1,$2,'attachment',id,'image','image/png','shot.png',10,now()-interval '{uploaded_ago}'
                 FROM public.channels WHERE external_id=$3"
            )))
            .bind(&id)
            .bind(owner)
            .bind(&channel)
            .execute(&pool)
            .await
            .unwrap();
            id
        }
    };
    let old = upload(alice.id, general.clone(), "30 hours").await;
    let fresh = upload(alice.id, general.clone(), "1 minute").await;
    let elsewhere = upload(alice.id, random.clone(), "1 minute").await;
    let bobs = upload(bob.id, general.clone(), "1 minute").await;
    let (phone, _) = session(&pool, alice.id).await;
    let put = |token: String, body: Value| {
        let app = h.app.clone();
        async move { call(&app, "PUT", "/api/drafts", Some(&token), None, body).await }
    };
    let ids = |draft: &Value| -> Vec<(String, bool)> {
        draft["attachments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| (f["id"].as_str().unwrap().to_owned(), f["spoiler"] == true))
            .collect()
    };

    // Only Alice's own files staged in #general are kept, in order, deduplicated.
    let (status, saved) = put(
        alice.token.clone(),
        json!({"channelId": general, "text": "look", "attachmentIds": [fresh, bobs, elsewhere, old, fresh],
               "spoilerAttachmentIds": [old, bobs]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(
        ids(&saved),
        vec![(fresh.clone(), false), (old.clone(), true)]
    );
    assert_eq!(saved["attachments"][0]["name"], "shot.png");
    assert_eq!(saved["attachments"][0]["kind"], "image");
    // The phone sees the files.
    let (_, listed) = call(
        &h.app,
        "GET",
        "/api/drafts",
        Some(&phone),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(ids(&listed["drafts"][0]), ids(&saved));
    // A text-only save (an older client) keeps them.
    let (_, kept) = put(
        phone.clone(),
        json!({"channelId": general, "text": "look at this"}),
    )
    .await;
    assert_eq!(ids(&kept), ids(&saved));
    let (status, _) = put(
        phone.clone(),
        json!({"channelId": general, "text": "", "attachmentIds": vec!["x"; 11]}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // The cleanup of unsent uploads past 24 hours keeps a drafted file.
    let unsent_old = upload(alice.id, general.clone(), "30 hours").await;
    let assets = crate::assets::Assets::new(
        pool.clone(),
        crate::assets::R2::new(
            "http://127.0.0.1:1".into(),
            "test".into(),
            "key".into(),
            "secret".into(),
        ),
        1 << 30,
    );
    let _ = crate::assets::purge(&assets).await;
    let deleted: Vec<String> = sqlx::query_scalar(
        "SELECT external_id FROM public.assets WHERE deleted_at IS NOT NULL ORDER BY external_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(deleted, vec![unsent_old]);

    // And it can still be sent; sending takes it out of the draft's list.
    let (status, message) = call(
        &h.app,
        "POST",
        &format!("/api/chat/channels/{general}/messages"),
        None,
        Some(&alice.chat),
        json!({"clientMessageId": Uuid::new_v4(), "text": "sent", "attachmentIds": [old]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{message}");
    let (_, listed) = call(
        &h.app,
        "GET",
        "/api/drafts",
        Some(&phone),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(ids(&listed["drafts"][0]), vec![(fresh.clone(), false)]);
    // Clearing the files releases them to the normal cleanup.
    let (_, cleared) = put(
        phone.clone(),
        json!({"channelId": general, "text": "", "attachmentIds": []}),
    )
    .await;
    assert!(ids(&cleared).is_empty());
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn scheduled_messages_send_once_when_due_and_show_time_zones(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let carol = person(&pool, "carol").await;
    let dave = person(&pool, "dave").await;
    let (space_id, _) = space(&pool, &alice, &[&bob, &carol, &dave]).await;
    let general = channel(
        &pool,
        space_id,
        "general",
        false,
        &[&alice, &bob, &carol, &dave],
    )
    .await;
    let secret = channel(&pool, space_id, "secret", true, &[&alice]).await;
    let dm = direct(&h, &alice, "bob").await;
    let chat = Chat::new(
        pool.clone(),
        redis::Client::open(std::env::var("CHAT_TEST_VALKEY_URL").unwrap()).unwrap(),
    );

    // Devices report IANA zones; abbreviations and unknown names are refused.
    for (who, zone) in [
        (&alice, "America/New_York"),
        (&bob, "Europe/Madrid"),
        (&dave, "Europe/Madrid"),
    ] {
        let (status, body) = call(
            &h.app,
            "PUT",
            "/api/account/time-zone",
            Some(&who.token),
            None,
            json!({"timeZone": zone}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    for zone in ["EST", "Mars/Olympus", "", "America/New_York; DROP"] {
        let (status, _) = call(
            &h.app,
            "PUT",
            "/api/account/time-zone",
            Some(&alice.token),
            None,
            json!({"timeZone": zone}),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{zone}");
    }

    // A DM names the recipient's zone; a channel counts everyone else's and
    // names one person per zone, alphabetically until someone posts.
    let zones = |channel: String| {
        let app = h.app.clone();
        let token = alice.token.clone();
        async move {
            let (status, body) = call(
                &app,
                "GET",
                &format!("/api/conversations/{channel}/time-zones"),
                Some(&token),
                None,
                Value::Null,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            body
        }
    };
    assert_eq!(
        zones(dm.clone()).await,
        json!({"recipient": {"name": "Bob", "timeZone": "Europe/Madrid", "paused": false},
               "zones": [{"timeZone": "Europe/Madrid", "members": 1, "example": "Bob"}], "unknown": 0})
    );
    assert_eq!(
        zones(general.clone()).await,
        json!({"recipient": null, "zones": [{"timeZone": "Europe/Madrid", "members": 2, "example": "Bob"}],
               "unknown": 1})
    );
    let (status, _) = call(
        &h.app,
        "GET",
        &format!("/api/conversations/{secret}/time-zones"),
        Some(&bob.token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let schedule = |who: &Person, channel: &str, body: Value| {
        let app = h.app.clone();
        let chat = who.chat.clone();
        let path = format!("/api/chat/channels/{channel}/scheduled");
        async move { call(&app, "POST", &path, None, Some(&chat), body).await }
    };
    let at = Utc::now() + TimeDelta::hours(3);
    let key = Uuid::new_v4();
    let body = json!({"clientMessageId": key, "text": "standup in 5", "sendAt": at.to_rfc3339(),
                      "timeZone": "Europe/Madrid"});
    let (status, first) = schedule(&alice, &general, body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["status"], "pending");
    assert_eq!(first["conversationName"], "general");
    assert_eq!(first["timeZone"], "Europe/Madrid");
    // Retrying returns the first; another author can't reuse the key.
    assert_eq!(schedule(&alice, &general, body.clone()).await.1, first);
    assert_eq!(schedule(&bob, &general, body).await.0, StatusCode::CONFLICT);
    // Checked like a send: no access, no text, past or too far ahead.
    for (channel, body, expected) in [
        (&secret, json!({"text": "x"}), StatusCode::NOT_FOUND),
        (&general, json!({"text": "  "}), StatusCode::BAD_REQUEST),
        (
            &general,
            json!({"text": "x", "sendAt": (Utc::now() - TimeDelta::hours(1)).to_rfc3339()}),
            StatusCode::BAD_REQUEST,
        ),
        (
            &general,
            json!({"text": "x", "sendAt": (Utc::now() + TimeDelta::days(366)).to_rfc3339()}),
            StatusCode::BAD_REQUEST,
        ),
        (
            &general,
            json!({"text": "x", "timeZone": "EST"}),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let mut request = json!({"clientMessageId": Uuid::new_v4(), "sendAt": at.to_rfc3339(),
                                 "timeZone": "America/New_York"});
        for (k, v) in body.as_object().unwrap() {
            request[k] = v.clone();
        }
        let (status, response) = schedule(&bob, channel, request).await;
        assert_eq!(status, expected, "{response}");
    }
    // Nothing was written by the checks.
    let (count,): (i64,) = sqlx::query_as("SELECT count(*) FROM public.messages")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);

    // A DM message and one to cancel.
    let (_, to_bob) = schedule(
        &alice,
        &dm,
        json!({"clientMessageId": Uuid::new_v4(), "text": "buenos días", "sendAt": at.to_rfc3339(),
               "timeZone": "Europe/Madrid"}),
    )
    .await;
    assert_eq!(to_bob["conversationName"], "Bob");
    // Bob's Do Not Disturb shows to Alice in their DM, so Send now can ask first.
    sqlx::query(
        "INSERT INTO public.notification_settings(user_id,paused_until) VALUES($1, now() + interval '1 hour')",
    )
    .bind(bob.id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(zones(dm.clone()).await["recipient"]["paused"], true);
    // Editing the text keeps the time, and is checked like a send.
    let edit = |id: &Value, body: Value| {
        let app = h.app.clone();
        let token = alice.token.clone();
        let path = format!("/api/scheduled-messages/{}", id.as_str().unwrap());
        async move { call(&app, "PATCH", &path, Some(&token), None, body).await }
    };
    let (status, edited) = edit(&to_bob["id"], json!({"text": "¡buenos días!"})).await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(
        (&edited["text"], &edited["sendAt"], &edited["status"]),
        (
            &json!("¡buenos días!"),
            &to_bob["sendAt"],
            &json!("pending")
        )
    );
    for body in [
        json!({"text": "  "}),
        json!({}),
        json!({"sendAt": at.to_rfc3339()}),
    ] {
        assert_eq!(edit(&to_bob["id"], body).await.0, StatusCode::BAD_REQUEST);
    }
    assert_eq!(
        edit(&to_bob["id"], json!({"text": "x"})).await.1["text"],
        "x"
    );
    assert_eq!(
        edit(&to_bob["id"], json!({"text": "buenos días"})).await.1["text"],
        "buenos días"
    );
    let (_, dropped) = schedule(
        &alice,
        &general,
        json!({"clientMessageId": Uuid::new_v4(), "text": "never mind", "sendAt": at.to_rfc3339(),
               "timeZone": "America/New_York"}),
    )
    .await;
    let (status, canceled) = call(
        &h.app,
        "DELETE",
        &format!(
            "/api/scheduled-messages/{}",
            dropped["id"].as_str().unwrap()
        ),
        Some(&alice.token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(
        (status, canceled["status"].clone()),
        (StatusCode::OK, json!("canceled"))
    );
    // Bob can't cancel Alice's.
    let (status, _) = call(
        &h.app,
        "DELETE",
        &format!("/api/scheduled-messages/{}", first["id"].as_str().unwrap()),
        Some(&bob.token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, listed) = call(
        &h.app,
        "GET",
        "/api/scheduled-messages",
        Some(&alice.token),
        None,
        Value::Null,
    )
    .await;
    let ids: Vec<&str> = listed["scheduled"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 2, "{listed}");
    assert!(!ids.contains(&dropped["id"].as_str().unwrap()));

    // Nothing is due yet.
    assert!(!crate::scheduled::send_due(&chat).await.unwrap());

    // Reschedule to now: it sends, once, even after the device signs out.
    let (status, moved) = call(
        &h.app,
        "PATCH",
        &format!("/api/scheduled-messages/{}", first["id"].as_str().unwrap()),
        Some(&alice.token),
        None,
        json!({"sendAt": Utc::now().to_rfc3339(), "timeZone": "America/New_York"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{moved}");
    sqlx::query("UPDATE public.chat_sessions SET expires_at=now() WHERE user_id=$1")
        .bind(alice.id)
        .execute(&pool)
        .await
        .unwrap();
    // Bob blocks Alice before her DM is due: it fails with the reason.
    sqlx::query("INSERT INTO public.user_blocks (blocker_id,blocked_id) VALUES ($1,$2)")
        .bind(bob.id)
        .bind(alice.id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE public.scheduled_messages SET send_at=now() - interval '1 second' WHERE external_id=$1")
        .bind(to_bob["id"].as_str().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    assert!(crate::scheduled::send_due(&chat).await.unwrap());
    assert!(crate::scheduled::send_due(&chat).await.unwrap());
    assert!(!crate::scheduled::send_due(&chat).await.unwrap());

    let rows: Vec<(String, String, Option<String>, bool)> = sqlx::query_as(
        "SELECT text, status, failure, message_id IS NOT NULL FROM public.scheduled_messages ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows[0], ("standup in 5".into(), "sent".into(), None, true));
    assert_eq!(rows[1].1, "failed");
    assert!(rows[1].2.is_some());
    assert_eq!(rows[2].1, "canceled");
    let sent: Vec<(String, String)> = sqlx::query_as(
        "SELECT m.payload->'content'->>'text', m.payload->'author'->>'name' FROM public.messages m
         JOIN public.channel_events e ON e.channel_id=m.channel_id AND e.seq=m.channel_seq",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(sent, vec![("standup in 5".into(), "Alice".into())]);
    // The failed one stays listed for Alice to fix; the sent one leaves the list.
    let (_, listed) = call(
        &h.app,
        "GET",
        "/api/scheduled-messages",
        Some(&alice.token),
        None,
        Value::Null,
    )
    .await;
    let statuses: Vec<&str> = listed["scheduled"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["status"].as_str().unwrap())
        .collect();
    assert_eq!(statuses, vec!["failed"]);

    // Whoever in a zone posted most recently becomes its example.
    send(&h, &dave, &general, "morning from Madrid", None).await;
    assert_eq!(
        zones(general.clone()).await["zones"],
        json!([{"timeZone": "Europe/Madrid", "members": 2, "example": "Dave"}])
    );
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn scheduled_replies_and_forwards_send_as_replies_and_forwards(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let (space_id, _) = space(&pool, &alice, &[&bob]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob]).await;
    let random = channel(&pool, space_id, "random", false, &[&alice, &bob]).await;
    let chat = Chat::new(
        pool.clone(),
        redis::Client::open(std::env::var("CHAT_TEST_VALKEY_URL").unwrap()).unwrap(),
    );
    let question = send(&h, &bob, &general, "lunch?", None).await;
    let doomed = send(&h, &bob, &general, "soon deleted", None).await;
    let at = (Utc::now() + TimeDelta::hours(1)).to_rfc3339();
    let schedule = |channel: &str, extra: Value| {
        let app = h.app.clone();
        let chat = alice.chat.clone();
        let path = format!("/api/chat/channels/{channel}/scheduled");
        let mut body = json!({"clientMessageId": Uuid::new_v4(), "text": "", "sendAt": at,
                              "timeZone": "America/New_York"});
        for (k, v) in extra.as_object().unwrap() {
            body[k] = v.clone();
        }
        async move { call(&app, "POST", &path, None, Some(&chat), body).await }
    };

    let (status, reply) = schedule(&general, json!({"text": "yes!", "replyToId": question})).await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    assert_eq!(
        reply["replyTo"],
        json!({"id": question, "authorName": "Bob"})
    );
    let forward_of = json!({"sourceChannelId": general, "sourceMessageId": question});
    let (status, forward) =
        schedule(&random, json!({"text": "see this", "forward": forward_of})).await;
    assert_eq!(status, StatusCode::OK, "{forward}");
    assert_eq!(
        forward["forward"],
        json!({"channelId": general, "messageId": question, "authorName": "Bob"})
    );
    let (status, orphan) = schedule(&general, json!({"text": "ok", "replyToId": doomed})).await;
    assert_eq!(status, StatusCode::OK, "{orphan}");
    // Checked like a send or a forward now.
    for (channel, extra, expected) in [
        (
            &general,
            json!({"text": "x", "replyToId": "missing"}),
            StatusCode::NOT_FOUND,
        ),
        (
            &random,
            json!({"forward": {"sourceChannelId": general, "sourceMessageId": "missing"}}),
            StatusCode::NOT_FOUND,
        ),
        (
            &random,
            json!({"forward": forward_of, "replyToId": question}),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let (status, body) = schedule(channel, extra).await;
        assert_eq!(status, expected, "{body}");
    }

    // The replied-to message is deleted before its reply is due: a plain message.
    sqlx::query("UPDATE public.messages SET deleted_at=now() WHERE external_id=$1")
        .bind(&doomed)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE public.scheduled_messages SET send_at=now() - interval '1 second'")
        .execute(&pool)
        .await
        .unwrap();
    for _ in 0..3 {
        assert!(crate::scheduled::send_due(&chat).await.unwrap());
    }
    assert!(!crate::scheduled::send_due(&chat).await.unwrap());
    let sent: Vec<(String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT sm.status, m.payload->'replyTo'->>'id', src.external_id
         FROM public.scheduled_messages sm JOIN public.messages m ON m.id=sm.message_id
         LEFT JOIN public.messages src ON src.id=m.forward_source_id ORDER BY sm.id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        sent,
        vec![
            ("sent".into(), Some(question.clone()), None),
            ("sent".into(), None, Some(question.clone())),
            ("sent".into(), None, None),
        ]
    );
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn scheduled_messages_wait_for_the_authors_earlier_one_in_that_conversation(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let (space_id, _) = space(&pool, &alice, &[&bob]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob]).await;
    let random = channel(&pool, space_id, "random", false, &[&alice, &bob]).await;
    let chat = Chat::new(
        pool.clone(),
        redis::Client::open(std::env::var("CHAT_TEST_VALKEY_URL").unwrap()).unwrap(),
    );
    let at = (Utc::now() + TimeDelta::hours(1)).to_rfc3339();
    for (who, channel, text) in [
        (&alice, &general, "first"),
        (&alice, &general, "second"),
        (&alice, &random, "elsewhere"),
        (&bob, &general, "bob's"),
    ] {
        let path = format!("/api/chat/channels/{channel}/scheduled");
        let body = json!({"clientMessageId": Uuid::new_v4(), "text": text, "sendAt": at,
                          "timeZone": "America/New_York"});
        let (status, item) = call(&h.app, "POST", &path, None, Some(&who.chat), body).await;
        assert_eq!(status, StatusCode::OK, "{item}");
    }
    // All are due, but Alice's first in general is retrying after a busy send.
    sqlx::query("UPDATE public.scheduled_messages SET send_at=now() - interval '1 minute'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE public.scheduled_messages SET attempts=1, retry_at=now() + interval '1 minute'
         WHERE text='first'",
    )
    .execute(&pool)
    .await
    .unwrap();
    while crate::scheduled::send_due(&chat).await.unwrap() {}
    let status = |text: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, String>(
                "SELECT status FROM public.scheduled_messages WHERE text=$1",
            )
            .bind(text)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    assert_eq!(status("first").await, "pending");
    assert_eq!(status("second").await, "pending", "must not overtake first");
    assert_eq!(status("elsewhere").await, "sent");
    assert_eq!(status("bob's").await, "sent");

    // Once the retry goes out, the second follows it in channel order.
    sqlx::query("UPDATE public.scheduled_messages SET retry_at=now() WHERE text='first'")
        .execute(&pool)
        .await
        .unwrap();
    while crate::scheduled::send_due(&chat).await.unwrap() {}
    let order: Vec<String> = sqlx::query_scalar(
        "SELECT sm.text FROM public.scheduled_messages sm JOIN public.messages m ON m.id=sm.message_id
         WHERE sm.user_id=$1 AND sm.text IN ('first','second') ORDER BY m.channel_seq",
    )
    .bind(alice.id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(order, vec!["first", "second"]);
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn scheduled_bursts_in_one_channel_send_on_time_one_sender_per_channel(pool: PgPool) {
    let h = harness(&pool).await;
    let mut people = Vec::new();
    for name in ["alice", "bob", "carol", "dan", "erin"] {
        people.push(person(&pool, name).await);
    }
    let members: Vec<&Person> = people.iter().skip(1).collect();
    let (space_id, _) = space(&pool, &people[0], &members).await;
    let all: Vec<&Person> = people.iter().collect();
    let general = channel(&pool, space_id, "general", false, &all).await;
    let random = channel(&pool, space_id, "random", false, &all).await;
    let chat = Chat::new(
        pool.clone(),
        redis::Client::open(std::env::var("CHAT_TEST_VALKEY_URL").unwrap()).unwrap(),
    );
    let at = (Utc::now() + TimeDelta::hours(1)).to_rfc3339();
    let schedule = |who: &Person, channel: &str, text: String| {
        let app = h.app.clone();
        let token = who.chat.clone();
        let path = format!("/api/chat/channels/{channel}/scheduled");
        let body = json!({"clientMessageId": Uuid::new_v4(), "text": text, "sendAt": at,
                          "timeZone": "America/New_York"});
        async move { call(&app, "POST", &path, None, Some(&token), body).await }
    };
    // 150 for the same minute: past the channel's 120 a minute and each
    // author's 30, which live sends would refuse.
    for who in &people {
        for i in 0..30 {
            let (status, body) = schedule(who, &general, format!("{i}")).await;
            assert_eq!(status, StatusCode::OK, "{body}");
        }
    }
    // An author's pace is capped when scheduling instead.
    let (status, _) = schedule(&people[0], &general, "one too many".into()).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let (status, body) = schedule(&people[0], &random, "elsewhere".into()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    sqlx::query("UPDATE public.scheduled_messages SET send_at=now() - interval '1 second'")
        .execute(&pool)
        .await
        .unwrap();

    // While another sender owns general, this one sends in random instead.
    let general_id: i64 = sqlx::query_scalar("SELECT id FROM public.channels WHERE external_id=$1")
        .bind(&general)
        .fetch_one(&pool)
        .await
        .unwrap();
    let mut other = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(731906, hashtext($1::text))")
        .bind(general_id)
        .execute(&mut *other)
        .await
        .unwrap();
    assert!(crate::scheduled::send_due(&chat).await.unwrap());
    assert!(!crate::scheduled::send_due(&chat).await.unwrap());
    other.rollback().await.unwrap();
    let elsewhere: String =
        sqlx::query_scalar("SELECT status FROM public.scheduled_messages WHERE text='elsewhere'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(elsewhere, "sent");

    // Two senders drain the burst with no retries or failures.
    let drain = || {
        let chat = chat.clone();
        async move { while crate::scheduled::send_due(&chat).await.unwrap() {} }
    };
    tokio::join!(drain(), drain());
    let (sent, retried): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE status='sent'), count(*) FILTER (WHERE attempts>0)
         FROM public.scheduled_messages",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((sent, retried), (151, 0));
    // Each author's messages arrive in the order they were scheduled.
    let out_of_order: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM (
           SELECT sm.id, lag(sm.id) OVER (PARTITION BY sm.user_id ORDER BY m.channel_seq) AS prev
           FROM public.scheduled_messages sm JOIN public.messages m ON m.id=sm.message_id
           WHERE sm.channel_id=$1) o WHERE o.prev > o.id",
    )
    .bind(general_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(out_of_order, 0);
    // The burst doesn't count toward the live budgets: people can still type.
    send(&h, &people[0], &general, "still here", None).await;
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn web_push_encrypts_to_closed_browsers_and_waits_out_open_tabs(pool: PgPool) {
    let mut h = harness(&pool).await;
    let (base, browser) = mock().await;
    let (vapid, vapid_public) = testing::p8();
    h.workers.push = Push::with_providers(Providers {
        web_push: Some(webpush::WebPush::new(&vapid, "mailto:push@caper.chat").unwrap()),
        ..Providers::default()
    });
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let (space_id, _) = space(&pool, &alice, &[&bob]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob]).await;
    // Registration accepts only real push services, so the mock is stored directly.
    let (private, p256dh, auth) = webpush::testing::subscription();
    sqlx::query(
        "INSERT INTO public.notification_devices (user_id,account_session_hash,transport,address,web_push_p256dh,web_push_auth)
         VALUES ($1,$2,'webPush',$3,$4,$5)",
    )
    .bind(bob.id)
    .bind(&bob.hash)
    .bind(format!("{base}/push/bob"))
    .bind(&p256dh)
    .bind(&auth)
    .execute(&pool)
    .await
    .unwrap();

    // No Caper tab of Bob's browser is open: the push goes out now.
    let message = send(&h, &alice, &general, "lunch?", None).await;
    expand(&h).await;
    deliver(&h).await;
    let requests = browser.take();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.path, "/push/bob");
    assert_eq!(request.headers["content-encoding"], "aes128gcm");
    assert_eq!(request.headers["ttl"], "86400");
    assert_eq!(request.headers["urgency"], "high");
    assert_eq!(request.headers["topic"], message.as_str());
    let authorization = request.headers["authorization"].to_str().unwrap();
    let (jwt, key) = authorization
        .strip_prefix("vapid t=")
        .and_then(|rest| rest.split_once(", k="))
        .unwrap();
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    assert_eq!(key, URL_SAFE_NO_PAD.encode(&vapid_public));
    let (_, claims) = testing::verify(jwt, &vapid_public, true).unwrap();
    assert_eq!(claims["aud"], base.as_str());
    assert_eq!(claims["sub"], "mailto:push@caper.chat");
    let plain = webpush::testing::decrypt(&request.raw, &private, &p256dh, &auth).unwrap();
    let payload: Value = serde_json::from_slice(&plain).unwrap();
    assert_eq!(payload["kind"], "channel.message");
    assert_eq!(payload["title"], "Alice · #general (Studio)");
    assert_eq!(payload["body"], "lunch?");
    assert_eq!(payload["messageId"], message.as_str());
    assert_eq!(payload["accountId"], bob.external_id.as_str());
    assert_eq!(payload["channelId"], general.as_str());

    // An idle tab of the same browser session shows the feed's alert: the
    // push waits a minute, then is dropped while that tab is still open.
    let connection = presence::connection_id(Some(&bob.hash));
    h.presence
        .renew(&bob.external_id, &connection, 3_600_000)
        .await
        .unwrap();
    let in_tab = send(&h, &alice, &general, "still there?", None).await;
    expand(&h).await;
    deliver(&h).await;
    assert!(browser.take().is_empty());
    let state = || async {
        sqlx::query_as::<_, (bool, bool, Option<String>)>(
            "SELECT d.held, d.abandoned_at IS NOT NULL, d.last_error FROM public.notification_deliveries d
             JOIN public.notifications n ON n.id=d.notification_id JOIN public.messages m ON m.id=n.message_id
             WHERE m.external_id=$1",
        )
        .bind(&in_tab)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    assert_eq!(state().await, (true, false, None));
    sqlx::query("UPDATE public.notification_deliveries SET available_at=now()")
        .execute(&pool)
        .await
        .unwrap();
    deliver(&h).await;
    assert!(browser.take().is_empty());
    assert_eq!(state().await, (true, true, Some("open in a tab".into())));

    // The tab closed during the hold: the push goes out when it comes due.
    let closed = send(&h, &alice, &general, "gone?", None).await;
    expand(&h).await;
    deliver(&h).await;
    assert!(browser.take().is_empty());
    clear_presence(&bob).await;
    sqlx::query("UPDATE public.notification_deliveries SET available_at=now() WHERE delivered_at IS NULL AND abandoned_at IS NULL")
        .execute(&pool)
        .await
        .unwrap();
    deliver(&h).await;
    let requests = browser.take();
    assert_eq!(requests.len(), 1);
    let plain = webpush::testing::decrypt(&requests[0].raw, &private, &p256dh, &auth).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&plain).unwrap()["messageId"],
        closed.as_str()
    );

    // A browser that unsubscribed answers 410: the device is revoked.
    browser.reply(410, json!({}), None);
    send(&h, &alice, &general, "hello?", None).await;
    expand(&h).await;
    deliver(&h).await;
    assert_eq!(browser.take().len(), 1);
    let revoked: Option<String> = sqlx::query_scalar(
        "SELECT revoked_reason FROM public.notification_devices WHERE user_id=$1",
    )
    .bind(bob.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(revoked.as_deref(), Some("webpush 410"));
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn mac_push_is_dropped_while_that_macs_app_is_running(pool: PgPool) {
    let h = harness(&pool).await;
    let alice = person(&pool, "alice").await;
    let bob = person(&pool, "bob").await;
    let (space_id, _) = space(&pool, &alice, &[&bob]).await;
    let general = channel(&pool, space_id, "general", false, &[&alice, &bob]).await;
    let mac_token = "ab".repeat(32);
    let (status, body) = post_device(
        &h.app,
        &bob.token,
        json!({"platform": "apns", "token": mac_token, "appId": "chat.caper.macos"}),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    // An iPhone on another sign-in session.
    let (phone, _) = session(&pool, bob.id).await;
    let (status, body) = post_device(
        &h.app,
        &phone,
        json!({"platform": "apns", "token": APNS_TOKEN, "appId": "chat.caper.ios"}),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    // Caper runs on the Mac, idle for longer than the presence timeout: the
    // feed shows the alert there, so only the iPhone gets a push.
    h.presence
        .renew(
            &bob.external_id,
            &presence::connection_id(Some(&bob.hash)),
            3_600_000,
        )
        .await
        .unwrap();
    send(&h, &alice, &general, "while running", None).await;
    expand(&h).await;
    deliver(&h).await;
    let sent = h.apns.take();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].path, format!("/3/device/{APNS_TOKEN}"));
    assert_eq!(sent[0].headers["apns-topic"], "chat.caper.ios");
    let reason: String = sqlx::query_scalar(
        "SELECT d.last_error FROM public.notification_deliveries d
         JOIN public.notification_devices dev ON dev.id=d.device_id WHERE dev.address=$1",
    )
    .bind(&mac_token)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(reason, "app running");

    // Quit: the Mac gets the next one under its own topic.
    clear_presence(&bob).await;
    send(&h, &alice, &general, "after quit", None).await;
    expand(&h).await;
    deliver(&h).await;
    let mut topics: Vec<_> = h
        .apns
        .take()
        .iter()
        .map(|r| {
            (
                r.path.clone(),
                r.headers["apns-topic"].to_str().unwrap().to_owned(),
            )
        })
        .collect();
    topics.sort();
    assert_eq!(
        topics,
        [
            (
                format!("/3/device/{APNS_TOKEN}"),
                "chat.caper.ios".to_owned()
            ),
            (
                format!("/3/device/{mac_token}"),
                "chat.caper.macos".to_owned()
            ),
        ]
    );
}
