use super::*;
use crate::{Cloudflare, Config, gateway, spaces::channel_access};
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use sha2::{Digest, Sha256};
use std::{future::IntoFuture, sync::Arc, time::Duration};
use tower::ServiceExt;
use uuid::Uuid;

/// A replayed message and the `ready` checkpoint after it.
async fn replay(socket: &mut gateway::testing::Socket) -> [Value; 2] {
    let message = gateway::testing::chat_event(socket, Duration::from_secs(6)).await;
    let ready = gateway::testing::chat_event(socket, Duration::from_secs(6)).await;
    [message, ready]
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL"]
async fn unread_counts_messages_not_activity_or_own_messages(pool: PgPool) {
    let mut users = Vec::new();
    let mut sessions = Vec::new();
    for name in ["reader", "sender"] {
        let user: i64 = sqlx::query_scalar(
            "INSERT INTO users (external_id,username,display_name) VALUES ($1,$2,$2) RETURNING id",
        )
        .bind(random_id(12))
        .bind(name)
        .fetch_one(&pool)
        .await
        .unwrap();
        let session: i64 = sqlx::query_scalar(
            "INSERT INTO chat_sessions (external_id,token_hash,user_id,name) VALUES ($1,$2,$3,$4) RETURNING id",
        ).bind(random_id(12)).bind(name.as_bytes()).bind(user).bind(name).fetch_one(&pool).await.unwrap();
        users.push(user);
        sessions.push(session);
    }
    let id = create_conversation(&pool, None, users[0], "sender")
        .await
        .unwrap();
    let channel: i64 = sqlx::query_scalar("SELECT id FROM channels WHERE external_id=$1")
        .bind(&id)
        .fetch_one(&pool)
        .await
        .unwrap();
    // Sparse sequences represent other events between messages. Only 4 and 9
    // are unread incoming timeline messages; 9 is a broadcast thread reply.
    let mut root = None;
    for (seq, author, deleted, threaded, broadcast) in [
        (1_i64, 1, false, false, false),
        (4, 1, false, false, false),
        (5, 0, false, false, false),
        (6, 1, true, false, false),
        (8, 1, false, true, false),
        (9, 1, false, true, true),
    ] {
        let message: i64 = sqlx::query_scalar(
            "INSERT INTO messages (external_id,channel_id,session_id,user_id,client_message_id,request_hash,channel_seq,payload,deleted_at,thread_root_id,broadcast)
             VALUES ($1,$2,$3,$4,$5,$6,$7,'{}',CASE WHEN $8 THEN now() END,$9,$10) RETURNING id",
        ).bind(random_id(12)).bind(channel).bind(sessions[author]).bind(users[author]).bind(Uuid::new_v4())
            .bind(b"fixture".as_slice()).bind(seq).bind(deleted).bind(if threaded { root } else { None })
            .bind(broadcast).fetch_one(&pool).await.unwrap();
        if root.is_none() {
            root = Some(message);
        }
    }
    sqlx::query("UPDATE channels SET last_seq=12 WHERE id=$1")
        .bind(channel)
        .execute(&pool)
        .await
        .unwrap();
    mark_read(&pool, users[0], &id, 1, false).await.unwrap();
    let mut config = Config::test(false);
    config.auth_fixture = false;
    let app = crate::app(AppState::with_database(
        config,
        Arc::new(Cloudflare::new()),
        Some(pool.clone()),
    ));
    sqlx::query("INSERT INTO account_sessions (token_hash,user_id,expires_at) VALUES ($1,$2,now()+interval '1 day')")
        .bind(Sha256::digest(b"reader-token").to_vec()).bind(users[0]).execute(&pool).await.unwrap();
    // Pending requests do not count. Acceptance exposes the actual count.
    assert_eq!(
        request(
            &app,
            "GET",
            "/api/dms",
            Some("reader-token"),
            None,
            Value::Null
        )
        .await
        .1["conversations"][0]["unreadCount"],
        0
    );
    sqlx::query("UPDATE direct_conversations SET accepted_at=now() WHERE channel_id=$1")
        .bind(channel)
        .execute(&pool)
        .await
        .unwrap();
    let listed = request(
        &app,
        "GET",
        "/api/dms",
        Some("reader-token"),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(listed.0, StatusCode::OK);
    assert_eq!(listed.1["conversations"][0]["unreadCount"], 2);
    mark_read(&pool, users[0], &id, 4, false).await.unwrap();
    assert_eq!(
        conversations(&pool, users[0], false).await.unwrap()[0]["unreadCount"],
        1
    );
    sqlx::query("INSERT INTO user_blocks (blocker_id,blocked_id) VALUES ($1,$2)")
        .bind(users[0])
        .bind(users[1])
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        conversations(&pool, users[0], false).await.unwrap()[0]["unreadCount"],
        0
    );
    sqlx::query("UPDATE user_blocks SET deleted_at=now() WHERE blocker_id=$1")
        .bind(users[0])
        .execute(&pool)
        .await
        .unwrap();
    mark_read(&pool, users[0], &id, 9, false).await.unwrap();
    assert_eq!(
        conversations(&pool, users[0], false).await.unwrap()[0]["unreadCount"],
        0
    );
}

async fn request(
    app: &Router,
    method: &str,
    path: &str,
    account: Option<&str>,
    sender: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json");
    if let Some(account) = account {
        request = request.header("authorization", format!("Bearer {account}"));
    }
    if let Some(sender) = sender {
        request = request.header("x-caper-chat-token", sender);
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

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn two_person_privacy_durability_read_cursors_and_gateway_replay(pool: PgPool) {
    let mut users = Vec::new();
    for name in ["alice", "bob", "outsider"] {
        let user: i64 = sqlx::query_scalar(
            "INSERT INTO users (external_id,username,display_name) VALUES ($1,$2,$2) RETURNING id",
        )
        .bind(random_id(12))
        .bind(name)
        .fetch_one(&pool)
        .await
        .unwrap();
        let account = Sha256::digest(name.as_bytes()).to_vec();
        sqlx::query("INSERT INTO account_sessions (token_hash,user_id,expires_at) VALUES ($1,$2,now()+interval '1 day')")
            .bind(&account).bind(user).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO chat_sessions (external_id,token_hash,user_id,account_session_hash,name) VALUES ($1,$2,$3,$4,$5)")
            .bind(random_id(12)).bind(Sha256::digest(format!("chat-{name}").as_bytes()).to_vec()).bind(user).bind(account).bind(name).execute(&pool).await.unwrap();
        users.push(user);
    }
    let chat = chat::Chat::new(
        pool.clone(),
        redis::Client::open(std::env::var("CHAT_TEST_VALKEY_URL").unwrap()).unwrap(),
    );
    let mut config = Config::test(false);
    config.auth_fixture = false;
    let mut state =
        AppState::with_database(config, Arc::new(Cloudflare::new()), Some(pool.clone()));
    state.chat = Some(chat.clone());
    let app = crate::app(state);
    assert_eq!(
        request(&app, "GET", "/api/dms", None, None, Value::Null)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(
            &app,
            "GET",
            "/api/push/config",
            Some("alice"),
            None,
            Value::Null
        )
        .await,
        (StatusCode::OK, json!({"platforms":[]})),
    );
    // With notifications off no platform is advertised, so registration is
    // refused; unregistering stays idempotent.
    for (method, expected) in [
        ("POST", StatusCode::BAD_REQUEST),
        ("DELETE", StatusCode::NO_CONTENT),
    ] {
        assert_eq!(
            request(
                &app,
                method,
                "/api/push/devices",
                Some("alice"),
                None,
                json!({"platform":"fcm","token":"test-device"}),
            )
            .await
            .0,
            expected,
        );
    }
    let (notes, reopened) = tokio::join!(
        create_conversation(&pool, None, users[0], "alice"),
        create_conversation(&pool, None, users[0], " @ALICE ")
    );
    let notes = notes.unwrap();
    assert_eq!(
        notes,
        reopened.unwrap(),
        "concurrent self creation is canonical"
    );
    let listed = conversations(&pool, users[0], false).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["peer"]["username"], "alice");
    let notes_path = format!("/api/chat/channels/{notes}/messages");
    let note = request(
        &app,
        "POST",
        &notes_path,
        None,
        Some("chat-alice"),
        json!({"clientMessageId":Uuid::new_v4(),"text":"A private reminder to myself"}),
    )
    .await;
    assert_eq!(note.0, StatusCode::OK);
    let history = request(&app, "GET", &notes_path, Some("alice"), None, Value::Null).await;
    assert_eq!(history.0, StatusCode::OK);
    assert_eq!(history.1["channel"]["direct"], true);
    assert_eq!(history.1["channel"]["name"], "alice");
    assert_eq!(
        history.1["messages"][0]["content"]["text"],
        "A private reminder to myself"
    );
    for other in ["bob", "outsider"] {
        assert_eq!(
            request(&app, "GET", &notes_path, Some(other), None, Value::Null)
                .await
                .0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            request(
                &app,
                "POST",
                &notes_path,
                None,
                Some(&format!("chat-{other}")),
                json!({"clientMessageId":Uuid::new_v4(),"text":"not my notes"})
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
    }
    // Account messages enqueue one notification job each; expansion (see
    // push::tests) decides that notes notify nobody.
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM notification_jobs")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1,
    );
    mark_read(&pool, users[0], &notes, 99, false).await.unwrap();
    mark_read(&pool, users[0], &notes, 0, false).await.unwrap();
    assert_eq!(
        conversations(&pool, users[0], false).await.unwrap()[0]["readSeq"],
        "1"
    );
    assert!(mark_read(&pool, users[1], &notes, 1, false).await.is_err());
    assert!(
        create_conversation(&pool, None, users[0], "missing")
            .await
            .is_err()
    );
    let (one, other) = tokio::join!(
        create_conversation(&pool, None, users[0], " @BOB "),
        create_conversation(&pool, None, users[1], "alice")
    );
    let id = one.unwrap();
    assert_eq!(id, other.unwrap());
    assert_eq!(
        conversations(&pool, users[0], false).await.unwrap()[0]["peer"]["username"],
        "bob"
    );
    assert_eq!(
        conversations(&pool, users[1], false).await.unwrap()[0]["peer"]["username"],
        "alice"
    );
    assert!(
        conversations(&pool, users[2], false)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        channel_access(&pool, &id, Some(users[0]))
            .await
            .unwrap()
            .space_id
            .is_none()
    );
    assert_eq!(
        channel_access(&pool, &id, Some(users[2]))
            .await
            .unwrap_err()
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM channel_joins")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0,
        "DM participants do not join space channels",
    );
    for (sender, expected) in [
        ("chat-alice", StatusCode::NO_CONTENT),
        ("chat-bob", StatusCode::NO_CONTENT),
        ("chat-outsider", StatusCode::NOT_FOUND),
    ] {
        assert_eq!(
            request(
                &app,
                "POST",
                &format!("/api/chat/channels/{id}/typing"),
                None,
                Some(sender),
                json!({"typing":true}),
            )
            .await
            .0,
            expected,
        );
    }
    let path = format!("/api/chat/channels/{id}/messages");
    assert_eq!(
        request(&app, "GET", &path, Some("outsider"), None, Value::Null)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    // The pair's DM holds their call; nobody else reaches its voice room.
    for (account, expected) in [
        ("alice", StatusCode::OK),
        ("outsider", StatusCode::NOT_FOUND),
    ] {
        assert_eq!(
            request(
                &app,
                "GET",
                &format!("/api/channels/{id}/media/status"),
                Some(account),
                None,
                Value::Null
            )
            .await
            .0,
            expected
        );
    }
    let body = json!({"clientMessageId":Uuid::new_v4(),"text":"Only Alice and Bob 🙂"});
    assert_eq!(
        request(
            &app,
            "POST",
            &path,
            None,
            Some("chat-outsider"),
            body.clone()
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let (first, retry) = tokio::join!(
        request(&app, "POST", &path, None, Some("chat-alice"), body.clone()),
        request(&app, "POST", &path, None, Some("chat-alice"), body.clone())
    );
    assert_eq!(first.0, StatusCode::OK);
    assert_eq!(first, retry);
    assert_eq!(first.1["seq"], "1");
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM notification_jobs")
            .fetch_one(&pool)
            .await
            .unwrap(),
        2,
        "a retried send enqueues its notification job once",
    );
    let history = request(&app, "GET", &path, Some("bob"), None, Value::Null)
        .await
        .1;
    assert_eq!(history["channel"]["direct"], true);
    assert_eq!(history["channel"]["name"], "alice");
    assert_eq!(history["space"]["id"], "");
    assert_eq!(
        history["messages"][0]["content"]["text"],
        "Only Alice and Bob 🙂"
    );
    mark_read(&pool, users[1], &id, 999, false).await.unwrap();
    mark_read(&pool, users[1], &id, 0, false).await.unwrap();
    assert_eq!(
        conversations(&pool, users[1], false).await.unwrap()[0]["readSeq"],
        "1"
    );
    assert!(mark_read(&pool, users[2], &id, 1, false).await.is_err());
    sqlx::query("ALTER TABLE channel_events ADD CONSTRAINT reject_dm CHECK (seq<2)")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        request(
            &app,
            "POST",
            &path,
            None,
            Some("chat-bob"),
            json!({"clientMessageId":Uuid::new_v4(),"text":"must roll back"})
        )
        .await
        .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        sqlx::query_as::<_, (i64, i64, i64)>(
            "SELECT (SELECT count(*) FROM messages),
                    (SELECT count(*) FROM channel_events),
                    (SELECT count(*) FROM notification_jobs)",
        )
        .fetch_one(&pool)
        .await
        .unwrap(),
        (2, 2, 2),
        "only the earlier note and peer message remain after a failed outbox insert, with one notification job each",
    );
    sqlx::query("ALTER TABLE channel_events DROP CONSTRAINT reject_dm")
        .execute(&pool)
        .await
        .unwrap();

    let gateway = gateway::Gateway::new(chat);
    gateway.start();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server =
        tokio::spawn(axum::serve(listener, gateway::router(gateway.clone())).into_future());
    let mut outsider = gateway::testing::chat_socket(addr, "outsider", &id, "0")
        .await
        .unwrap();
    assert_eq!(
        gateway::testing::chat_revoked(&mut outsider).await["status"],
        404
    );
    let mut socket = gateway::testing::chat_socket(addr, "bob", &id, "0")
        .await
        .unwrap();
    let frames = replay(&mut socket).await;
    assert_eq!(frames[0]["message"], first.1);
    assert_eq!(frames[1]["type"], "ready");
    let mut refused = gateway::testing::chat_socket(addr, "bob", &notes, "0")
        .await
        .unwrap();
    assert_eq!(
        gateway::testing::chat_revoked(&mut refused).await["status"],
        404
    );
    let mut notes_socket = gateway::testing::chat_socket(addr, "alice", &notes, "0")
        .await
        .unwrap();
    let notes_replay = replay(&mut notes_socket).await;
    assert_eq!(notes_replay[0]["message"], note.1);
    assert_eq!(notes_replay[1]["type"], "ready");
    notes_socket.close(None).await.unwrap();
    sqlx::query("UPDATE account_sessions SET revoked_at=now() WHERE user_id=$1")
        .bind(users[0])
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        request(
            &app,
            "POST",
            &path,
            None,
            Some("chat-alice"),
            json!({"clientMessageId":Uuid::new_v4(),"text":"logged out"})
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    socket.close(None).await.unwrap();
    gateway.begin_shutdown();
    server.abort();
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn message_requests_blocks_and_privacy(pool: PgPool) {
    let mut users = std::collections::HashMap::new();
    let mut ids = std::collections::HashMap::new();
    let mut names: Vec<String> = ["alice", "bob", "carol", "dave", "eve", "frank"]
        .map(String::from)
        .to_vec();
    names.extend((0..13).map(|n| format!("target{n}")));
    for name in &names {
        let external = random_id(12);
        let user: i64 = sqlx::query_scalar(
            "INSERT INTO users (external_id,username,display_name) VALUES ($1,$2,$2) RETURNING id",
        )
        .bind(&external)
        .bind(name)
        .fetch_one(&pool)
        .await
        .unwrap();
        let account = Sha256::digest(name.as_bytes()).to_vec();
        sqlx::query("INSERT INTO account_sessions (token_hash,user_id,expires_at) VALUES ($1,$2,now()+interval '1 day')")
            .bind(&account).bind(user).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO chat_sessions (external_id,token_hash,user_id,account_session_hash,name) VALUES ($1,$2,$3,$4,$5)")
            .bind(random_id(12)).bind(Sha256::digest(format!("chat-{name}").as_bytes()).to_vec()).bind(user).bind(account).bind(name).execute(&pool).await.unwrap();
        users.insert(name.clone(), user);
        ids.insert(name.clone(), external);
    }
    let space: i64 = sqlx::query_scalar(
        "INSERT INTO spaces (external_id,name,owner_id) VALUES ('shared','Shared',$1) RETURNING id",
    )
    .bind(users["alice"])
    .fetch_one(&pool)
    .await
    .unwrap();
    for name in ["alice", "carol"] {
        sqlx::query("INSERT INTO space_members (space_id,user_id) VALUES ($1,$2)")
            .bind(space)
            .bind(users[name])
            .execute(&pool)
            .await
            .unwrap();
    }
    let mut config = Config::test(false);
    config.auth_fixture = false;
    let mut state =
        AppState::with_database(config, Arc::new(Cloudflare::new()), Some(pool.clone()));
    state.chat = Some(chat::Chat::new(
        pool.clone(),
        redis::Client::open(std::env::var("CHAT_TEST_VALKEY_URL").unwrap()).unwrap(),
    ));
    let app = crate::app(state);
    let open = |from: &'static str, to: &'static str| {
        let app = app.clone();
        async move {
            request(
                &app,
                "POST",
                "/api/dms",
                Some(from),
                None,
                json!({ "username": to }),
            )
            .await
        }
    };
    let send = |from: &'static str, conversation: String| {
        let app = app.clone();
        async move {
            request(
                &app,
                "POST",
                &format!("/api/chat/channels/{conversation}/messages"),
                None,
                Some(&format!("chat-{from}")),
                json!({"clientMessageId":Uuid::new_v4(),"text":format!("hi from {from}")}),
            )
            .await
        }
    };
    let status = |name: &'static str, conversation: String| {
        let pool = pool.clone();
        let user = users[name];
        async move {
            conversations(&pool, user, false)
                .await
                .unwrap()
                .into_iter()
                .find(|c| c["id"] == conversation.as_str())
                .map(|c| c["status"].as_str().unwrap().to_owned())
        }
    };

    // Privacy defaults to requests from anyone and only takes the three values.
    assert_eq!(
        request(
            &app,
            "GET",
            "/api/account/privacy",
            Some("bob"),
            None,
            Value::Null
        )
        .await,
        (StatusCode::OK, json!({"directMessages":"anyone"}))
    );
    for body in [
        json!({"directMessages":"friends"}),
        json!({"directMessages":"anyone","extra":1}),
    ] {
        assert!(
            request(&app, "PUT", "/api/account/privacy", Some("bob"), None, body)
                .await
                .0
                .is_client_error()
        );
    }

    // Recipients identify senders by @username, so a sender needs a profile.
    let incomplete: i64 =
        sqlx::query_scalar("INSERT INTO users (external_id) VALUES ($1) RETURNING id")
            .bind(random_id(12))
            .fetch_one(&pool)
            .await
            .unwrap();
    sqlx::query("INSERT INTO account_sessions (token_hash,user_id,expires_at) VALUES ($1,$2,now()+interval '1 day')")
        .bind(Sha256::digest(b"incomplete").to_vec()).bind(incomplete).execute(&pool).await.unwrap();
    assert_eq!(
        open("incomplete", "bob").await,
        (
            StatusCode::FORBIDDEN,
            json!({"error":"complete profile required"})
        )
    );
    // Chat capabilities also need a profile and always carry its name, so
    // nobody can write under a name of their choosing.
    let chat_session = |account: &'static str| {
        let app = app.clone();
        async move {
            request(
                &app,
                "POST",
                "/api/chat/session",
                Some(account),
                None,
                json!({"name":"Caper Support"}),
            )
            .await
        }
    };
    assert_eq!(
        chat_session("incomplete").await,
        (
            StatusCode::FORBIDDEN,
            json!({"error":"complete profile required"})
        )
    );
    sqlx::query("INSERT INTO chat_sessions (external_id,token_hash,user_id,account_session_hash,name) VALUES ($1,$2,$3,$4,'Caper Support')")
        .bind(random_id(12)).bind(Sha256::digest(b"chat-incomplete").to_vec()).bind(incomplete).bind(Sha256::digest(b"incomplete").to_vec()).execute(&pool).await.unwrap();
    // The submitted name is ignored: the author is always the profile name.
    let (code, session) = chat_session("eve").await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(session["author"]["name"], "eve");

    // Requests from strangers don't use up the recipient's own DM quota.
    for n in 0..20 {
        let sender: i64 = sqlx::query_scalar(
            "INSERT INTO users (external_id,username,display_name) VALUES ($1,$2,$2) RETURNING id",
        )
        .bind(random_id(12))
        .bind(format!("stranger{n}"))
        .fetch_one(&pool)
        .await
        .unwrap();
        let channel: i64 = sqlx::query_scalar("INSERT INTO channels (external_id,name,private) VALUES ($1,'direct',true) RETURNING id")
            .bind(random_id(12)).fetch_one(&pool).await.unwrap();
        let target = users["target0"];
        sqlx::query("INSERT INTO direct_conversations (channel_id,low_user_id,high_user_id,requested_by,accepted_at) VALUES ($1,$2,$3,$4,NULL)")
            .bind(channel).bind(sender.min(target)).bind(sender.max(target)).bind(sender).execute(&pool).await.unwrap();
    }
    assert_eq!(open("target0", "carol").await.0, StatusCode::OK);

    // Sharing a space doesn't skip the request; the recipient's reply accepts it.
    let (code, shared) = open("alice", "carol").await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(shared["status"], "outgoing");
    assert!(shared["peer"]["avatarId"].is_number());
    let shared = shared["id"].as_str().unwrap().to_owned();
    assert_eq!(
        status("carol", shared.clone()).await.as_deref(),
        Some("incoming")
    );
    assert_eq!(send("carol", shared.clone()).await.0, StatusCode::OK);
    assert_eq!(
        send("incomplete", shared.clone()).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        status("carol", shared.clone()).await.as_deref(),
        Some("accepted")
    );

    // A stranger's DM is a request until the recipient answers it. The sender
    // can keep writing; a decline hides it from the recipient only.
    let (code, request_dm) = open("alice", "bob").await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(request_dm["status"], "outgoing");
    let request_dm = request_dm["id"].as_str().unwrap().to_owned();
    assert_eq!(
        status("bob", request_dm.clone()).await.as_deref(),
        Some("incoming")
    );
    assert_eq!(send("alice", request_dm.clone()).await.0, StatusCode::OK);
    assert_eq!(
        status("bob", request_dm.clone()).await.as_deref(),
        Some("incoming")
    );
    let decline_path = format!("/api/dms/{request_dm}/decline");
    assert_eq!(
        request(
            &app,
            "POST",
            &decline_path,
            Some("alice"),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::NOT_FOUND,
        "only the recipient answers a request"
    );
    for _ in 0..2 {
        assert_eq!(
            request(&app, "POST", &decline_path, Some("bob"), None, Value::Null)
                .await
                .0,
            StatusCode::NO_CONTENT
        );
    }
    assert_eq!(status("bob", request_dm.clone()).await, None);
    assert_eq!(
        status("alice", request_dm.clone()).await.as_deref(),
        Some("outgoing")
    );
    let destinations = |name: &'static str| {
        let app = app.clone();
        async move {
            let (_, body) = request(
                &app,
                "GET",
                "/api/chat/forward-destinations",
                Some(name),
                None,
                Value::Null,
            )
            .await;
            body["destinations"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|d| d["id"].as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        }
    };
    assert!(
        !destinations("bob").await.contains(&request_dm),
        "a declined request isn't offered for forwarding"
    );
    assert!(destinations("alice").await.contains(&request_dm));
    assert_eq!(send("alice", request_dm.clone()).await.0, StatusCode::OK);
    assert_eq!(
        destinations("alice").await.first(),
        Some(&request_dm),
        "the conversation with the newest message comes first"
    );
    assert_eq!(
        status("bob", request_dm.clone()).await,
        None,
        "new messages don't resurface it"
    );
    // Opening it while the sender is blocked is refused, not an acceptance.
    sqlx::query("INSERT INTO user_blocks (blocker_id,blocked_id) VALUES ($1,$2)")
        .bind(users["bob"])
        .bind(users["alice"])
        .execute(&pool)
        .await
        .unwrap();
    let (code, blocked) = open("bob", "alice").await;
    assert_eq!(
        (code, blocked["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("dm_blocked"))
    );
    assert_eq!(
        status("alice", request_dm.clone()).await.as_deref(),
        Some("outgoing")
    );
    sqlx::query("DELETE FROM user_blocks WHERE blocker_id=$1 AND blocked_id=$2")
        .bind(users["bob"])
        .bind(users["alice"])
        .execute(&pool)
        .await
        .unwrap();
    // Choosing to message the sender accepts it.
    let (code, reopened) = open("bob", "alice").await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(
        (reopened["id"].as_str(), reopened["status"].as_str()),
        (Some(request_dm.as_str()), Some("accepted"))
    );
    assert_eq!(
        status("alice", request_dm.clone()).await.as_deref(),
        Some("accepted")
    );
    assert_eq!(
        request(&app, "POST", &decline_path, Some("bob"), None, Value::Null)
            .await
            .0,
        StatusCode::NOT_FOUND,
        "an accepted conversation can't be declined"
    );

    // Accept explicitly, or by replying.
    let (_, accepted) = open("frank", "target0").await;
    let accepted = accepted["id"].as_str().unwrap().to_owned();
    let (code, body) = request(
        &app,
        "POST",
        &format!("/api/dms/{accepted}/accept"),
        Some("target0"),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(
        (code, body["status"].as_str()),
        (StatusCode::OK, Some("accepted"))
    );
    assert_eq!(
        status("frank", accepted.clone()).await.as_deref(),
        Some("accepted")
    );
    assert_eq!(
        request(
            &app,
            "POST",
            &format!("/api/dms/{accepted}/accept"),
            Some("dave"),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let (_, replied) = open("frank", "target1").await;
    let replied = replied["id"].as_str().unwrap().to_owned();
    assert_eq!(send("target1", replied.clone()).await.0, StatusCode::OK);
    assert_eq!(
        status("frank", replied.clone()).await.as_deref(),
        Some("accepted")
    );
    // Ten new requests an hour; accepted ones don't count.
    for n in 2..12 {
        let target: &'static str = Box::leak(format!("target{n}").into_boxed_str());
        assert_eq!(open("frank", target).await.0, StatusCode::OK, "{target}");
    }
    let (code, body) = open("frank", "target12").await;
    assert_eq!(code, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["error"], "too many message requests; try again later");

    // Privacy: spaces only, then nobody new. Existing conversations stay.
    assert_eq!(
        request(
            &app,
            "PUT",
            "/api/account/privacy",
            Some("dave"),
            None,
            json!({"directMessages":"spaces"})
        )
        .await,
        (StatusCode::OK, json!({"directMessages":"spaces"}))
    );
    let (code, body) = open("alice", "dave").await;
    assert_eq!(
        (code, body["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("dm_not_accepted"))
    );
    sqlx::query("INSERT INTO space_members (space_id,user_id) VALUES ($1,$2)")
        .bind(space)
        .bind(users["dave"])
        .execute(&pool)
        .await
        .unwrap();
    // Sharing a space lets alice ask, but it's still a request.
    let (code, body) = open("alice", "dave").await;
    assert_eq!(
        (code, body["status"].as_str()),
        (StatusCode::OK, Some("outgoing"))
    );
    let alice_dave = body["id"].as_str().unwrap().to_owned();
    request(
        &app,
        "PUT",
        "/api/account/privacy",
        Some("dave"),
        None,
        json!({"directMessages":"nobody"}),
    )
    .await;
    assert_eq!(open("carol", "dave").await.1["code"], "dm_not_accepted");
    assert_eq!(open("alice", "dave").await.1["id"], alice_dave.as_str());
    assert_eq!(send("alice", alice_dave).await.0, StatusCode::OK);

    // Blocks are idempotent, listed, stop both sides sending and survive reopening.
    let (_, source) = send("alice", request_dm.clone()).await;
    let forward = |from: &'static str| {
        let app = app.clone();
        let conversation = request_dm.clone();
        let source = source["id"].clone();
        async move {
            request(
                &app,
                "POST",
                &format!("/api/chat/channels/{conversation}/forwards"),
                None,
                Some(&format!("chat-{from}")),
                json!({"sourceChannelId":conversation,"sourceMessageId":source,"clientMessageId":Uuid::new_v4()}),
            )
            .await
        }
    };
    assert_eq!(forward("bob").await.0, StatusCode::OK);
    let source_id = source["id"].as_str().unwrap().to_owned();
    // Reactions, pins, edits and typing are DM writes too.
    let write = |from: &'static str, kind: &'static str, active: bool| {
        let app = app.clone();
        let conversation = request_dm.clone();
        let message = source_id.clone();
        async move {
            let base = format!("/api/chat/channels/{conversation}");
            let (method, path, body) = match kind {
                "reaction" => (
                    "PUT",
                    format!("{base}/messages/{message}/reactions"),
                    json!({"emoji":"👍","active":active}),
                ),
                "pin" => (
                    "PUT",
                    format!("{base}/messages/{message}/pin"),
                    json!({ "active": active }),
                ),
                "edit" => (
                    "PUT",
                    format!("{base}/messages/{message}"),
                    json!({"text":format!("edited {active}"),"expectedRevision":1}),
                ),
                _ => (
                    "POST",
                    format!("{base}/typing"),
                    json!({ "typing": active }),
                ),
            };
            request(
                &app,
                method,
                &path,
                None,
                Some(&format!("chat-{from}")),
                body,
            )
            .await
        }
    };
    assert_eq!(write("alice", "reaction", true).await.0, StatusCode::OK);
    assert_eq!(write("bob", "pin", true).await.0, StatusCode::OK);
    assert_eq!(
        write("alice", "typing", true).await.0,
        StatusCode::NO_CONTENT
    );
    let alice = ids["alice"].clone();
    // Admin status comes from active team membership, not space ownership.
    sqlx::query("INSERT INTO feedback_team (user_id) VALUES ($1)")
        .bind(users["alice"])
        .execute(&pool)
        .await
        .unwrap();
    let (code, error) = request(
        &app,
        "PUT",
        &format!("/api/blocks/{alice}"),
        Some("bob"),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(code, StatusCode::FORBIDDEN);
    assert_eq!(error["code"], "admin_block_forbidden");
    assert!(blocks(&pool, users["bob"]).await.unwrap().is_empty());
    let (_, listed) = request(&app, "GET", "/api/dms", Some("bob"), None, Value::Null).await;
    assert_eq!(
        listed["conversations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["peer"]["id"] == alice)
            .unwrap()["peer"]["admin"],
        true
    );
    let (_, listed) = request(&app, "GET", "/api/people", Some("bob"), None, Value::Null).await;
    assert_eq!(
        listed["people"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == alice)
            .unwrap()["admin"],
        true
    );
    let space_external: String = sqlx::query_scalar("SELECT external_id FROM spaces WHERE id=$1")
        .bind(space)
        .fetch_one(&pool)
        .await
        .unwrap();
    let (_, listed) = request(
        &app,
        "GET",
        &format!("/api/spaces/{space_external}/members"),
        Some("carol"),
        None,
        Value::Null,
    )
    .await;
    let member = listed["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == alice)
        .unwrap();
    assert_eq!(member["admin"], true);
    assert_eq!(member["owner"], true);
    let team: String = sqlx::query_scalar("SELECT external_id FROM users WHERE team_account")
        .fetch_one(&pool)
        .await
        .unwrap();
    let (code, error) = request(
        &app,
        "PUT",
        &format!("/api/blocks/{team}"),
        Some("bob"),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(code, StatusCode::FORBIDDEN);
    assert_eq!(error["code"], "admin_block_forbidden");
    sqlx::query("UPDATE feedback_team SET deleted_at=now() WHERE user_id=$1")
        .bind(users["alice"])
        .execute(&pool)
        .await
        .unwrap();
    // A former admin (still a space owner) can be blocked normally.
    for _ in 0..2 {
        assert_eq!(
            request(
                &app,
                "PUT",
                &format!("/api/blocks/{alice}"),
                Some("bob"),
                None,
                Value::Null
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM user_blocks")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
    let (_, listed) = request(&app, "GET", "/api/blocks", Some("bob"), None, Value::Null).await;
    assert_eq!(listed["blocks"][0]["id"], alice.as_str());
    assert_eq!(listed["blocks"][0]["username"], "alice");
    let bob_view = conversations(&pool, users["bob"], false).await.unwrap();
    assert_eq!(
        bob_view
            .iter()
            .find(|c| c["id"] == request_dm.as_str())
            .unwrap()["blocked"],
        true
    );
    assert_eq!(
        conversations(&pool, users["alice"], false)
            .await
            .unwrap()
            .iter()
            .find(|c| c["id"] == request_dm.as_str())
            .unwrap()["blocked"],
        false,
        "the blocked person is not told"
    );
    assert_eq!(
        send("alice", request_dm.clone()).await.1["code"],
        "dm_not_accepted"
    );
    assert_eq!(
        send("bob", request_dm.clone()).await.1["code"],
        "dm_blocked"
    );
    // Forwards are sends too.
    assert_eq!(forward("alice").await.1["code"], "dm_not_accepted");
    assert_eq!(forward("bob").await.1["code"], "dm_blocked");
    for kind in ["reaction", "pin", "edit", "typing"] {
        for active in [true, false] {
            assert_eq!(
                write("alice", kind, active).await,
                (
                    StatusCode::FORBIDDEN,
                    json!({"error":"this person isn't accepting direct messages","code":"dm_not_accepted"})
                ),
                "{kind} {active}"
            );
            assert_eq!(
                write("bob", kind, active).await.1["code"],
                "dm_blocked",
                "{kind} {active}"
            );
        }
    }
    assert_eq!(open("alice", "bob").await.1["id"], request_dm.as_str());
    assert_eq!(
        request(
            &app,
            "PUT",
            &format!("/api/blocks/{}", ids["bob"]),
            Some("bob"),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        request(
            &app,
            "PUT",
            "/api/blocks/missing",
            Some("bob"),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    // Promotion must not prevent removing a pre-existing block.
    sqlx::query("INSERT INTO feedback_team (user_id) VALUES ($1)")
        .bind(users["alice"])
        .execute(&pool)
        .await
        .unwrap();
    for _ in 0..2 {
        assert_eq!(
            request(
                &app,
                "DELETE",
                &format!("/api/blocks/{alice}"),
                Some("bob"),
                None,
                Value::Null
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
    }
    assert_eq!(
        request(&app, "GET", "/api/blocks", Some("bob"), None, Value::Null)
            .await
            .1,
        json!({"blocks":[]})
    );
    assert_eq!(send("alice", request_dm.clone()).await.0, StatusCode::OK);
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM user_blocks WHERE deleted_at IS NOT NULL"
        )
        .fetch_one(&pool)
        .await
        .unwrap(),
        1,
        "unblocking keeps the record"
    );

    // Blocking a requester declines the request; a block stops new requests both ways.
    let (_, from_carol) = open("carol", "bob").await;
    let from_carol = from_carol["id"].as_str().unwrap().to_owned();
    assert_eq!(
        status("bob", from_carol.clone()).await.as_deref(),
        Some("incoming")
    );
    request(
        &app,
        "PUT",
        &format!("/api/blocks/{}", ids["carol"]),
        Some("bob"),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(status("bob", from_carol.clone()).await, None);
    assert_eq!(
        status("carol", from_carol.clone()).await.as_deref(),
        Some("outgoing")
    );
    request(
        &app,
        "DELETE",
        &format!("/api/blocks/{}", ids["carol"]),
        Some("bob"),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(
        status("bob", from_carol).await,
        None,
        "unblocking doesn't restore the request"
    );
    request(
        &app,
        "PUT",
        &format!("/api/blocks/{}", ids["eve"]),
        Some("dave"),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(open("eve", "dave").await.1["code"], "dm_not_accepted");
    request(
        &app,
        "PUT",
        "/api/account/privacy",
        Some("dave"),
        None,
        json!({"directMessages":"anyone"}),
    )
    .await;
    assert_eq!(open("eve", "dave").await.1["code"], "dm_not_accepted");
    assert_eq!(open("dave", "eve").await.1["code"], "dm_blocked");
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn blocks_stop_reactions_pins_edits_and_typing_in_dms(pool: PgPool) {
    let mut ids = std::collections::HashMap::new();
    let mut users = Vec::new();
    for name in ["alice", "bob"] {
        let external = random_id(12);
        let user: i64 = sqlx::query_scalar(
            "INSERT INTO users (external_id,username,display_name) VALUES ($1,$2,$2) RETURNING id",
        )
        .bind(&external)
        .bind(name)
        .fetch_one(&pool)
        .await
        .unwrap();
        let account = Sha256::digest(name.as_bytes()).to_vec();
        sqlx::query("INSERT INTO account_sessions (token_hash,user_id,expires_at) VALUES ($1,$2,now()+interval '1 day')")
            .bind(&account).bind(user).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO chat_sessions (external_id,token_hash,user_id,account_session_hash,name) VALUES ($1,$2,$3,$4,$5)")
            .bind(random_id(12)).bind(Sha256::digest(format!("chat-{name}").as_bytes()).to_vec()).bind(user).bind(account).bind(name).execute(&pool).await.unwrap();
        ids.insert(name, external);
        users.push(user);
    }
    // Sharing a space makes the DM accepted, so only the block matters.
    let space: i64 = sqlx::query_scalar(
        "INSERT INTO spaces (external_id,name,owner_id) VALUES ('blocks','Blocks',$1) RETURNING id",
    )
    .bind(users[0])
    .fetch_one(&pool)
    .await
    .unwrap();
    for user in &users {
        sqlx::query("INSERT INTO space_members (space_id,user_id) VALUES ($1,$2)")
            .bind(space)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
    }
    let mut config = Config::test(false);
    config.auth_fixture = false;
    let mut state =
        AppState::with_database(config, Arc::new(Cloudflare::new()), Some(pool.clone()));
    state.chat = Some(chat::Chat::new(
        pool.clone(),
        redis::Client::open(std::env::var("CHAT_TEST_VALKEY_URL").unwrap()).unwrap(),
    ));
    let app = crate::app(state);
    let (status, dm) = request(
        &app,
        "POST",
        "/api/dms",
        Some("alice"),
        None,
        json!({"username":"bob"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{dm}");
    let dm = dm["id"].as_str().unwrap().to_owned();
    let (status, sent) = request(
        &app,
        "POST",
        &format!("/api/chat/channels/{dm}/messages"),
        None,
        Some("chat-alice"),
        json!({"clientMessageId":Uuid::new_v4(),"text":"hello"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sent}");
    let message = sent["id"].as_str().unwrap().to_owned();
    let interact = |who: &'static str, action: &'static str| {
        let app = app.clone();
        let (dm, message) = (dm.clone(), message.clone());
        async move {
            let (method, path, body) = match action {
                "react" => (
                    "PUT",
                    format!("/api/chat/channels/{dm}/messages/{message}/reactions"),
                    json!({"emoji":"👍","active":true}),
                ),
                "unreact" => (
                    "PUT",
                    format!("/api/chat/channels/{dm}/messages/{message}/reactions"),
                    json!({"emoji":"👍","active":false}),
                ),
                "pin" => (
                    "PUT",
                    format!("/api/chat/channels/{dm}/messages/{message}/pin"),
                    json!({"active":true}),
                ),
                "edit" => (
                    "PUT",
                    format!("/api/chat/channels/{dm}/messages/{message}"),
                    json!({"text":"edited","expectedRevision":1}),
                ),
                _ => (
                    "POST",
                    format!("/api/chat/channels/{dm}/typing"),
                    json!({"typing":true}),
                ),
            };
            let (status, body) = request(
                &app,
                method,
                &path,
                None,
                Some(&format!("chat-{who}")),
                body,
            )
            .await;
            (status, body["code"].as_str().map(str::to_owned))
        }
    };
    assert_eq!(interact("bob", "react").await.0, StatusCode::OK);
    assert_eq!(interact("bob", "unreact").await.0, StatusCode::OK);

    let block = |method: &'static str| {
        let app = app.clone();
        let alice = ids["alice"].clone();
        async move {
            request(
                &app,
                method,
                &format!("/api/blocks/{alice}"),
                Some("bob"),
                None,
                Value::Null,
            )
            .await
            .0
        }
    };
    assert_eq!(block("PUT").await, StatusCode::NO_CONTENT);
    // Neither side can interact while the block stands, in any form.
    for action in ["react", "pin", "edit", "typing"] {
        assert_eq!(
            interact("alice", action).await,
            (StatusCode::FORBIDDEN, Some("dm_not_accepted".to_owned())),
            "blocked person: {action}"
        );
    }
    for action in ["react", "pin", "typing"] {
        assert_eq!(
            interact("bob", action).await,
            (StatusCode::FORBIDDEN, Some("dm_blocked".to_owned())),
            "blocker: {action}"
        );
    }
    let reactions: i64 =
        sqlx::query_scalar("SELECT count(*) FROM message_reactions WHERE deleted_at IS NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(reactions, 0);

    assert_eq!(block("DELETE").await, StatusCode::NO_CONTENT);
    for action in ["react", "pin", "edit"] {
        assert_eq!(
            interact("alice", action).await.0,
            StatusCode::OK,
            "after unblocking: {action}"
        );
    }
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable Postgres DATABASE_URL"]
async fn recipient_lookup_confirms_without_creating_and_shares_the_lookup_budget(pool: PgPool) {
    let mut ids = Vec::new();
    for name in ["sender", "recipient"] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO users (external_id,username,display_name) VALUES ($1,$2,$2) RETURNING id",
        )
        .bind(random_id(12))
        .bind(name)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO account_sessions (token_hash,user_id,expires_at) VALUES ($1,$2,now()+interval '1 day')")
            .bind(Sha256::digest(name.as_bytes()).to_vec()).bind(id).execute(&pool).await.unwrap();
        ids.push(id);
    }
    let mut config = Config::test(false);
    config.auth_fixture = false;
    let app = crate::app(AppState::with_database(
        config,
        Arc::new(Cloudflare::new()),
        Some(pool.clone()),
    ));
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/dms/lookup",
            None,
            None,
            json!({"username":"recipient"})
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let (status, person) = request(
        &app,
        "POST",
        "/api/dms/lookup",
        Some("sender"),
        None,
        json!({"username":" @RECIPIENT "}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(person["username"], "recipient");
    assert_eq!(person["displayName"], "recipient");
    assert!(person["id"].is_string());
    assert!(
        conversations(&pool, ids[0], false)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        conversations(&pool, ids[1], false)
            .await
            .unwrap()
            .is_empty()
    );
    for username in ["missing", "rec"] {
        assert_eq!(
            request(
                &app,
                "POST",
                "/api/dms/lookup",
                Some("sender"),
                None,
                json!({"username":username})
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
    }
    // An incoming request stays pending until the separate create/accept action.
    let conversation = create_conversation(&pool, None, ids[1], "sender")
        .await
        .unwrap();
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/dms/lookup",
            Some("sender"),
            None,
            json!({"username":"recipient"})
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        conversations(&pool, ids[0], false).await.unwrap()[0]["status"],
        "incoming"
    );
    assert_eq!(
        create_conversation(&pool, None, ids[0], "recipient")
            .await
            .unwrap(),
        conversation
    );
    assert_eq!(
        conversations(&pool, ids[0], false).await.unwrap()[0]["status"],
        "accepted"
    );
    sqlx::query("UPDATE space_invite_limits SET direct_attempts=$2 WHERE user_id=$1")
        .bind(ids[0])
        .bind(LOOKUPS_PER_HOUR)
        .execute(&pool)
        .await
        .unwrap();
    for username in ["recipient", "missing"] {
        assert_eq!(
            request(
                &app,
                "POST",
                "/api/dms/lookup",
                Some("sender"),
                None,
                json!({"username":username})
            )
            .await
            .0,
            StatusCode::TOO_MANY_REQUESTS
        );
    }
    assert_eq!(
        create_conversation(&pool, None, ids[0], "recipient")
            .await
            .unwrap_err()
            .status,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable Postgres DATABASE_URL"]
async fn username_lookups_are_rate_limited_before_revealing_accounts(pool: PgPool) {
    let mut users = Vec::new();
    for name in ["prober", "private", "other"] {
        let user: i64 = sqlx::query_scalar(
            "INSERT INTO users (external_id,username,display_name) VALUES ($1,$2,$2) RETURNING id",
        )
        .bind(random_id(12))
        .bind(name)
        .fetch_one(&pool)
        .await
        .unwrap();
        users.push(user);
    }
    sqlx::query("UPDATE users SET dm_policy='nobody' WHERE id=$1")
        .bind(users[1])
        .execute(&pool)
        .await
        .unwrap();
    // Invitation attempts made earlier keep their own window.
    sqlx::query("INSERT INTO space_invite_limits(user_id,attempts) VALUES($1,5)")
        .bind(users[0])
        .execute(&pool)
        .await
        .unwrap();
    for n in 0..LOOKUPS_PER_HOUR {
        let (username, expected) = if n % 2 == 0 {
            (format!("missing{n}"), StatusCode::NOT_FOUND)
        } else {
            ("private".to_owned(), StatusCode::FORBIDDEN)
        };
        let error = create_conversation(&pool, None, users[0], &username)
            .await
            .unwrap_err();
        assert_eq!(error.status, expected, "{username}");
    }
    // Once the hour's budget is spent, neither answer is given.
    for username in ["missing", "private", "other"] {
        let error = create_conversation(&pool, None, users[0], username)
            .await
            .unwrap_err();
        assert_eq!(error.status, StatusCode::TOO_MANY_REQUESTS, "{username}");
    }
    let invitations: i32 =
        sqlx::query_scalar("SELECT attempts FROM space_invite_limits WHERE user_id=$1")
            .bind(users[0])
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(invitations, 5);
    // Other accounts keep their own budget, and a new window starts after an hour.
    assert!(
        create_conversation(&pool, None, users[2], "prober")
            .await
            .is_ok()
    );
    sqlx::query("UPDATE space_invite_limits SET direct_window_start=now()-interval '1 hour' WHERE user_id=$1")
        .bind(users[0])
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        create_conversation(&pool, None, users[0], "other")
            .await
            .is_ok()
    );
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable Postgres DATABASE_URL"]
async fn groups_admit_known_people_reuse_matching_members_and_end_access_on_leave(pool: PgPool) {
    let mut users = std::collections::HashMap::new();
    let mut ids = std::collections::HashMap::new();
    for name in [
        "owner", "ann", "bo", "cy", "stranger", "blocker", "x1", "x2", "x3", "x4", "x5", "x6", "x7",
    ] {
        let external = random_id(12);
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO users (external_id,username,display_name) VALUES ($1,$2,$2) RETURNING id",
        )
        .bind(&external)
        .bind(name)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO account_sessions (token_hash,user_id,expires_at) VALUES ($1,$2,now()+interval '1 day')")
            .bind(Sha256::digest(name.as_bytes()).to_vec()).bind(id).execute(&pool).await.unwrap();
        users.insert(name, id);
        ids.insert(name, external);
    }
    // Everyone but the stranger shares a space with the owner; cy is known
    // only through an accepted DM.
    let space: i64 = sqlx::query_scalar(
        "INSERT INTO spaces (external_id,name,owner_id) VALUES ('shared','Shared',$1) RETURNING id",
    )
    .bind(users["owner"])
    .fetch_one(&pool)
    .await
    .unwrap();
    for name in [
        "owner", "ann", "bo", "blocker", "x1", "x2", "x3", "x4", "x5", "x6", "x7",
    ] {
        sqlx::query("INSERT INTO space_members (space_id,user_id) VALUES ($1,$2)")
            .bind(space)
            .bind(users[name])
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::query("UPDATE users SET dm_policy='anyone'")
        .execute(&pool)
        .await
        .unwrap();
    let cy_dm = create_conversation(&pool, None, users["owner"], "cy")
        .await
        .unwrap();
    accept_request(&mut pool.acquire().await.unwrap(), &cy_dm, users["cy"])
        .await
        .unwrap();
    // Sharing a space isn't enough to add someone: they accepted a DM too.
    for (from, name) in [
        ("owner", "ann"),
        ("owner", "bo"),
        ("ann", "bo"),
        ("owner", "x1"),
        ("owner", "x2"),
        ("owner", "x3"),
        ("owner", "x4"),
        ("owner", "x5"),
        ("owner", "x6"),
        ("owner", "x7"),
    ] {
        let dm = create_conversation(&pool, None, users[from], name)
            .await
            .unwrap();
        accept_request(&mut pool.acquire().await.unwrap(), &dm, users[name])
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO user_blocks (blocker_id,blocked_id) VALUES ($1,$2)")
        .bind(users["blocker"])
        .bind(users["owner"])
        .execute(&pool)
        .await
        .unwrap();
    let mut config = Config::test(false);
    config.auth_fixture = false;
    let app = crate::app(AppState::with_database(
        config,
        Arc::new(Cloudflare::new()),
        Some(pool.clone()),
    ));
    let create = |body: Value| request(&app, "POST", "/api/dms/groups", Some("owner"), None, body);

    // One other person is a DM, not a group.
    assert_eq!(
        create(json!({"usernames":["ann","owner"]})).await.0,
        StatusCode::BAD_REQUEST
    );
    // No group requests: strangers and people who blocked you can't be added.
    let (status, body) = create(json!({"usernames":["ann","stranger"]})).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("group_not_allowed"))
    );
    let (status, body) = create(json!({"usernames":["ann","blocker"]})).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("dm_not_accepted"))
    );

    let (status, group) = create(json!({"usernames":["ann","@CY"]})).await;
    assert_eq!(status, StatusCode::OK, "{group}");
    assert_eq!(group["reused"], false);
    let id = group["id"].as_str().unwrap().to_owned();
    assert!(group.get("peer").is_none());
    let members: Vec<&str> = group["group"]["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["username"].as_str().unwrap())
        .collect();
    assert_eq!(members, ["owner", "ann", "cy"]);
    assert_eq!(group["group"]["title"], "ann, cy");
    assert_eq!(group["group"]["ownerId"], ids["owner"].as_str());

    // The same people, in any order, reopen it; `new` starts a separate one.
    let (_, again) = create(json!({"usernames":["cy","ann"]})).await;
    assert_eq!(
        (again["id"].as_str(), again["reused"].as_bool()),
        (Some(id.as_str()), Some(true))
    );
    let (_, separate) = create(json!({"usernames":["cy","ann"],"new":true})).await;
    assert_ne!(separate["id"].as_str(), Some(id.as_str()));
    assert_eq!(separate["reused"], false);

    // Older clients' list omits groups; clients that ask see both.
    assert!(
        conversations(&pool, users["ann"], false)
            .await
            .unwrap()
            .iter()
            .all(|c| c.get("group").is_none())
    );
    let listed = conversations(&pool, users["ann"], true).await.unwrap();
    assert_eq!(
        listed.iter().filter(|c| c.get("group").is_some()).count(),
        2
    );
    let (_, list) = request(
        &app,
        "GET",
        "/api/dms?groups=1",
        Some("cy"),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(list["conversations"].as_array().unwrap().len(), 3);
    assert!(channel_access(&pool, &id, Some(users["cy"])).await.is_ok());
    assert!(channel_access(&pool, &id, Some(users["bo"])).await.is_err());

    // Anyone in the group renames it and adds people they know, up to ten.
    let (status, renamed) = request(
        &app,
        "PATCH",
        &format!("/api/dms/{id}/group"),
        Some("ann"),
        None,
        json!({"name":"  Trip  "}),
    )
    .await;
    assert_eq!(
        (status, renamed["group"]["title"].as_str()),
        (StatusCode::OK, Some("Trip"))
    );
    let (status, _) = request(
        &app,
        "POST",
        &format!("/api/dms/{id}/members"),
        Some("ann"),
        None,
        json!({"usernames":["bo"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // cy shares no space with the stranger or with x1.
    let (status, _) = request(
        &app,
        "POST",
        &format!("/api/dms/{id}/members"),
        Some("cy"),
        None,
        json!({"usernames":["x1"]}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, body) = request(
        &app,
        "POST",
        &format!("/api/dms/{id}/members"),
        Some("owner"),
        None,
        json!({"usernames":["x1","x2","x3","x4","x5","x6","x7"]}),
    )
    .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("group_full"))
    );
    let (status, full) = request(
        &app,
        "POST",
        &format!("/api/dms/{id}/members"),
        Some("owner"),
        None,
        json!({"usernames":["x1","x2","x3","x4","x5","x6"]}),
    )
    .await;
    assert_eq!(
        (status, full["group"]["members"].as_array().unwrap().len()),
        (StatusCode::OK, 10)
    );

    // Only the owner removes others; anyone leaves, keeping the record.
    let remove = |by: &'static str, who: &'static str| {
        let path = format!("/api/dms/{id}/members/{}", ids[who]);
        let app = app.clone();
        async move {
            request(&app, "DELETE", &path, Some(by), None, Value::Null)
                .await
                .0
        }
    };
    assert_eq!(remove("ann", "bo").await, StatusCode::FORBIDDEN);
    assert_eq!(remove("owner", "bo").await, StatusCode::NO_CONTENT);
    assert!(channel_access(&pool, &id, Some(users["bo"])).await.is_err());
    assert_eq!(remove("owner", "owner").await, StatusCode::NO_CONTENT);
    // Ownership passes to the longest-standing member.
    let (_, after) = request(
        &app,
        "GET",
        "/api/dms?groups=1",
        Some("ann"),
        None,
        Value::Null,
    )
    .await;
    let trip = after["conversations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id.as_str())
        .unwrap()
        .clone();
    assert_eq!(trip["group"]["ownerId"], ids["ann"].as_str());
    assert!(
        channel_access(&pool, &id, Some(users["owner"]))
            .await
            .is_err()
    );
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM direct_group_members m JOIN channels c ON c.id=m.channel_id WHERE c.external_id=$1 AND m.deleted_at IS NOT NULL")
        .bind(&id).fetch_one(&pool).await.unwrap();
    assert_eq!(kept, 2);
    assert_eq!(remove("ann", "cy").await, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL"]
async fn call_records_start_answer_and_end_once(pool: PgPool) {
    let mut users = Vec::new();
    for name in ["caller", "callee"] {
        let user: i64 = sqlx::query_scalar(
            "INSERT INTO users (external_id,username,display_name) VALUES ($1,$2,$2) RETURNING id",
        )
        .bind(random_id(12))
        .bind(name)
        .fetch_one(&pool)
        .await
        .unwrap();
        users.push(user);
    }
    let id = create_conversation(&pool, None, users[0], "callee")
        .await
        .unwrap();
    let channel: i64 = sqlx::query_scalar("SELECT id FROM channels WHERE external_id=$1")
        .bind(&id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let records = || async {
        sqlx::query_as::<_, (i64, Value)>(
            "SELECT channel_seq,payload FROM messages WHERE channel_id=$1 ORDER BY channel_seq",
        )
        .bind(channel)
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let events = || async {
        sqlx::query_scalar::<_, Value>(
            "SELECT payload FROM channel_events WHERE channel_id=$1 ORDER BY seq",
        )
        .bind(channel)
        .fetch_all(&pool)
        .await
        .unwrap()
    };

    let mut tx = pool.begin().await.unwrap();
    calls::start(&mut tx, channel, users[0]).await.unwrap();
    // The caller rejoining from another device answers nothing.
    calls::answered(&mut tx, channel, users[0]).await.unwrap();
    tx.commit().await.unwrap();
    let [(seq, record)] = &records().await[..] else {
        panic!("one record")
    };
    assert_eq!(record["content"]["text"], calls::TEXT);
    assert_eq!(record["author"]["name"], "caller");
    assert_eq!(record["call"], json!({"endedAt": null, "answered": false}));
    let read: i64 =
        sqlx::query_scalar("SELECT seq FROM direct_reads WHERE channel_id=$1 AND user_id=$2")
            .bind(channel)
            .bind(users[0])
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(read, *seq);

    let mut tx = pool.begin().await.unwrap();
    calls::answered(&mut tx, channel, users[1]).await.unwrap();
    tx.commit().await.unwrap();
    // A room that emptied before this record was posted belongs to an older call.
    let before = chrono::Utc::now() - chrono::Duration::minutes(5);
    calls::finish(&pool, None, &id, before).await.unwrap();
    assert!(records().await[0].1["call"]["endedAt"].is_null());

    let ended = chrono::Utc::now() + chrono::Duration::minutes(20);
    calls::finish(&pool, None, &id, ended).await.unwrap();
    calls::finish(&pool, None, &id, ended).await.unwrap();
    let record = &records().await[0].1;
    assert_eq!(record["call"]["answered"], true);
    assert_eq!(
        chrono::DateTime::parse_from_rfc3339(record["call"]["endedAt"].as_str().unwrap()).unwrap(),
        ended.with_timezone(&chrono::FixedOffset::east_opt(0).unwrap())
    );
    let events = events().await;
    let types: Vec<_> = events
        .iter()
        .map(|event| event["type"].as_str().unwrap())
        .collect();
    assert_eq!(types, ["message.created", "message.call"]);
    assert_eq!(events[1]["seq"], "2");
    assert_eq!(events[1]["messageId"], record["id"]);
    assert_eq!(events[1]["call"], record["call"]);

    // A new call ends a record a lost room left open, then posts its own.
    let mut tx = pool.begin().await.unwrap();
    calls::start(&mut tx, channel, users[1]).await.unwrap();
    calls::start(&mut tx, channel, users[0]).await.unwrap();
    tx.commit().await.unwrap();
    let records = records().await;
    assert_eq!(records.len(), 3);
    assert!(records[1].1["call"]["endedAt"].is_string());
    assert_eq!(records[1].1["call"]["answered"], false);
    assert!(records[2].1["call"]["endedAt"].is_null());
    let last: i64 = sqlx::query_scalar("SELECT last_seq FROM channels WHERE id=$1")
        .bind(channel)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(last, records[2].0);
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable Postgres DATABASE_URL"]
async fn review_account_reaches_only_the_caper_team(pool: PgPool) {
    let mut users = std::collections::HashMap::new();
    for name in ["review", "ana", "grok", "bob", "carol", "dave"] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO users (external_id,username,display_name) VALUES ($1,$2,$2) RETURNING id",
        )
        .bind(random_id(12))
        .bind(name)
        .fetch_one(&pool)
        .await
        .unwrap();
        users.insert(name, id);
    }
    // Everyone shares a space, as everyone can share the official one.
    let space: i64 = sqlx::query_scalar(
        "INSERT INTO spaces (external_id,name,owner_id) VALUES ('official','Caper',$1) RETURNING id",
    )
    .bind(users["ana"])
    .fetch_one(&pool)
    .await
    .unwrap();
    for id in users.values() {
        sqlx::query("INSERT INTO space_members (space_id,user_id) VALUES ($1,$2)")
            .bind(space)
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO feedback_team (user_id) VALUES ($1)")
        .bind(users["ana"])
        .execute(&pool)
        .await
        .unwrap();
    // Conversations the review account started, and had accepted, before it
    // was flagged.
    let spam = create_conversation(&pool, None, users["review"], "bob")
        .await
        .unwrap();
    accept_request(&mut pool.acquire().await.unwrap(), &spam, users["bob"])
        .await
        .unwrap();
    let carol = create_conversation(&pool, None, users["review"], "carol")
        .await
        .unwrap();
    accept_request(&mut pool.acquire().await.unwrap(), &carol, users["carol"])
        .await
        .unwrap();
    let (group, _) = groups::create_group(
        &pool,
        users["review"],
        &[users["bob"], users["carol"]],
        None,
        true,
    )
    .await
    .unwrap();
    sqlx::query("UPDATE users SET review_account=true WHERE id=$1")
        .bind(users["review"])
        .execute(&pool)
        .await
        .unwrap();
    let channel = |external: String| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT id FROM channels WHERE external_id=$1")
                .bind(external)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    let call = |channel: i64, user: i64| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, bool>("SELECT direct_call_member($1,$2)")
                .bind(channel)
                .bind(user)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    let send = |channel: i64, user: i64| {
        let pool = pool.clone();
        async move {
            let mut connection = pool.acquire().await.unwrap();
            authorize_send(&mut connection, channel, user)
                .await
                .map_err(|error| error.code)
        }
    };

    // Neither side can start a new conversation. The reviewer is told why;
    // everyone else gets the usual refusal.
    for (from, to, code) in [
        ("review", "dave", "dm_review_account"),
        ("dave", "review", "dm_not_accepted"),
    ] {
        let error = create_conversation(&pool, None, users[from], to)
            .await
            .unwrap_err();
        assert_eq!(
            (error.status, error.code),
            (StatusCode::FORBIDDEN, Some(code)),
            "{from} -> {to}"
        );
    }
    for (owner, target) in [("review", "dave"), ("dave", "review")] {
        let code = if owner == "review" {
            "dm_review_account"
        } else {
            "dm_not_accepted"
        };
        assert_eq!(
            groups::create_group(&pool, users[owner], &[users[target]], None, true)
                .await
                .unwrap_err()
                .code,
            Some(code),
            "{owner} grouping {target}"
        );
    }
    // Existing DMs and groups go quiet: no messages, reactions or calls.
    let spam = channel(spam).await;
    let group = channel(group).await;
    for (dm, user, code) in [
        (spam, "review", "dm_review_account"),
        (spam, "bob", "dm_not_accepted"),
        (group, "review", "dm_review_account"),
        (group, "carol", "dm_not_accepted"),
    ] {
        assert_eq!(send(dm, users[user]).await, Err(Some(code)), "{user}");
        assert!(!call(dm, users[user]).await, "{user} called");
    }
    // Admins and the owner's @grok stay reachable once they accept.
    for name in ["ana", "grok"] {
        let dm = create_conversation(&pool, None, users["review"], name)
            .await
            .unwrap();
        let dm = channel(dm).await;
        assert_eq!(send(dm, users["review"]).await, Ok(()));
        assert!(!call(dm, users["review"]).await, "{name} has not accepted");
        assert_eq!(send(dm, users[name]).await, Ok(()));
        assert!(call(dm, users["review"]).await, "{name}");
    }
    assert!(
        groups::create_group(
            &pool,
            users["review"],
            &[users["ana"], users["grok"]],
            None,
            true
        )
        .await
        .is_ok()
    );
    // Everyone else can still reach each other, through a request even when
    // they share a space: no call rings until it is accepted.
    let bob_carol = create_conversation(&pool, None, users["bob"], "carol")
        .await
        .unwrap();
    let bob_carol = channel(bob_carol).await;
    assert_eq!(send(bob_carol, users["bob"]).await, Ok(()));
    assert!(!call(bob_carol, users["bob"]).await);
    assert_eq!(
        groups::create_group(
            &pool,
            users["bob"],
            &[users["carol"], users["dave"]],
            None,
            true
        )
        .await
        .unwrap_err()
        .code,
        Some("group_not_allowed")
    );
    assert_eq!(send(bob_carol, users["carol"]).await, Ok(()));
    assert!(call(bob_carol, users["bob"]).await);
}
