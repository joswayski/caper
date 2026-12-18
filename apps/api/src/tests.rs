use super::*;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use futures_util::StreamExt;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tower::ServiceExt;

mod channels;
mod reliability;
mod renewal;
mod screen_share;
mod shared;

// Keep exercising the retired demo media state machine without exposing its
// unscoped routes from the production router.
fn app(state: AppState) -> Router {
    test_app(state)
}

struct Mock {
    next: AtomicUsize,
    next_turn: AtomicUsize,
    provisioning: AtomicUsize,
    closes: Mutex<Vec<(String, String)>>,
    /// (operation, provider session) for track and negotiation requests.
    session_calls: std::sync::Mutex<Vec<(&'static str, String)>>,
    /// Provider sessions whose ICE was restarted.
    restarted: std::sync::Mutex<Vec<String>>,
    /// The publisher session of every track pulled.
    pulled_from: std::sync::Mutex<Vec<String>>,
    revocations: Mutex<Vec<String>>,
    remote_offer: AtomicBool,
    block_provision: AtomicBool,
    block_subscription: AtomicBool,
    subscription_started: tokio::sync::Notify,
    subscription_resume: tokio::sync::Notify,
    block_restart: AtomicBool,
    restart_started: tokio::sync::Notify,
    restart_resume: tokio::sync::Notify,
    restart_unauthorized: AtomicBool,
    /// Sessions created from a browser offer (warm sessions).
    connected: AtomicUsize,
}
impl Mock {
    fn new() -> Self {
        Self {
            next: AtomicUsize::new(1),
            next_turn: AtomicUsize::new(1),
            provisioning: AtomicUsize::new(0),
            closes: Mutex::new(vec![]),
            session_calls: std::sync::Mutex::new(vec![]),
            pulled_from: std::sync::Mutex::new(vec![]),
            restarted: std::sync::Mutex::new(vec![]),
            revocations: Mutex::new(vec![]),
            remote_offer: AtomicBool::new(true),
            block_provision: AtomicBool::new(false),
            block_subscription: AtomicBool::new(false),
            subscription_started: tokio::sync::Notify::new(),
            subscription_resume: tokio::sync::Notify::new(),
            block_restart: AtomicBool::new(false),
            restart_started: tokio::sync::Notify::new(),
            restart_resume: tokio::sync::Notify::new(),
            restart_unauthorized: AtomicBool::new(false),
            connected: AtomicUsize::new(1),
        }
    }
}
#[async_trait]
impl Provider for Mock {
    async fn create_session(&self, _: &Config) -> Result<String, ProviderError> {
        self.provisioning.fetch_or(1, Ordering::SeqCst);
        while self.provisioning.load(Ordering::SeqCst) & 2 == 0 {
            tokio::task::yield_now().await;
        }
        while self.block_provision.load(Ordering::SeqCst) {
            tokio::task::yield_now().await;
        }
        Ok(format!("s{}", self.next.fetch_add(1, Ordering::SeqCst)))
    }
    async fn connect_session(
        &self,
        _: &Config,
        offer: &str,
    ) -> Result<(String, Value), ProviderError> {
        // Counts as session provisioning for the concurrency handshake with turn().
        self.provisioning.fetch_or(1, Ordering::SeqCst);
        assert!(!offer.is_empty());
        Ok((
            format!("w{}", self.connected.fetch_add(1, Ordering::SeqCst)),
            json!({"type":"answer","sdp":"answer"}),
        ))
    }
    async fn turn(&self, _: &Config) -> Result<Vec<IceServer>, ProviderError> {
        self.provisioning.fetch_or(2, Ordering::SeqCst);
        while self.provisioning.load(Ordering::SeqCst) & 1 == 0 {
            tokio::task::yield_now().await;
        }
        while self.block_provision.load(Ordering::SeqCst) {
            tokio::task::yield_now().await;
        }
        Ok(vec![IceServer {
            urls: json!(["stun:test"]),
            username: Some(format!(
                "temporary-user-{}",
                self.next_turn.fetch_add(1, Ordering::SeqCst)
            )),
            credential: None,
        }])
    }
    async fn revoke_turn(&self, _: &Config, username: &str) -> Result<(), ProviderError> {
        self.revocations.lock().await.push(username.into());
        Ok(())
    }
    async fn session_tracks(&self, _: &Config, _: &str) -> Result<Value, ProviderError> {
        Ok(json!({"tracks":[]}))
    }
    async fn tracks_new(
        &self,
        _: &Config,
        session: &str,
        body: Value,
    ) -> Result<Value, ProviderError> {
        let operation = if body["tracks"][0]["location"] == "remote" {
            "pull"
        } else {
            "publish"
        };
        self.session_calls
            .lock()
            .unwrap()
            .push((operation, session.into()));
        if operation == "pull" {
            let mut pulled = self.pulled_from.lock().unwrap();
            for track in body["tracks"].as_array().unwrap() {
                pulled.push(track["sessionId"].as_str().unwrap_or_default().into());
            }
        }
        if body["tracks"][0]["location"] == "remote" && body["tracks"].as_array().unwrap().len() > 1
        {
            // A batched pull allocates one receiving MID per requested track.
            let tracks = body["tracks"].as_array().unwrap().iter().enumerate()
                .map(|(i, t)| json!({"location":"remote","sessionId":t["sessionId"],"trackName":t["trackName"],"mid":format!("remote-mid-{i}")}))
                .collect::<Vec<_>>();
            if self.remote_offer.load(Ordering::SeqCst) {
                Ok(
                    json!({"requiresImmediateRenegotiation":true,"tracks":tracks,"sessionDescription":{"type":"offer","sdp":"offer"}}),
                )
            } else {
                Ok(json!({"requiresImmediateRenegotiation":false,"tracks":tracks}))
            }
        } else if body["tracks"][0]["location"] == "remote" {
            if self.block_subscription.load(Ordering::SeqCst) {
                self.subscription_started.notify_one();
                self.subscription_resume.notified().await;
            }
            if self.remote_offer.load(Ordering::SeqCst) {
                Ok(
                    json!({"requiresImmediateRenegotiation":true,"tracks":[{"mid":"remote-mid"}],"sessionDescription":{"type":"offer","sdp":"offer"}}),
                )
            } else {
                Ok(json!({"requiresImmediateRenegotiation":false,"tracks":[{"mid":"remote-mid"}]}))
            }
        } else {
            let tracks: Vec<_> = body["tracks"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| json!({"mid":t["mid"]}))
                .collect();
            Ok(json!({"tracks":tracks,"sessionDescription":{"type":"answer","sdp":"answer"}}))
        }
    }
    async fn restart_ice(
        &self,
        _: &Config,
        session: &str,
        body: Value,
    ) -> Result<Value, ProviderError> {
        assert_eq!(body["autoDiscover"], true);
        self.restarted.lock().unwrap().push(session.into());
        if self.block_restart.load(Ordering::SeqCst) {
            self.restart_started.notify_one();
            self.restart_resume.notified().await;
        }
        if self.restart_unauthorized.load(Ordering::SeqCst) {
            return Err(ProviderError::Request(Box::new(ProviderFailure {
                id: Uuid::new_v4(),
                operation: "restart_ice",
                kind: "http",
                status: Some(401),
                ray: None,
                code: None,
                elapsed_ms: None,
            })));
        }
        Ok(json!({"tracks":[],"sessionDescription":{"type":"answer","sdp":"answer"}}))
    }
    async fn negotiate(&self, _: &Config, session: &str, _: Value) -> Result<Value, ProviderError> {
        self.session_calls
            .lock()
            .unwrap()
            .push(("negotiate", session.into()));
        Ok(json!({}))
    }
    async fn close(&self, _: &Config, s: &str, m: &str) -> Result<Value, ProviderError> {
        self.closes.lock().await.push((s.into(), m.into()));
        Ok(json!({"tracks":[{"mid":m}]}))
    }
}
fn state() -> (AppState, Arc<Mock>) {
    let m = Arc::new(Mock::new());
    (AppState::new(Config::test(true), m.clone()), m)
}
async fn call(
    app: Router,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut b = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json");
    if let Some(t) = token {
        b = b.header("x-caper-media-token", t);
    }
    let response = app
        .oneshot(b.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), BODY_LIMIT).await.unwrap();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        // Extractor rejections are plain text; keep them for status assertions.
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()))
    };
    (status, value)
}
async fn joined(s: &AppState, name: &str) -> Value {
    tokio::time::timeout(
        Duration::from_secs(1),
        call(
            app(s.clone()),
            "POST",
            "/api/media/join",
            None,
            json!({"name":name}),
        ),
    )
    .await
    .expect("session and TURN provisioning should run concurrently")
    .1
}

#[tokio::test]
async fn turn_cache_and_restart_replay_preserve_session_until_ack() {
    let (state, mock) = state();
    let joined = joined(&state, "renewing").await;
    let token = joined["token"].as_str().unwrap();
    let generation = joined["turn"]["generation"].clone();
    assert!(joined["turn"]["refreshAfterMs"].as_u64().unwrap() > 0);

    let (status, cached) = call(
        app(state.clone()),
        "POST",
        "/api/media/turn",
        Some(token),
        json!({"generation":generation}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cached["turn"]["generation"], generation);
    assert_eq!(
        mock.next_turn.load(Ordering::SeqCst),
        2,
        "cache hit must not mint"
    );

    let sdp = "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:historic\r\na=recvonly\r\n";
    let request = json!({"generation":generation,"sequence":1,"sessionDescription":{"type":"offer","sdp":sdp}});
    let (status, answer) = call(
        app(state.clone()),
        "POST",
        "/api/media/restart-ice",
        Some(token),
        request.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(answer["tracks"], json!([]));
    let (status, replay) = call(
        app(state.clone()),
        "POST",
        "/api/media/restart-ice",
        Some(token),
        request,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(replay, answer);
    let (status, _) = call(
        app(state.clone()),
        "POST",
        "/api/media/snapshot",
        Some(token),
        json!({}),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "heartbeats remain available while restart awaits ACK"
    );
    let (status, _) = call(
        app(state.clone()),
        "POST",
        "/api/media/restart-ice-ack",
        Some(token),
        json!({"generation":generation,"sequence":1}),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        app(state),
        "POST",
        "/api/media/restart-ice-ack",
        Some(token),
        json!({"generation":generation,"sequence":1}),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn restart_rejects_unsafe_sdp_and_mismatched_replays() {
    let (state, _) = state();
    let joined = joined(&state, "safe").await;
    let token = joined["token"].as_str().unwrap();
    let generation = joined["turn"]["generation"].clone();
    // Video sections are allowed (screen shares); other media and sending on
    // an unpublished MID are not.
    for sdp in [
        "v=0\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\na=mid:d\r\na=sendrecv\r\n",
        "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=mid:v\r\na=sendonly\r\n",
        "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:new\r\na=sendonly\r\n",
        "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:x\r\n",
    ] {
        let (status, _) = call(app(state.clone()), "POST", "/api/media/restart-ice", Some(token), json!({"generation":generation,"sequence":1,"sessionDescription":{"type":"offer","sdp":sdp}})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let good = "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:old\r\na=inactive\r\n";
    assert_eq!(call(app(state.clone()), "POST", "/api/media/restart-ice", Some(token), json!({"generation":generation,"sequence":1,"sessionDescription":{"type":"offer","sdp":good}})).await.0, StatusCode::OK);
    let changed = good.replace("inactive", "recvonly");
    assert_eq!(call(app(state), "POST", "/api/media/restart-ice", Some(token), json!({"generation":generation,"sequence":1,"sessionDescription":{"type":"offer","sdp":changed}})).await.0, StatusCode::CONFLICT);
}

#[tokio::test]
async fn profile_format_validation_happens_in_the_app_before_database_access() {
    let (state, _) = state();
    let router = app(state);
    for (username, display_name) in [
        ("ab".to_owned(), "Other".to_owned()),
        ("with-hyphen".to_owned(), "Other".to_owned()),
        ("a".repeat(33), "Other".to_owned()),
        ("other".to_owned(), "  ".to_owned()),
        ("other".to_owned(), "🌱".repeat(65)),
        ("other".to_owned(), "line\nbreak".to_owned()),
        ("other".to_owned(), "admin\u{202E}nimda".to_owned()),
        ("other".to_owned(), "\u{3164}".to_owned()),
        ("other".to_owned(), "Jo\u{200B}se".to_owned()),
    ] {
        let (status, _) = call(
            router.clone(),
            "POST",
            "/api/account/profile",
            None,
            json!({"username":username,"displayName":display_name}),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}

#[tokio::test]
async fn profile_rejects_reserved_names_before_database_access() {
    let (mut state, _) = state();
    state.reserved_usernames = accounts::ReservedUsernames::from_env(
        &RuntimeEnvironment::from_values_for_test([("RESERVED_USERNAMES", " HelpDesk ")]),
    );
    let router = app(state);
    for username in [
        " CaPeR ",
        "CAPERS",
        "ADMIN",
        "admins",
        " AdMiNiStRaToR ",
        "administrators",
        "feedback",
        "SUPPORT",
        "mod",
        "mods",
        "MODERATOR",
        "moderators",
        "SECURITY",
        "staff",
        "JOSE",
        "caperchat",
        "aaron",
        "joswayski",
        "official",
        "SYSTEM",
        "TRUST",
        "team",
        "safety",
        " CAPER_SUPPORT ",
        "caper_feedback",
        "HELPDESK",
    ] {
        let (status, body) = call(
            router.clone(),
            "POST",
            "/api/account/profile",
            None,
            json!({"username":username,"displayName":"Someone"}),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{username}");
        assert_eq!(body["error"], "username unavailable");
    }
    for username in ["supporter", "moderator2", "caper_supporter"] {
        let (status, _) = call(
            router.clone(),
            "POST",
            "/api/account/profile",
            None,
            json!({"username":username,"displayName":"Someone"}),
        )
        .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{username}");
    }
}

#[tokio::test]
async fn profile_keeps_an_existing_reserved_username_before_database_access() {
    let (mut state, _) = state();
    state.reserved_usernames = accounts::ReservedUsernames::from_env(
        &RuntimeEnvironment::from_values_for_test([("RESERVED_USERNAMES", "test")]),
    );
    let (status, _) = call(
        app(state),
        "POST",
        "/api/account/profile",
        None,
        json!({"username":" TEST ","displayName":"Updated Name"}),
    )
    .await;
    // The authenticated fixture owns "test"; validation must reach persistence.
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable Postgres DATABASE_URL"]
async fn account_quick_reactions_follow_the_last_30_days_of_own_reactions(pool: sqlx::PgPool) {
    let mut users = Vec::new();
    for name in ["quick-reactor", "quick-other", "quick-once", "quick-none"] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO public.users(external_id,username,display_name) VALUES ($1,replace($1,'-','_'),$1) RETURNING id",
        )
        .bind(name)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES ($1,$2,now()+interval '1 hour')")
            .bind(Sha256::digest(name.as_bytes()).as_slice()).bind(id).execute(&pool).await.unwrap();
        users.push(id);
    }
    let (reactor, other, once) = (users[0], users[1], users[2]);
    let space: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES ('quick-space','Quick',$1) RETURNING id")
        .bind(reactor).fetch_one(&pool).await.unwrap();
    let channel: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name) VALUES ('quick-channel',$1,'quick') RETURNING id")
        .bind(space).fetch_one(&pool).await.unwrap();
    let session: i64 = sqlx::query_scalar("INSERT INTO public.chat_sessions(external_id,token_hash,name,user_id) VALUES ('quick-session','\\x00','Quick',$1) RETURNING id")
        .bind(reactor).fetch_one(&pool).await.unwrap();
    let mut messages = Vec::new();
    for seq in 1..=8_i64 {
        messages.push(sqlx::query_scalar::<_, i64>(
            "INSERT INTO public.messages(external_id,channel_id,session_id,user_id,client_message_id,request_hash,channel_seq,payload)
             VALUES ($1,$2,$3,$4,gen_random_uuid(),'\\x00',$5,'{}') RETURNING id",
        )
        .bind(format!("quick-message-{seq}")).bind(channel).bind(session).bind(reactor).bind(seq)
        .fetch_one(&pool).await.unwrap());
    }
    // (user, emoji, message index, age in days, removed)
    let rows: &[(i64, &str, usize, i64, bool)] = &[
        // Three messages: the most used.
        (reactor, "🔥", 0, 1, false),
        (reactor, "🔥", 1, 2, false),
        (reactor, "🔥", 2, 3, false),
        // Two messages, one since removed: removed reactions still count.
        (reactor, "🎉", 0, 5, true),
        (reactor, "🎉", 1, 6, false),
        // Toggled five times on one message: one use, so not ahead of 🎉.
        (reactor, "👍", 3, 20, true),
        (reactor, "👍", 3, 20, true),
        (reactor, "👍", 3, 20, true),
        (reactor, "👍", 3, 20, true),
        (reactor, "👍", 3, 20, false),
        // Also one use, but more recent than 👍: it wins the tie.
        (reactor, "🙌", 4, 10, false),
        // Many uses, all older than 30 days.
        (reactor, "🚀", 0, 31, false),
        (reactor, "🚀", 1, 40, false),
        (reactor, "🚀", 2, 45, false),
        (reactor, "🚀", 3, 50, false),
        (reactor, "🚀", 4, 60, false),
        // Someone else's favourite.
        (other, "❤️", 0, 1, false),
        (other, "❤️", 1, 1, false),
        (other, "❤️", 2, 1, false),
        (other, "❤️", 3, 1, false),
        (other, "❤️", 4, 1, false),
        (once, "😂", 5, 1, false),
    ];
    for &(user, emoji, message, days, removed) in rows {
        sqlx::query(
            "INSERT INTO public.message_reactions(message_id,emoji,user_id,created_at,deleted_at)
             VALUES ($1,$2,$3,now()-make_interval(days => $4::int),CASE WHEN $5 THEN now() END)",
        )
        .bind(messages[message])
        .bind(emoji)
        .bind(user)
        .bind(days as i32)
        .bind(removed)
        .execute(&pool)
        .await
        .unwrap();
    }
    let (mut state, _) = state();
    state.database = Some(pool.clone());
    state.auth = auth::AuthVerifier::new();
    let router = app(state);
    let quick = |token: &'static str| {
        let router = router.clone();
        async move {
            let response = router
                .oneshot(
                    Request::builder()
                        .uri("/api/account/me")
                        .header("authorization", format!("Bearer {token}"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let body: Value =
                serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap())
                    .unwrap();
            body["quickReactions"].clone()
        }
    };
    assert_eq!(quick("quick-reactor").await, json!(["🔥", "🎉", "🙌"]));
    // Fewer than three of your own: defaults fill in, without repeating yours.
    assert_eq!(quick("quick-once").await, json!(["😂", "👍", "❤️"]));
    assert_eq!(quick("quick-none").await, json!(["👍", "❤️", "😂"]));
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable Postgres DATABASE_URL"]
async fn regenerate_avatar_changes_saved_mascot_and_never_replaces_a_photo(pool: sqlx::PgPool) {
    let user_id: i64 = sqlx::query_scalar(
        "INSERT INTO public.users(external_id,username,display_name,avatar_id)
         VALUES ('regenerate-fixture','regen','Regenerate',799) RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES ($1,$2,now()+interval '1 hour')")
        .bind(Sha256::digest(b"regenerate-session").as_slice()).bind(user_id)
        .execute(&pool).await.unwrap();
    let (mut state, _) = state();
    state.database = Some(pool.clone());
    state.auth = auth::AuthVerifier::new();
    let router = app(state);
    let send = |token: Option<&str>| {
        let mut request = Request::builder()
            .method("POST")
            .uri("/api/account/avatar/regenerate");
        if let Some(token) = token {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        router.clone().oneshot(request.body(Body::empty()).unwrap())
    };
    assert_eq!(send(None).await.unwrap().status(), StatusCode::UNAUTHORIZED);
    let mut previous = 799;
    for _ in 0..20 {
        let response = send(Some("regenerate-session")).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 8192).await.unwrap()).unwrap();
        let next = body["avatarId"].as_i64().unwrap();
        assert!((0..800).contains(&next));
        assert_ne!(next, previous);
        assert_eq!(body["username"], "regen");
        assert_eq!(body["displayName"], "Regenerate");
        let saved: i16 = sqlx::query_scalar("SELECT avatar_id FROM public.users WHERE id=$1")
            .bind(user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(i64::from(saved), next);
        previous = next;
    }
    sqlx::query("INSERT INTO public.assets(external_id,owner_id,purpose,kind,content_type,filename,byte_size,uploaded_at)
        VALUES ('custom-picture',$1,'avatar','image','image/png','avatar.png',1,now())")
        .bind(user_id).execute(&pool).await.unwrap();
    sqlx::query("UPDATE public.users SET avatar_asset='custom-picture' WHERE id=$1")
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        send(Some("regenerate-session")).await.unwrap().status(),
        StatusCode::CONFLICT
    );
    let saved = accounts::load(&pool, user_id).await.unwrap().unwrap();
    assert_eq!(i64::from(saved.avatar_id), previous);
    assert_eq!(saved.avatar_asset.as_deref(), Some("custom-picture"));
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable Postgres DATABASE_URL"]
async fn profile_save_commits_names_and_picture_atomically(pool: sqlx::PgPool) {
    let owner: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name,avatar_id) VALUES ('draft-owner','draft_owner','Original',799) RETURNING id")
        .fetch_one(&pool).await.unwrap();
    let other: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES ('draft-other','taken_name','Other') RETURNING id")
        .fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES ($1,$2,now()+interval '1 hour')")
        .bind(Sha256::digest(b"draft-session").as_slice()).bind(owner).execute(&pool).await.unwrap();
    for (id, user, uploaded) in [
        ("owned-picture", owner, true),
        ("foreign-picture", other, true),
        ("unfinished-picture", owner, false),
    ] {
        sqlx::query("INSERT INTO public.assets(external_id,owner_id,purpose,kind,content_type,filename,byte_size,uploaded_at) VALUES ($1,$2,'avatar','image','image/png','a.png',1,CASE WHEN $3 THEN now() END)")
            .bind(id).bind(user).bind(uploaded).execute(&pool).await.unwrap();
    }
    let (mut state, _) = state();
    state.database = Some(pool.clone());
    state.auth = auth::AuthVerifier::new();
    let router = app(state);
    let send = |username: &str,
                asset: Option<&str>,
                avatar_id: i16,
                expected_id: i16,
                expected_asset: Option<&str>| {
        router.clone().oneshot(Request::builder().method("POST").uri("/api/account/profile")
            .header("content-type", "application/json").header("authorization", "Bearer draft-session")
            .body(Body::from(json!({"username":username,"displayName":"Updated","avatar":{
                "avatarId":avatar_id,"avatarAsset":asset,"expectedAvatarId":expected_id,"expectedAvatarAsset":expected_asset
            }}).to_string())).unwrap())
    };
    for (username, asset, avatar_id, expected_id, status) in [
        (
            "taken_name",
            Some("owned-picture"),
            17,
            799,
            StatusCode::CONFLICT,
        ),
        (
            "draft_owner",
            Some("foreign-picture"),
            17,
            799,
            StatusCode::NOT_FOUND,
        ),
        (
            "draft_owner",
            Some("unfinished-picture"),
            17,
            799,
            StatusCode::NOT_FOUND,
        ),
        ("draft_owner", None, 800, 799, StatusCode::BAD_REQUEST),
        ("draft_owner", None, 17, 798, StatusCode::CONFLICT),
    ] {
        assert_eq!(
            send(username, asset, avatar_id, expected_id, None)
                .await
                .unwrap()
                .status(),
            status
        );
        let saved = accounts::load(&pool, owner).await.unwrap().unwrap();
        assert_eq!(saved.display_name.as_deref(), Some("Original"));
        assert_eq!(saved.avatar_id, 799);
        assert!(saved.avatar_asset.is_none());
    }
    assert_eq!(
        send("draft_owner", Some("owned-picture"), 17, 799, None)
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let saved = accounts::load(&pool, owner).await.unwrap().unwrap();
    assert_eq!(saved.display_name.as_deref(), Some("Updated"));
    assert_eq!(saved.avatar_id, 17);
    assert_eq!(saved.avatar_asset.as_deref(), Some("owned-picture"));
    // A stale editor cannot silently remove that photo, even with the right mascot ID.
    let response = send("draft_owner", None, 0, 17, None).await.unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), BODY_LIMIT).await.unwrap()).unwrap();
    assert_eq!(body["code"], "profile_changed");
    assert_eq!(
        send("draft_owner", None, 0, 17, Some("owned-picture"))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let saved = accounts::load(&pool, owner).await.unwrap().unwrap();
    assert_eq!(saved.avatar_id, 0);
    assert!(saved.avatar_asset.is_none());
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable Postgres DATABASE_URL"]
async fn profile_updates_preserve_reserved_names_but_reject_new_claims(pool: sqlx::PgPool) {
    let user_id: i64 = sqlx::query_scalar(
        "INSERT INTO public.users(external_id) VALUES ('profile-fixture') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES ($1,$2,now()+interval '1 hour')")
        .bind(Sha256::digest(b"profile-session").as_slice())
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
    let (mut state, _) = state();
    state.database = Some(pool.clone());
    state.auth = auth::AuthVerifier::new();
    let router = app(state);
    for (current, requested, succeeds, expected_username) in [
        (Some("support"), " SUPPORT ", true, Some("support")),
        (Some("trust"), " TrUsT ", true, Some("trust")),
        (Some("support"), "available", true, Some("available")),
        (None, "available", true, Some("available")),
        (None, "support", false, None),
        (None, "trust", false, None),
        (Some("alice"), "support", false, Some("alice")),
        (Some("support"), "admin", false, Some("support")),
        (Some("alice"), "trust", false, Some("alice")),
    ] {
        sqlx::query("UPDATE public.users SET username=$2,display_name='Original Name' WHERE id=$1")
            .bind(user_id)
            .bind(current)
            .execute(&pool)
            .await
            .unwrap();
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/account/profile")
                    .header("content-type", "application/json")
                    .header("cookie", "caper_session=profile-session")
                    .body(Body::from(
                        json!({"username":requested,"displayName":" Updated Name "}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            if succeeds {
                StatusCode::OK
            } else {
                StatusCode::CONFLICT
            },
            "{current:?} -> {requested}",
        );
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), BODY_LIMIT).await.unwrap())
                .unwrap();
        if succeeds {
            assert_eq!(body["username"], expected_username.unwrap());
            assert_eq!(body["displayName"], "Updated Name");
        } else {
            assert_eq!(body["error"], "username unavailable");
        }
        let saved: (Option<String>, String) =
            sqlx::query_as("SELECT username,display_name FROM public.users WHERE id=$1")
                .bind(user_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(saved.0.as_deref(), expected_username);
        assert_eq!(
            saved.1,
            if succeeds {
                "Updated Name"
            } else {
                "Original Name"
            }
        );
    }
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable Postgres DATABASE_URL"]
async fn profile_keeps_an_unchanged_legacy_display_name_but_rejects_new_hidden_characters(
    pool: sqlx::PgPool,
) {
    let user_id: i64 = sqlx::query_scalar(
        "INSERT INTO public.users(external_id,username,display_name) VALUES ('legacy-name','legacy',$1) RETURNING id",
    )
    .bind("Legacy\u{200B}Name")
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES ($1,$2,now()+interval '1 hour')")
        .bind(Sha256::digest(b"legacy-session").as_slice())
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
    let (mut state, _) = state();
    state.database = Some(pool.clone());
    state.auth = auth::AuthVerifier::new();
    let router = app(state);
    for (username, display_name, expected) in [
        ("renamed", " Legacy\u{200B}Name ", StatusCode::OK),
        ("renamed", "Other\u{200B}Name", StatusCode::BAD_REQUEST),
        ("renamed", "Legacy\u{202E}Name", StatusCode::BAD_REQUEST),
        ("renamed", "Fresh Name 👩🏽‍💻", StatusCode::OK),
        ("renamed", "Legacy\u{200B}Name", StatusCode::BAD_REQUEST),
    ] {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/account/profile")
                    .header("content-type", "application/json")
                    .header("cookie", "caper_session=legacy-session")
                    .body(Body::from(
                        json!({"username":username,"displayName":display_name}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), expected, "{display_name:?}");
    }
    let saved: (String, String) =
        sqlx::query_as("SELECT username,display_name FROM public.users WHERE id=$1")
            .bind(user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(saved, ("renamed".into(), "Fresh Name 👩🏽‍💻".into()));
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable Postgres DATABASE_URL"]
async fn loading_the_account_records_the_country_it_is_used_from(pool: sqlx::PgPool) {
    let user_id: i64 = sqlx::query_scalar(
        "INSERT INTO public.users(external_id,username,display_name) VALUES ('roamer','roamer','Roamer') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES ($1,$2,now()+interval '1 hour')")
        .bind(Sha256::digest(b"roamer-session").as_slice())
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
    // Squishes from before countries were counted, and France's own so far.
    sqlx::query("INSERT INTO public.user_caper_squishes(user_id,squishes,flings) VALUES ($1,12,2)")
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO public.caper_squish_countries(country,squishes,flings) VALUES ('FR',5,1)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (mut state, _) = state();
    state.database = Some(pool.clone());
    state.auth = auth::AuthVerifier::new();
    let router = app(state);
    let country = || async {
        sqlx::query_as::<_, (Option<String>, Option<chrono::DateTime<chrono::Utc>>)>(
            "SELECT country, country_updated_at FROM public.users WHERE id=$1",
        )
        .bind(user_id)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    // Unknown, Tor, malformed and missing locations leave it unset; the
    // account itself never mentions a country.
    for header in [
        Some("fr"),
        Some("XX"),
        Some("T1"),
        Some("FRA"),
        None,
        Some("CA"),
    ] {
        let mut request = Request::builder()
            .uri("/api/account/me")
            .header("authorization", "Bearer roamer-session");
        if let Some(value) = header {
            request = request.header("cf-ipcountry", value);
        }
        let response = router
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        assert!(!String::from_utf8_lossy(&body).contains("country"));
        let (code, updated) = country().await;
        let expected = match header {
            Some("CA") => "CA",
            _ => "FR",
        };
        assert_eq!(code.as_deref(), Some(expected), "{header:?}");
        assert!(updated.is_some());
    }
    // The same country again writes nothing.
    let before = country().await.1;
    router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/account/me")
                .header("authorization", "Bearer roamer-session")
                .header("cf-ipcountry", "CA")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(country().await.1, before);
    // The account's earlier squishes went to its first country, once; moving
    // to another country later credits nothing.
    let countries: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT country, squishes, flings FROM public.caper_squish_countries ORDER BY country",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(countries, vec![("FR".into(), 17, 3)]);
}

#[tokio::test]
async fn deployed_auth_policy_keeps_health_public_and_fails_closed() {
    let (mut state, _) = state();
    state.auth = auth::AuthVerifier::new();
    let router = app(state);
    for path in ["/health", "/api/health"] {
        let health = router
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(health.status(), StatusCode::NO_CONTENT);
    }
    let missing = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/account/me")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::UNAUTHORIZED);
    let unavailable = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/account/me")
                .header("authorization", "Bearer not-a-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unavailable.status(), StatusCode::SERVICE_UNAVAILABLE);
    for (path, body) in [
        (
            "/api/auth/email/request",
            json!({"email":"person@example.com"}),
        ),
        (
            "/api/auth/email/verify",
            json!({"challengeId":Uuid::new_v4(),"code":"123456","tokenTransport":"bearer"}),
        ),
    ] {
        assert_eq!(
            call(router.clone(), "POST", path, None, body).await.0,
            StatusCode::SERVICE_UNAVAILABLE
        );
    }
}

#[tokio::test]
async fn public_api_rejects_cookies_legacy_headers_and_media_tokens_as_account_auth() {
    let (mut state, _) = state();
    state.auth = auth::AuthVerifier::new();
    let router = app(state);
    for (method, path) in [("GET", "/api/account/me"), ("POST", "/api/account/profile")] {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .header("host", "api.caper.chat")
                    .header("cookie", "wos-session=fixture")
                    .header("x-caper-account-token", "legacy-token")
                    .header("x-caper-media-token", "call-capability")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(response.headers()["cache-control"], "no-store");
    }
}

#[tokio::test]
async fn production_router_does_not_expose_demo_media_or_general_chat() {
    let (state, _) = state();
    let router = super::app(state);
    for (method, path) in [
        ("GET", "/api/media/status"),
        ("POST", "/api/media/join"),
        ("GET", "/api/media/events"),
        ("GET", "/api/chat/general"),
    ] {
        assert_eq!(
            call(router.clone(), method, path, None, json!({})).await.0,
            StatusCode::NOT_FOUND,
            "{method} {path} must remain unscoped and closed"
        );
    }
}

#[tokio::test]
async fn guest_voice_works_without_account_auth_and_requires_call_capabilities() {
    let (mut s, _) = state();
    s.auth = auth::AuthVerifier::new();
    let router = app(s.clone());
    let (status, body) = call(router.clone(), "GET", "/api/media/status", None, json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["enabled"], true);
    for name in ["".to_owned(), "   ".into(), "x".repeat(65), "a\nb".into()] {
        let (status, _) = call(
            router.clone(),
            "POST",
            "/api/media/join",
            None,
            json!({"name":name}),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let a = joined(&s, "  Jose 🌱  ").await;
    let b = joined(&s, &"x".repeat(64)).await;
    assert_ne!(a["token"], b["token"]);
    let token = a["token"].as_str().expect("guest receives capability");
    for invalid in [None, Some("invented-token")] {
        let (status, _) = call(
            router.clone(),
            "POST",
            "/api/media/snapshot",
            invalid,
            json!({}),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, _) = call(
            router.clone(),
            "GET",
            "/api/media/events",
            invalid,
            json!({}),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, roster) = call(
        router.clone(),
        "POST",
        "/api/media/snapshot",
        Some(token),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        roster["participants"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "Jose 🌱")
    );
    let (status, _) = call(
        router.clone(),
        "POST",
        "/api/media/leave",
        Some(token),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        router,
        "POST",
        "/api/media/snapshot",
        Some(token),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn authenticated_join_uses_the_account_display_name_without_country() {
    let (s, _) = state();
    for (header, value) in [
        ("authorization", "Bearer test-fixture"),
        ("cookie", "caper_session=test-fixture"),
    ] {
        let response = app(s.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/media/join")
                    .header("content-type", "application/json")
                    .header(header, value)
                    .header("cf-ipcountry", "US")
                    .body(Body::from(json!({"name":"Random Guest"}).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let joined: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), BODY_LIMIT).await.unwrap())
                .unwrap();
        let snapshot = call(
            app(s.clone()),
            "POST",
            "/api/media/snapshot",
            Some(joined["token"].as_str().unwrap()),
            json!({}),
        )
        .await
        .1;

        assert!(
            snapshot["participants"].as_array().unwrap().iter().all(
                |participant| participant["name"] == "Test User"
                    && participant["avatarId"] == 42
                    && participant.get("countryCode").is_none()
                    && participant.get("token").is_none()
                    && participant.get("account_session").is_none()
            )
        );

        let presence = call(
            app(s.clone()),
            "GET",
            "/api/media/presence",
            None,
            json!({}),
        )
        .await
        .1;
        assert!(
            presence["participants"].as_array().unwrap().iter().all(
                |participant| participant["avatarId"] == 42
                    && participant.get("countryCode").is_none()
                    && participant.get("token").is_none()
                    && participant.get("account_session").is_none()
            )
        );
    }
}

#[tokio::test]
async fn account_channel_join_never_falls_back_to_a_submitted_name() {
    let (mut s, _) = state();
    // Dispatch verified the session, but this lookup fails (as in an outage).
    s.media_channel = Some("channel00001".into());
    s.media_session = Some(b"authenticated-channel-session".to_vec());
    s.auth = auth::AuthVerifier::new();
    let response = app(s)
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/media/join")
                .header("content-type", "application/json")
                .header("authorization", "Bearer test-fixture")
                .body(Body::from(json!({"name":"Caper Support"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn one_account_cannot_hold_the_room_or_spend_its_join_budget() {
    let (s, _) = state();
    let join = || async {
        let response = app(s.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/media/join")
                    .header("content-type", "application/json")
                    .header("authorization", "Bearer test-fixture")
                    .body(Body::from(json!({"name":"Test User"}).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), BODY_LIMIT).await.unwrap())
                .unwrap();
        (status, body)
    };
    let mut tokens = Vec::new();
    for _ in 0..MAX_ACCOUNT_SLOTS {
        let (status, joined) = join().await;
        assert_eq!(status, StatusCode::OK, "{joined}");
        tokens.push(joined["token"].as_str().unwrap().to_owned());
    }
    assert_eq!(
        join().await,
        (
            StatusCode::CONFLICT,
            json!({"error":"already in this call on too many devices"})
        )
    );
    // Others can still join the room.
    assert!(joined(&s, "Someone else").await["token"].is_string());
    // Presence marks the account's own seats for that account only.
    s.read(|r| {
        let user = r.participants.values().find_map(|p| p.user_id).unwrap();
        let own = |viewer| {
            presence_snapshot(r, viewer)["participants"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| {
                    p["name"].as_str().unwrap().to_owned()
                        + if p["own"] == json!(true) { "*" } else { "" }
                })
                .collect::<std::collections::BTreeSet<_>>()
        };
        assert_eq!(
            own(Some(user)),
            ["Someone else".to_owned(), "Test User*".to_owned()].into()
        );
        assert_eq!(
            own(Some(user + 1)),
            ["Someone else".to_owned(), "Test User".to_owned()].into()
        );
        assert_eq!(
            own(None),
            ["Someone else".to_owned(), "Test User".to_owned()].into()
        );
        Ok(())
    })
    .await
    .unwrap();
    // Joining and leaving can't spend the whole room's join budget either.
    for token in tokens {
        let (status, _) = call(
            app(s.clone()),
            "POST",
            "/api/media/leave",
            Some(&token),
            json!({}),
        )
        .await;
        assert!(status.is_success());
    }
    for _ in MAX_ACCOUNT_SLOTS..ACCOUNT_JOIN_LIMIT_PER_MINUTE {
        let (status, joined) = join().await;
        assert_eq!(status, StatusCode::OK, "{joined}");
        call(
            app(s.clone()),
            "POST",
            "/api/media/leave",
            joined["token"].as_str(),
            json!({}),
        )
        .await;
    }
    assert_eq!(join().await.0, StatusCode::TOO_MANY_REQUESTS);
    assert!(joined(&s, "Another person").await["token"].is_string());
}

#[tokio::test]
async fn stored_participant_without_avatar_id_decodes_and_omits_avatar() {
    let (s, _) = state();
    joined(&s, "legacy").await;
    let registry = s.registry.lock().await.clone();
    let mut stored = serde_json::to_value(registry).unwrap();
    let participant = stored["participants"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .next()
        .unwrap()
        .as_object_mut()
        .unwrap();
    participant.remove("avatar_id");
    let decoded: Registry = serde_json::from_value(stored).unwrap();

    for snapshot in [public_snapshot(&decoded), presence_snapshot(&decoded, None)] {
        let participant = snapshot["participants"][0].as_object().unwrap();
        assert!(participant.get("avatarId").is_none());
        assert!(participant.get("token").is_none());
        assert!(participant.get("account_session").is_none());
    }
}

#[tokio::test]
async fn account_channel_join_without_account_header_omits_country() {
    let (mut s, _) = state();
    // Channel dispatch has already authenticated the account before calling join.
    s.media_session = Some(b"authenticated-channel-session".to_vec());
    let response = app(s.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/media/join")
                .header("content-type", "application/json")
                .header("cf-ipcountry", "US")
                .body(Body::from(json!({"name":"Channel member"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let joined: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), BODY_LIMIT).await.unwrap()).unwrap();
    let snapshot = call(
        app(s),
        "POST",
        "/api/media/snapshot",
        Some(joined["token"].as_str().unwrap()),
        json!({}),
    )
    .await
    .1;
    assert_eq!(snapshot["participants"].as_array().unwrap().len(), 1);
    assert!(snapshot["participants"][0].get("countryCode").is_none());
}

#[tokio::test]
async fn snapshots_ignore_location_headers_and_old_stored_country() {
    let (s, _) = state();
    let join = |name: &str, country: &str| {
        Request::builder()
            .method("POST")
            .uri("/api/media/join")
            .header("content-type", "application/json")
            .header("cf-ipcountry", country)
            .body(Body::from(json!({"name":name}).to_string()))
            .unwrap()
    };

    let located_response = app(s.clone()).oneshot(join("located", "US")).await.unwrap();
    let located: Value = serde_json::from_slice(
        &to_bytes(located_response.into_body(), BODY_LIMIT)
            .await
            .unwrap(),
    )
    .unwrap();
    let unknown_response = app(s.clone()).oneshot(join("unknown", "XX")).await.unwrap();
    let unknown: Value = serde_json::from_slice(
        &to_bytes(unknown_response.into_body(), BODY_LIMIT)
            .await
            .unwrap(),
    )
    .unwrap();
    let snapshot = call(
        app(s.clone()),
        "POST",
        "/api/media/snapshot",
        Some(located["token"].as_str().unwrap()),
        json!({}),
    )
    .await
    .1;
    let participants = snapshot["participants"].as_array().unwrap();
    assert_eq!(participants.len(), 2);
    assert!(
        participants
            .iter()
            .any(|participant| participant["id"] == unknown["id"])
    );
    assert!(
        participants
            .iter()
            .all(|participant| participant.get("countryCode").is_none())
    );

    let mut stored = serde_json::to_value(s.registry.lock().await.clone()).unwrap();
    for participant in stored["participants"].as_object_mut().unwrap().values_mut() {
        participant["country_code"] = json!("US");
    }
    let decoded: Registry = serde_json::from_value(stored).unwrap();
    for projection in [public_snapshot(&decoded), presence_snapshot(&decoded, None)] {
        assert_eq!(projection["participants"].as_array().unwrap().len(), 2);
        assert!(
            projection["participants"]
                .as_array()
                .unwrap()
                .iter()
                .all(|participant| participant.get("countryCode").is_none())
        );
    }
    assert!(
        !serde_json::to_string(&decoded)
            .unwrap()
            .contains("country_code")
    );
}

#[tokio::test]
async fn public_presence_shows_voice_participants_without_tracks_or_authentication() {
    let (s, _) = state();
    let participant = joined(&s, "visible").await;
    let token = participant["token"].as_str().unwrap();
    assert_eq!(monitor_joined(&s, token, "sender").await.0, StatusCode::OK);
    let response = app(s)
        .oneshot(
            Request::builder()
                .uri("/api/media/presence")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let presence: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), BODY_LIMIT).await.unwrap()).unwrap();
    let visible = &presence["participants"][0];
    assert_eq!(visible["id"], participant["id"]);
    assert_eq!(visible["name"], "visible");
    assert!(visible.get("tracks").is_none());
    assert_eq!(presence["participants"].as_array().unwrap().len(), 1);
}

async fn exercise_voice_session_duration(a: &AppState, b: &AppState) {
    assert!(
        a.read(|r| Ok(presence_snapshot(r, None))).await.unwrap()["sessionStartedAt"].is_null()
    );
    let clicked = Timestamp::now() - Duration::from_millis(2_345);
    let mut updates = b.room_updates();
    let (status, first) = call(
        app(a.clone()),
        "POST",
        "/api/media/join",
        None,
        json!({"name":"first","joinStartedAt":clicked}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    tokio::time::timeout(Duration::from_secs(3), updates.changed())
        .await
        .unwrap()
        .unwrap();
    b.read(|r| {
        for snapshot in [public_snapshot(r), presence_snapshot(r, None)] {
            assert_eq!(snapshot["sessionStartedAt"], json!(clicked));
        }
        Ok(())
    })
    .await
    .unwrap();
    let first_id: Uuid = first["id"].as_str().unwrap().parse().unwrap();
    let started = Timestamp::now() - Duration::from_secs(601);
    // Model a room stored before the timer existed. Even removing its oldest
    // participant as the first upgraded write must retain the original start.
    a.update(|r| {
        r.participants.get_mut(&first_id).unwrap().joined = started;
        r.session_started_at = None;
        Ok(())
    })
    .await
    .unwrap();
    let second = joined(b, "second").await;
    let second_id: Uuid = second["id"].as_str().unwrap().parse().unwrap();
    assert_eq!(
        monitor_joined(a, first["token"].as_str().unwrap(), "sender")
            .await
            .0,
        StatusCode::OK
    );
    for snapshot in a
        .read(|r| Ok([public_snapshot(r), presence_snapshot(r, None)]))
        .await
        .unwrap()
    {
        assert_eq!(snapshot["sessionStartedAt"], json!(started));
        assert_eq!(snapshot["participants"].as_array().unwrap().len(), 2);
    }
    a.update(|r| {
        remove_participant_locked(r, first_id);
        Ok(())
    })
    .await
    .unwrap();
    b.read(|r| {
        assert_eq!(
            presence_snapshot(r, None)["sessionStartedAt"],
            json!(started)
        );
        let restored: Registry = serde_json::from_value(serde_json::to_value(r).unwrap()).unwrap();
        assert_eq!(
            public_snapshot(&restored)["sessionStartedAt"],
            json!(started)
        );
        Ok(())
    })
    .await
    .unwrap();
    b.update(|r| {
        remove_participant_locked(r, second_id);
        Ok(())
    })
    .await
    .unwrap();
    a.read(|r| {
        assert!(r.session_started_at.is_none());
        assert!(public_snapshot(r)["sessionStartedAt"].is_null());
        assert!(presence_snapshot(r, None)["sessionStartedAt"].is_null());
        Ok(())
    })
    .await
    .unwrap();
    joined(a, "new session").await;
    let restarted = b.read(|r| Ok(presence_snapshot(r, None))).await.unwrap();
    assert!(
        restarted["sessionStartedAt"].as_u64().unwrap()
            > serde_json::to_value(started).unwrap().as_u64().unwrap()
    );
}

#[tokio::test]
async fn voice_session_timer_survives_departures_and_resets_when_empty() {
    let (s, _) = state();
    exercise_voice_session_duration(&s, &s).await;
}

#[tokio::test]
async fn voice_session_start_precedes_slow_provisioning_without_client_timestamp() {
    let (s, mock) = state();
    mock.block_provision.store(true, Ordering::SeqCst);
    let joining = tokio::spawn({
        let s = s.clone();
        async move { joined(&s, "slow join").await }
    });
    while mock.provisioning.load(Ordering::SeqCst) & 3 != 3 {
        tokio::task::yield_now().await;
    }
    let provisioning = Timestamp::now();
    assert!(
        s.read(|r| Ok(presence_snapshot(r, None))).await.unwrap()["sessionStartedAt"].is_null()
    );
    tokio::time::sleep(Duration::from_millis(20)).await;
    mock.block_provision.store(false, Ordering::SeqCst);
    joining.await.unwrap();
    s.read(|r| {
        assert!(voice_session_started_at(r).unwrap() <= provisioning);
        Ok(())
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn voice_session_start_bounds_client_clock_skew() {
    for submitted in [
        Timestamp::now() + Duration::from_secs(60),
        Timestamp::now() - Duration::from_secs(600),
    ] {
        let (s, _) = state();
        let before = Timestamp::now();
        let (status, _) = call(
            app(s.clone()),
            "POST",
            "/api/media/join",
            None,
            json!({"name":"clock skew","joinStartedAt":submitted}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let after = Timestamp::now();
        s.read(|r| {
            let started = voice_session_started_at(r).unwrap();
            if submitted > before {
                assert!(started >= before && started <= after);
            } else {
                assert!(started >= before - Duration::from_secs(30));
                assert!(started <= after - Duration::from_secs(30));
            }
            Ok(())
        })
        .await
        .unwrap();
    }
}

async fn monitor_joined(s: &AppState, token: &str, role: &str) -> (StatusCode, Value) {
    call(
        app(s.clone()),
        "POST",
        "/api/media/join",
        Some(token),
        json!({"name":"Microphone test","monitor":role}),
    )
    .await
}

async fn event_response(s: &AppState, token: Option<&str>, cross_site: bool) -> Response {
    let mut request = Request::builder().method("GET").uri("/api/media/events");
    if let Some(token) = token {
        request = request.header("x-caper-media-token", token);
    }
    if cross_site {
        request = request.header("sec-fetch-site", "cross-site");
    }
    app(s.clone())
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

async fn next_event(stream: &mut axum::body::BodyDataStream) -> Option<String> {
    tokio::time::timeout(Duration::from_secs(1), stream.next())
        .await
        .expect("event should arrive")
        .transpose()
        .unwrap()
        .map(|bytes| String::from_utf8(bytes.to_vec()).unwrap())
}

async fn presence_response(s: &AppState) -> Response {
    app(s.clone())
        .oneshot(
            Request::builder()
                .uri("/api/media/presence/events")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn presence_snapshot_event(stream: &mut axum::body::BodyDataStream) -> Value {
    let event = next_event(stream).await.unwrap();
    assert!(event.starts_with("event: snapshot\n"), "{event}");
    serde_json::from_str(
        event
            .lines()
            .find_map(|l| l.strip_prefix("data: "))
            .unwrap(),
    )
    .unwrap()
}

async fn exercise_public_presence(a: &AppState, b: &AppState) {
    let response = presence_response(a).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(response.headers()["x-accel-buffering"], "no");
    let mut spectator = response.into_body().into_data_stream();
    assert!(
        next_event(&mut spectator)
            .await
            .unwrap()
            .starts_with("event: ready")
    );
    assert_eq!(
        presence_snapshot_event(&mut spectator).await["participants"],
        json!([])
    );
    let joined = joined(b, "visible").await;
    let token = joined["token"].as_str().unwrap();
    let snapshot = presence_snapshot_event(&mut spectator).await;
    assert_eq!(snapshot["participants"][0]["id"], joined["id"]);
    let person = snapshot["participants"][0].as_object().unwrap();
    assert_eq!(
        person.len(),
        5,
        "only id/name/muted/deafened/listening, no tracks or secrets"
    );
    assert_eq!(snapshot["participants"].as_array().unwrap().len(), 1);
    assert_eq!(monitor_joined(b, token, "sender").await.0, StatusCode::OK);

    let mut authenticated = event_response(b, Some(token), false)
        .await
        .into_body()
        .into_data_stream();
    assert!(
        next_event(&mut authenticated)
            .await
            .unwrap()
            .starts_with("event: ready")
    );
    // Another spectator must not replace the caller's authenticated event connection.
    let mut other = presence_response(a).await.into_body().into_data_stream();
    next_event(&mut other).await;
    assert_eq!(
        presence_snapshot_event(&mut other).await["participants"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        call(
            app(b.clone()),
            "POST",
            "/api/media/state",
            Some(token),
            json!({"muted":true,"deafened":true,"listening":true})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    let updated = presence_snapshot_event(&mut spectator).await;
    assert_eq!(updated["participants"][0]["muted"], true);
    assert_eq!(updated["participants"][0]["deafened"], true);
    assert_eq!(updated["participants"][0]["listening"], true);
    assert!(
        next_event(&mut authenticated)
            .await
            .unwrap()
            .starts_with("event: changed")
    );
    // The spectator already read the old roster. Leave must push [] without a poll,
    // lease expiry, or provider cleanup (the cleanup worker is deliberately absent).
    assert_eq!(
        call(
            app(b.clone()),
            "POST",
            "/api/media/leave",
            Some(token),
            json!({})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        presence_snapshot_event(&mut spectator).await["participants"],
        json!([])
    );
    b.read(|r| {
        assert!(!r.cleanup.is_empty());
        assert!(r.participants.is_empty());
        Ok(())
    })
    .await
    .unwrap();
    let mut reconnected = presence_response(b).await.into_body().into_data_stream();
    next_event(&mut reconnected).await;
    assert_eq!(
        presence_snapshot_event(&mut reconnected).await["participants"],
        json!([])
    );
    a.begin_shutdown();
    assert!(
        next_event(&mut spectator)
            .await
            .unwrap()
            .starts_with("event: draining")
    );
    assert!(next_event(&mut spectator).await.is_none());
}

#[tokio::test]
async fn public_presence_pushes_join_state_leave_without_call_capability_or_cleanup() {
    let (s, _) = state();
    exercise_public_presence(&s, &s).await;
}

#[tokio::test]
async fn events_enforce_access_and_emit_ready_immediately() {
    let (s, _) = state();
    assert_eq!(
        event_response(&s, None, false).await.status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        event_response(&s, Some("bad"), false).await.status(),
        StatusCode::UNAUTHORIZED
    );
    let participant = joined(&s, "public").await;
    let token = participant["token"].as_str().unwrap();
    assert_eq!(
        event_response(&s, Some(token), true).await.status(),
        StatusCode::FORBIDDEN
    );

    let monitor = monitor_joined(&s, token, "sender").await.1;
    assert_eq!(
        event_response(&s, Some(monitor["token"].as_str().unwrap()), false)
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    let response = event_response(&s, Some(token), false).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(response.headers()["x-accel-buffering"], "no");
    let mut stream = response.into_body().into_data_stream();
    assert_eq!(
        next_event(&mut stream).await.as_deref(),
        Some("event: ready\ndata: {}\n\n")
    );

    let (mut disabled, _) = state();
    disabled.config.enabled = false;
    assert_eq!(
        event_response(&disabled, Some(token), false).await.status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
}

#[tokio::test]
async fn shutdown_ends_event_streams_without_removing_sessions() {
    let (s, _) = state();
    let participant = joined(&s, "public").await;
    let token = participant["token"].as_str().unwrap();
    let mut stream = event_response(&s, Some(token), false)
        .await
        .into_body()
        .into_data_stream();
    assert!(next_event(&mut stream).await.unwrap().contains("ready"));
    let (_, ended) = tokio::join!(
        async {
            tokio::time::sleep(Duration::from_millis(10)).await;
            s.begin_shutdown();
        },
        next_event(&mut stream)
    );
    assert!(ended.is_none());
    assert_eq!(
        event_response(&s, Some(token), false).await.status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(s.registry.lock().await.participants.len(), 1);
}

#[tokio::test]
async fn public_events_are_coalesced_and_connections_are_replaced_or_revoked() {
    let (s, _) = state();
    let participant = joined(&s, "public").await;
    let token = participant["token"].as_str().unwrap();
    let mut first = event_response(&s, Some(token), false)
        .await
        .into_body()
        .into_data_stream();
    assert!(next_event(&mut first).await.unwrap().contains("ready"));

    call(
        app(s.clone()),
        "POST",
        "/api/media/state",
        Some(token),
        json!({"muted":true,"deafened":false}),
    )
    .await;
    call(
        app(s.clone()),
        "POST",
        "/api/media/state",
        Some(token),
        json!({"muted":true,"deafened":true}),
    )
    .await;
    assert_eq!(
        next_event(&mut first).await.as_deref(),
        Some("event: changed\ndata: {}\n\n")
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(50), first.next())
            .await
            .is_err()
    );

    let mut replacement = event_response(&s, Some(token), false)
        .await
        .into_body()
        .into_data_stream();
    assert!(
        next_event(&mut replacement)
            .await
            .unwrap()
            .contains("ready")
    );
    assert!(next_event(&mut first).await.is_none());
    remove_participant(&s, participant["id"].as_str().unwrap().parse().unwrap()).await;
    assert!(next_event(&mut replacement).await.is_none());
}

#[tokio::test]
async fn public_join_publish_close_and_leave_emit_changes() {
    let (s, _) = state();
    let observer = joined(&s, "observer").await;
    let observer_token = observer["token"].as_str().unwrap();
    let mut stream = event_response(&s, Some(observer_token), false)
        .await
        .into_body()
        .into_data_stream();
    assert!(next_event(&mut stream).await.unwrap().contains("ready"));

    let subject = joined(&s, "subject").await;
    let subject_token = subject["token"].as_str().unwrap();
    assert!(next_event(&mut stream).await.unwrap().contains("changed"));
    call(
        app(s.clone()),
        "POST",
        "/api/media/publish",
        Some(subject_token),
        json!({"kind":"microphone","mid":"mic","sessionDescription":{"type":"offer","sdp":"v=0"}}),
    )
    .await;
    assert!(next_event(&mut stream).await.unwrap().contains("changed"));
    call(
        app(s.clone()),
        "POST",
        "/api/media/close",
        Some(subject_token),
        json!({"mid":"mic"}),
    )
    .await;
    assert!(next_event(&mut stream).await.unwrap().contains("changed"));
    call(
        app(s.clone()),
        "POST",
        "/api/media/leave",
        Some(subject_token),
        json!({}),
    )
    .await;
    assert!(next_event(&mut stream).await.unwrap().contains("changed"));
}

#[tokio::test]
async fn join_can_publish_the_first_microphone_in_one_request() {
    let (s, mock) = state();
    let (status, joined) = call(
        app(s.clone()),
        "POST",
        "/api/media/join",
        None,
        json!({"name":"fast","publish":{"mid":"0","sessionDescription":{"type":"offer","sdp":"v=0"}}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(joined["publish"]["sessionDescription"]["type"], "answer");
    assert_eq!(joined["publish"]["tracks"][0]["mid"], "0");
    let track_id = joined["publish"]["trackId"].clone();
    assert!(track_id.is_string());
    let observer = self::joined(&s, "observer").await;
    let snapshot = call(
        app(s.clone()),
        "POST",
        "/api/media/snapshot",
        observer["token"].as_str(),
        json!({}),
    )
    .await
    .1;
    let published = snapshot["participants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == joined["id"])
        .unwrap();
    assert_eq!(published["tracks"][0]["id"], track_id);
    // The ordinary publication path still rejects a duplicate MID.
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/publish",
            joined["token"].as_str(),
            json!({"kind":"microphone","mid":"0","sessionDescription":{"type":"offer","sdp":"v=0"}}),
        )
        .await
        .0,
        StatusCode::CONFLICT
    );

    // Browsers fall back to a separate publish only on this pre-mutation rejection,
    // which is also how an API without combined publication answers the field.
    let sessions = mock.next.load(Ordering::SeqCst);
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/join",
            None,
            json!({"name":"future","unknown":true}),
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    // Invalid offers are rejected before any provider session exists.
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/join",
            None,
            json!({"name":"bad","publish":{"mid":"0","sessionDescription":{"type":"answer","sdp":"v=0"}}}),
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(mock.next.load(Ordering::SeqCst), sessions);

    // A publication the state machine refuses never leaves a half-joined participant.
    let parent = self::joined(&s, "parent").await;
    let (status, _) = call(
        app(s.clone()),
        "POST",
        "/api/media/join",
        parent["token"].as_str(),
        json!({"name":"Microphone test","monitor":"receiver","publish":{"mid":"0","sessionDescription":{"type":"offer","sdp":"v=0"}}}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let participants = s.read(|r| Ok(r.participants.len())).await.unwrap();
    assert_eq!(participants, 3);
}

#[tokio::test]
async fn join_pulls_everyone_present_into_a_receive_session() {
    let (s, mock) = state();
    let offer = |mid: &str| json!({"mid":mid,"sessionDescription":{"type":"offer","sdp":"v=0"}});
    let join = |name: &str, mid: &str, receive: bool| json!({"name":name,"publish":offer(mid),"receive":receive});

    // An empty room needs no receive session.
    let sessions = mock.next.load(Ordering::SeqCst);
    let (status, first) = call(
        app(s.clone()),
        "POST",
        "/api/media/join",
        None,
        join("first", "0", true),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert!(first.get("receive").is_none());
    assert_eq!(mock.next.load(Ordering::SeqCst), sessions + 1);

    // The listener's microphone MID deliberately equals the pull MID the mock allocates.
    mock.session_calls.lock().unwrap().clear();
    let (status, listener) = call(
        app(s.clone()),
        "POST",
        "/api/media/join",
        None,
        join("listener", "remote-mid", true),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{listener}");
    assert_eq!(
        mock.next.load(Ordering::SeqCst),
        sessions + 3,
        "main and receive sessions"
    );
    let token = listener["token"].as_str().unwrap();
    let id: Uuid = listener["id"].as_str().unwrap().parse().unwrap();
    assert_eq!(listener["publish"]["sessionDescription"]["type"], "answer");
    assert_eq!(listener["receive"]["sessionDescription"]["type"], "offer");
    assert_eq!(
        listener["receive"]["tracks"],
        json!([{"trackId":first["publish"]["trackId"],"mid":"remote-mid"}])
    );
    let (main, receive) = {
        let r = s.registry.lock().await;
        let p = &r.participants[&id];
        assert!(p.pending_offer && !p.operation);
        (
            p.session.clone(),
            p.receive_session.clone().expect("receive session"),
        )
    };
    assert_ne!(main, receive);
    let mut calls = mock.session_calls.lock().unwrap().clone();
    calls.sort();
    assert_eq!(
        calls,
        vec![("publish", main.clone()), ("pull", receive.clone())]
    );
    mock.session_calls.lock().unwrap().clear();
    let answer = json!({"sessionDescription":{"type":"answer","sdp":"v=0"}});
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/negotiate",
            Some(token),
            answer
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        *mock.session_calls.lock().unwrap(),
        vec![("negotiate", receive.clone())]
    );

    // Equal MIDs in different sessions are closed independently.
    let close = |subscription: bool| json!({"mid":"remote-mid","subscription":subscription});
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/close",
            Some(token),
            close(true)
        )
        .await
        .0,
        StatusCode::OK
    );
    {
        let r = s.registry.lock().await;
        let p = &r.participants[&id];
        assert!(p.subscriptions.is_empty());
        assert!(
            p.tracks.contains_key("remote-mid"),
            "the microphone stays published"
        );
        assert!(r.cleanup.iter().any(|job| job.action
            == CleanupAction::Close {
                session: receive.clone(),
                mid: "remote-mid".into()
            }));
        assert!(!r.cleanup.iter().any(|job| job.action
            == CleanupAction::Close {
                session: main.clone(),
                mid: "remote-mid".into()
            }));
    }
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/close",
            Some(token),
            close(true)
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );

    // Later pulls use the receive session.
    mock.session_calls.lock().unwrap().clear();
    let (status, _) = call(
        app(s.clone()),
        "POST",
        "/api/media/subscribe",
        Some(token),
        json!({"trackIds":[first["publish"]["trackId"]]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        *mock.session_calls.lock().unwrap(),
        vec![("pull", receive.clone())]
    );

    // Leaving cleans up each MID in its own session.
    s.registry.lock().await.cleanup.clear();
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/leave",
            Some(token),
            json!({})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    {
        let r = s.registry.lock().await;
        for session in [&main, &receive] {
            assert!(
                r.cleanup.iter().any(|job| job.action
                    == CleanupAction::Close {
                        session: session.clone(),
                        mid: "remote-mid".into()
                    }),
                "{session}"
            );
        }
    }

    // Without the flag, joins are unchanged.
    let before = mock.next.load(Ordering::SeqCst);
    let plain = call(
        app(s.clone()),
        "POST",
        "/api/media/join",
        None,
        join("plain", "0", false),
    )
    .await
    .1;
    assert!(plain.get("receive").is_none());
    assert_eq!(mock.next.load(Ordering::SeqCst), before + 1);

    // An uncertain pull still joins; the listener pulls after connecting instead.
    mock.remote_offer.store(false, Ordering::SeqCst);
    let (status, degraded) = call(
        app(s.clone()),
        "POST",
        "/api/media/join",
        None,
        join("degraded", "0", true),
    )
    .await;
    mock.remote_offer.store(true, Ordering::SeqCst);
    assert_eq!(status, StatusCode::OK, "{degraded}");
    assert!(degraded.get("receive").is_none());
    let degraded_id: Uuid = degraded["id"].as_str().unwrap().parse().unwrap();
    {
        let r = s.registry.lock().await;
        let p = &r.participants[&degraded_id];
        assert!(p.receive_session.is_none() && p.subscriptions.is_empty() && !p.pending_offer);
        assert!(
            r.cleanup
                .iter()
                .any(|job| matches!(&job.action, CleanupAction::Discover { .. }))
        );
    }

    // Monitors never get a receive session.
    let parent = self::joined(&s, "parent").await;
    let (status, monitor) = call(
        app(s.clone()),
        "POST",
        "/api/media/join",
        parent["token"].as_str(),
        json!({"name":"Microphone test","monitor":"sender","publish":offer("0"),"receive":true}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{monitor}");
    assert!(monitor.get("receive").is_none());
}

/// The same room, reached without an account (the speaker needs no preparation).
fn public_speaker_room(s: &AppState) -> AppState {
    let mut room = s.clone();
    room.media_session = None;
    room
}

const WARM_OFFERS: &str =
    r#"{"main":{"type":"offer","sdp":"v=0 main"},"receive":{"type":"offer","sdp":"v=0 receive"}}"#;

fn warm_offers() -> Value {
    serde_json::from_str(WARM_OFFERS).unwrap()
}

fn warm_join(ticket: &Value) -> Value {
    json!({"name":"member","warm":ticket,"receive":true,
        "publish":{"mid":"1","sessionDescription":{"type":"offer","sdp":"v=0"}}})
}

#[tokio::test]
async fn public_warm_requires_authentication_and_adopts_only_the_issuing_account() {
    async fn request(
        s: &AppState,
        operation: &str,
        cookie: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let response = app(s.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/media/{operation}"))
                    .header("content-type", "application/json")
                    .header("cookie", format!("caper_session={cookie}"))
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body =
            serde_json::from_slice(&to_bytes(response.into_body(), BODY_LIMIT).await.unwrap())
                .unwrap();
        (status, body)
    }

    let (s, mock) = state(); // Auth fixture accepts cookies; the provider is mocked.
    let mut unavailable_auth = s.clone();
    unavailable_auth.auth = auth::AuthVerifier::new();
    assert_eq!(
        request(&unavailable_auth, "warm", "member", warm_offers())
            .await
            .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        mock.connected.load(Ordering::SeqCst),
        1,
        "a cookie alone must not allocate sessions when authentication fails"
    );

    let (status, warm) = request(&s, "warm", "member", warm_offers()).await;
    assert_eq!(status, StatusCode::OK, "{warm}");
    assert_eq!(
        request(&s, "warm", "member", warm_offers()).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    let body = warm_join(&warm["ticket"]);
    for (state, cookie) in [(&s, "other-member"), (&unavailable_auth, "member")] {
        let (status, refused) = request(state, "join", cookie, body.clone()).await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
        assert_eq!(refused["code"], "warm_unavailable");
    }
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/join",
            None,
            body.clone()
        )
        .await
        .0,
        StatusCode::CONFLICT,
        "anonymous joins cannot adopt an account's ticket"
    );
    let sessions = mock.next.load(Ordering::SeqCst);
    let turns = mock.next_turn.load(Ordering::SeqCst);
    let (status, joined) = request(&s, "join", "member", body).await;
    assert_eq!(status, StatusCode::OK, "{joined}");
    assert_eq!(joined["warm"], true);
    assert_eq!(
        mock.next.load(Ordering::SeqCst),
        sessions,
        "no session creation at Join"
    );
    assert_eq!(
        mock.next_turn.load(Ordering::SeqCst),
        turns,
        "no TURN issuance at Join"
    );
    assert_eq!(joined["iceServers"], warm["iceServers"]);
    let registry = s.registry.lock().await;
    let participant =
        &registry.participants[&joined["id"].as_str().unwrap().parse::<Uuid>().unwrap()];
    assert_eq!(participant.session, "w1");
    assert_eq!(participant.receive_session.as_deref(), Some("w2"));
    assert!(
        registry.cleanup.is_empty(),
        "adoption cancels idle credential revocation"
    );
}

#[tokio::test]
async fn warm_sessions_are_signed_in_only_rate_limited_and_revoked_unless_adopted() {
    let (public, _) = state();
    assert_eq!(
        call(app(public), "POST", "/api/media/warm", None, warm_offers())
            .await
            .0,
        StatusCode::NOT_FOUND,
        "anonymous demo visitors have no warm sessions"
    );
    let (mut s, mock) = state();
    s.media_session = Some(b"member".to_vec());
    let sessions = mock.next.load(Ordering::SeqCst);
    let (status, warm) = call(
        app(s.clone()),
        "POST",
        "/api/media/warm",
        None,
        warm_offers(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{warm}");
    assert_eq!(warm["main"]["type"], "answer");
    assert_eq!(warm["receive"]["type"], "answer");
    assert!(warm["ticket"].as_str().unwrap().contains('.'));
    assert_eq!(warm["adoptWithinMs"], 25 * 60 * 1000);
    assert_eq!(
        mock.next.load(Ordering::SeqCst),
        sessions,
        "sessions come from the offers"
    );
    assert_eq!(
        mock.connected.load(Ordering::SeqCst),
        3,
        "one session per connection"
    );
    let username = warm["iceServers"][0]["username"]
        .as_str()
        .unwrap()
        .to_owned();
    {
        let r = s.registry.lock().await;
        let job = r
            .cleanup
            .iter()
            .find(|job| {
                job.action
                    == CleanupAction::Revoke {
                        username: username.clone(),
                    }
            })
            .expect("unadopted credentials are revoked on a schedule");
        assert!(job.not_before > Timestamp::now() + WARM_ADOPT_WINDOW);
    }
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/warm",
            None,
            warm_offers()
        )
        .await
        .0,
        StatusCode::TOO_MANY_REQUESTS,
        "one warm pair per account at a time"
    );
    // Parked revocations can't crowd out the immediate cleanup a removal needs.
    {
        let mut r = s.registry.lock().await;
        for n in r.cleanup.len()..MAX_CLEANUP_BACKLOG / 2 {
            enqueue_action_at_locked(
                &mut r,
                CleanupAction::Revoke {
                    username: format!("parked-{n}"),
                },
                Timestamp::now() + WARM_REVOKE_AFTER,
            );
        }
    }
    let mut crowded = s.clone();
    crowded.media_session = Some(b"crowded".to_vec());
    assert_eq!(
        call(app(crowded), "POST", "/api/media/warm", None, warm_offers())
            .await
            .0,
        StatusCode::TOO_MANY_REQUESTS
    );
    for body in [
        json!({"main":{"type":"answer","sdp":"x"},"receive":{"type":"offer","sdp":"x"}}),
        json!({"main":{"type":"offer","sdp":""},"receive":{"type":"offer","sdp":"x"}}),
    ] {
        let mut other = s.clone();
        other.media_session = Some(b"validation".to_vec());
        assert_eq!(
            call(app(other), "POST", "/api/media/warm", None, body)
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
    }
}

#[tokio::test]
async fn joins_adopt_warm_sessions_without_provider_setup() {
    let (mut s, mock) = state();
    s.media_session = Some(b"member".to_vec());
    let warm = call(
        app(s.clone()),
        "POST",
        "/api/media/warm",
        None,
        warm_offers(),
    )
    .await
    .1;
    let username = warm["iceServers"][0]["username"]
        .as_str()
        .unwrap()
        .to_owned();
    let sessions = mock.next.load(Ordering::SeqCst);
    let (status, joined) = call(
        app(s.clone()),
        "POST",
        "/api/media/join",
        None,
        warm_join(&warm["ticket"]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{joined}");
    assert_eq!(joined["warm"], true);
    assert_eq!(
        mock.next.load(Ordering::SeqCst),
        sessions,
        "no provider session created"
    );
    assert_eq!(joined["iceServers"][0]["username"], username.as_str());
    assert_eq!(joined["publish"]["sessionDescription"]["type"], "answer");
    assert!(
        joined.get("receive").is_none(),
        "an empty room pulls nothing"
    );
    let id: Uuid = joined["id"].as_str().unwrap().parse().unwrap();
    {
        let r = s.registry.lock().await;
        let p = &r.participants[&id];
        assert_eq!(p.session, "w1");
        assert_eq!(
            p.receive_session.as_deref(),
            Some("w2"),
            "later pulls use the connected receive session"
        );
        assert!(
            !r.cleanup.iter().any(|job| job.action
                == CleanupAction::Revoke {
                    username: username.clone()
                }),
            "adopted credentials are no longer scheduled for revocation"
        );
    }
    assert!(
        mock.session_calls
            .lock()
            .unwrap()
            .contains(&("publish", "w1".into()))
    );
    // A ticket adopts its sessions once.
    let (status, replay) = call(
        app(s.clone()),
        "POST",
        "/api/media/join",
        None,
        warm_join(&warm["ticket"]),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(replay["code"], "warm_unavailable");
    call(
        app(s.clone()),
        "POST",
        "/api/media/leave",
        joined["token"].as_str(),
        json!({}),
    )
    .await;
    assert!(
        s.registry.lock().await.cleanup.iter().any(|job| job.action
            == CleanupAction::Revoke {
                username: username.clone()
            }),
        "leaving revokes the adopted credentials as for any participant"
    );
}

#[tokio::test]
async fn warm_joins_pull_everyone_present_into_the_connected_receive_session() {
    let (mut s, mock) = state();
    s.media_session = Some(b"member".to_vec());
    let speaker = call(app(public_speaker_room(&s)), "POST", "/api/media/join", None,
        json!({"name":"speaker","publish":{"mid":"0","sessionDescription":{"type":"offer","sdp":"v=0"}}})).await.1;
    let warm = call(
        app(s.clone()),
        "POST",
        "/api/media/warm",
        None,
        warm_offers(),
    )
    .await
    .1;
    let sessions = mock.next.load(Ordering::SeqCst);
    let (status, joined) = call(
        app(s.clone()),
        "POST",
        "/api/media/join",
        None,
        warm_join(&warm["ticket"]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{joined}");
    assert_eq!(
        mock.next.load(Ordering::SeqCst),
        sessions,
        "no receive session created"
    );
    assert_eq!(
        joined["receive"]["tracks"][0]["trackId"],
        speaker["publish"]["trackId"]
    );
    assert_eq!(joined["receive"]["sessionDescription"]["type"], "offer");
    assert!(
        mock.session_calls
            .lock()
            .unwrap()
            .contains(&("pull", "w2".into()))
    );
}

#[tokio::test]
async fn a_join_in_another_room_cancels_the_issuing_rooms_revocation() {
    let (mut s, _) = state();
    s.media_session = Some(b"member".to_vec());
    let mut issuing = s.clone();
    issuing.media_channel = Some("channel00001".into());
    let warm = call(
        app(issuing.clone()),
        "POST",
        "/api/media/warm",
        None,
        warm_offers(),
    )
    .await
    .1;
    let username = warm["iceServers"][0]["username"]
        .as_str()
        .unwrap()
        .to_owned();
    let scheduled = |r: &Registry| {
        r.cleanup.iter().any(|job| {
            job.action
                == CleanupAction::Revoke {
                    username: username.clone(),
                }
        })
    };
    assert!(issuing.read(|r| Ok(scheduled(r))).await.unwrap());
    let (status, joined) = call(
        app(s.clone()),
        "POST",
        "/api/media/join",
        None,
        warm_join(&warm["ticket"]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{joined}");
    assert!(
        !issuing.read(|r| Ok(scheduled(r))).await.unwrap(),
        "cancelled where it was scheduled"
    );
}

#[tokio::test]
async fn foreign_expired_altered_or_monitor_warm_tickets_are_refused_before_reserving() {
    let (mut s, _) = state();
    s.media_session = Some(b"member".to_vec());
    let warm = call(
        app(s.clone()),
        "POST",
        "/api/media/warm",
        None,
        warm_offers(),
    )
    .await
    .1;
    let ticket = warm["ticket"].as_str().unwrap();
    let expired = sign_warm(
        &s.config,
        b"member",
        &WarmTicket {
            channel: None,
            session: "w1".into(),
            receive: "w2".into(),
            ice_servers: vec![],
            issued: Timestamp::now() - WARM_ADOPT_WINDOW - Duration::from_secs(1),
        },
    );
    let (payload, tag) = ticket.split_once('.').unwrap();
    let altered = format!("{payload}A.{tag}");
    let mut stranger = s.clone();
    stranger.media_session = Some(b"someone else".to_vec());
    for (room, body) in [
        (stranger.clone(), warm_join(&json!(ticket))),
        (s.clone(), warm_join(&json!(expired))),
        (s.clone(), warm_join(&json!(altered))),
        (public_speaker_room(&s), warm_join(&json!(ticket))),
        (
            s.clone(),
            json!({"name":"monitor","monitor":"sender","warm":ticket,
            "publish":{"mid":"1","sessionDescription":{"type":"offer","sdp":"v=0"}}}),
        ),
    ] {
        let (status, refused) = call(app(room), "POST", "/api/media/join", None, body).await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
        assert_eq!(refused["code"], "warm_unavailable");
    }
    let r = s.registry.lock().await;
    assert!(r.reservations.is_empty() && r.participants.is_empty());
}

#[tokio::test]
async fn prepared_joins_skip_provider_setup_for_signed_in_members_only() {
    let (public, _) = state();
    assert_eq!(
        call(app(public), "POST", "/api/media/prepare", None, json!({}))
            .await
            .0,
        StatusCode::NOT_FOUND,
        "the public demo creates sessions only on join"
    );

    let (mut s, mock) = state();
    s.media_session = Some(b"member".to_vec());
    let sessions = mock.next.load(Ordering::SeqCst);
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/prepare",
            None,
            json!({})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(mock.next.load(Ordering::SeqCst), sessions + 1);
    let (prepared, username) = {
        let r = s.registry.lock().await;
        assert_eq!(r.prepared.len(), 1);
        let username = r.prepared[0].usernames().next().unwrap().clone();
        let job = r
            .cleanup
            .iter()
            .find(|job| {
                job.action
                    == CleanupAction::Revoke {
                        username: username.clone(),
                    }
            })
            .expect("unused credentials are revoked on a schedule");
        assert!(
            job.not_before > Timestamp::now() + PREPARED_TTL,
            "never before the prepared join expires"
        );
        (r.prepared[0].session.clone(), username)
    };
    // A fresh preparation is reused rather than replaced.
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/prepare",
            None,
            json!({})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(mock.next.load(Ordering::SeqCst), sessions + 1);

    // Another account cannot take it; it provisions normally.
    let mut other = s.clone();
    other.media_session = Some(b"someone else".to_vec());
    let stranger = call(
        app(other),
        "POST",
        "/api/media/join",
        None,
        json!({"name":"stranger"}),
    )
    .await
    .1;
    assert_eq!(mock.next.load(Ordering::SeqCst), sessions + 2);
    let stranger_id: Uuid = stranger["id"].as_str().unwrap().parse().unwrap();
    assert_ne!(
        s.registry.lock().await.participants[&stranger_id].session,
        prepared
    );

    // The member's join takes the prepared session and keeps its credentials.
    let (status, joined) = call(app(s.clone()), "POST", "/api/media/join", None,
        json!({"name":"member","publish":{"mid":"0","sessionDescription":{"type":"offer","sdp":"v=0"}}})).await;
    assert_eq!(status, StatusCode::OK, "{joined}");
    assert_eq!(
        mock.next.load(Ordering::SeqCst),
        sessions + 2,
        "no provider session created"
    );
    assert_eq!(joined["iceServers"][0]["username"], username.as_str());
    {
        let r = s.registry.lock().await;
        let id: Uuid = joined["id"].as_str().unwrap().parse().unwrap();
        assert_eq!(r.participants[&id].session, prepared);
        assert!(r.prepared.is_empty());
        assert!(
            !r.cleanup.iter().any(|job| job.action
                == CleanupAction::Revoke {
                    username: username.clone()
                }),
            "a taken credential is no longer scheduled for revocation"
        );
    }
    call(
        app(s.clone()),
        "POST",
        "/api/media/leave",
        joined["token"].as_str(),
        json!({}),
    )
    .await;

    // With someone already publishing, preparation also creates the receive
    // session, and the join then creates none.
    {
        let mut other = s.clone();
        other.media_session = Some(b"another member".to_vec());
        let speaker = call(app(public_speaker_room(&other)), "POST", "/api/media/join", None,
            json!({"name":"speaker","publish":{"mid":"0","sessionDescription":{"type":"offer","sdp":"v=0"}}})).await.1;
        let before = mock.next.load(Ordering::SeqCst);
        assert_eq!(
            call(
                app(other.clone()),
                "POST",
                "/api/media/prepare",
                None,
                json!({})
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(mock.next.load(Ordering::SeqCst), before + 2);
        let (status, joined) = call(app(other.clone()), "POST", "/api/media/join", None,
            json!({"name":"member","publish":{"mid":"0","sessionDescription":{"type":"offer","sdp":"v=0"}},"receive":true})).await;
        assert_eq!(status, StatusCode::OK, "{joined}");
        assert_eq!(
            mock.next.load(Ordering::SeqCst),
            before + 2,
            "both sessions came from preparation"
        );
        assert_eq!(
            joined["receive"]["tracks"][0]["trackId"],
            speaker["publish"]["trackId"]
        );
        for person in [&joined, &speaker] {
            call(
                app(other.clone()),
                "POST",
                "/api/media/leave",
                person["token"].as_str(),
                json!({}),
            )
            .await;
        }
    }
    // An expired preparation is ignored; its credentials stay scheduled for revocation.
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/prepare",
            None,
            json!({})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    let stale = {
        let mut r = s.registry.lock().await;
        r.prepared[0].issued = Timestamp::now() - PREPARED_TTL - Duration::from_secs(1);
        r.prepared[0].usernames().next().unwrap().clone()
    };
    let before = mock.next.load(Ordering::SeqCst);
    let late = call(
        app(s.clone()),
        "POST",
        "/api/media/join",
        None,
        json!({"name":"member"}),
    )
    .await
    .1;
    assert!(late["token"].is_string());
    assert_eq!(
        mock.next.load(Ordering::SeqCst),
        before + 1,
        "a new session, not a disconnected one"
    );
    let r = s.registry.lock().await;
    assert!(r.prepared.is_empty());
    assert!(r.cleanup.iter().any(|job| job.action
        == CleanupAction::Revoke {
            username: stale.clone()
        }));
}

#[tokio::test]
async fn private_monitor_mutations_do_not_emit_public_events() {
    let (s, _) = state();
    let parent = joined(&s, "parent").await;
    let token = parent["token"].as_str().unwrap();
    let mut stream = event_response(&s, Some(token), false)
        .await
        .into_body()
        .into_data_stream();
    assert!(next_event(&mut stream).await.unwrap().contains("ready"));
    let monitor = monitor_joined(&s, token, "sender").await.1;
    call(
        app(s.clone()),
        "POST",
        "/api/media/state",
        Some(monitor["token"].as_str().unwrap()),
        json!({"muted":true,"deafened":true}),
    )
    .await;
    assert!(
        tokio::time::timeout(Duration::from_millis(50), stream.next())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn disabled_and_invalid_bodies() {
    let (mut s, _) = state();
    s.config.enabled = false;
    assert_eq!(
        call(app(s), "POST", "/api/media/join", None, json!({"name":"a"}))
            .await
            .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    let (s, _) = state();
    assert_eq!(
        call(app(s), "POST", "/api/media/join", None, json!({"name":""}))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn private_monitor_authorization_visibility_and_media_permissions() {
    let (s, _) = state();
    let parent = joined(&s, "parent").await;
    let other = joined(&s, "other").await;
    let parent_token = parent["token"].as_str().unwrap();
    let other_token = other["token"].as_str().unwrap();

    assert_eq!(
        monitor_joined(&s, "invalid", "sender").await.0,
        StatusCode::UNAUTHORIZED
    );
    let (status, sender) = monitor_joined(&s, parent_token, "sender").await;
    assert_eq!(status, StatusCode::OK);
    let sender_token = sender["token"].as_str().unwrap();
    assert_eq!(
        monitor_joined(&s, parent_token, "sender").await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        monitor_joined(&s, sender_token, "receiver").await.0,
        StatusCode::FORBIDDEN
    );
    let receiver = monitor_joined(&s, parent_token, "receiver").await.1;
    let receiver_token = receiver["token"].as_str().unwrap();
    let other_receiver = monitor_joined(&s, other_token, "receiver").await.1;
    let other_sender = monitor_joined(&s, other_token, "sender").await.1;

    let normal_snapshot = call(
        app(s.clone()),
        "POST",
        "/api/media/snapshot",
        Some(parent_token),
        json!({}),
    )
    .await
    .1;
    assert_eq!(normal_snapshot["participants"].as_array().unwrap().len(), 2);
    let private_snapshot = call(
        app(s.clone()),
        "POST",
        "/api/media/snapshot",
        Some(sender_token),
        json!({}),
    )
    .await
    .1;
    assert!(
        private_snapshot["participants"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/publish",
            Some(receiver_token),
            json!({"kind":"microphone","mid":"r","sessionDescription":{"type":"offer","sdp":"v=0"}}),
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let (status, published) = call(
        app(s.clone()),
        "POST",
        "/api/media/publish",
        Some(sender_token),
        json!({"kind":"microphone","mid":"s","sessionDescription":{"type":"offer","sdp":"v=0"}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let track_id = published["trackId"].clone();
    assert!(track_id.is_string());
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/subscribe",
            Some(parent_token),
            json!({"trackId":track_id})
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/subscribe",
            Some(other_sender["token"].as_str().unwrap()),
            json!({"trackId":track_id})
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/subscribe",
            Some(other_receiver["token"].as_str().unwrap()),
            json!({"trackId":track_id})
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/subscribe",
            Some(receiver_token),
            json!({"trackId":track_id})
        )
        .await
        .0,
        StatusCode::OK
    );
    let public_track = call(
        app(s.clone()),
        "POST",
        "/api/media/publish",
        Some(parent_token),
        json!({"kind":"microphone","mid":"p","sessionDescription":{"type":"offer","sdp":"v=0"}}),
    )
    .await
    .1["trackId"]
        .clone();
    assert_eq!(
        call(
            app(s),
            "POST",
            "/api/media/subscribe",
            Some(receiver_token),
            json!({"trackId":public_track})
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn parent_leave_rejects_in_flight_monitor_and_cascades_children() {
    let (s, mock) = state();
    let parent = joined(&s, "parent").await;
    let parent_token = parent["token"].as_str().unwrap().to_owned();
    let child = monitor_joined(&s, &parent_token, "sender").await.1;
    let child_token = child["token"].as_str().unwrap().to_owned();

    mock.block_provision.store(true, Ordering::SeqCst);
    let join_state = s.clone();
    let join_parent_token = parent_token.clone();
    let joining =
        tokio::spawn(
            async move { monitor_joined(&join_state, &join_parent_token, "receiver").await },
        );
    while s.registry.lock().await.reservations.is_empty() {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        monitor_joined(&s, &parent_token, "receiver").await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/leave",
            Some(&parent_token),
            json!({})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/snapshot",
            Some(&child_token),
            json!({})
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    mock.block_provision.store(false, Ordering::SeqCst);
    assert_eq!(joining.await.unwrap().0, StatusCode::UNAUTHORIZED);
    assert!(
        s.registry
            .lock()
            .await
            .participants
            .values()
            .all(|p| p.monitor.is_none())
    );
    retry_backlog(&s).await;
    assert_eq!(mock.revocations.lock().await.len(), 3);
}

#[tokio::test]
async fn parent_expiry_cascades_monitor_cleanup() {
    let (s, mock) = state();
    let parent = joined(&s, "parent").await;
    let parent_token = parent["token"].as_str().unwrap();
    let sender = monitor_joined(&s, parent_token, "sender").await.1;
    let sender_token = sender["token"].as_str().unwrap();
    call(
        app(s.clone()),
        "POST",
        "/api/media/publish",
        Some(sender_token),
        json!({"kind":"microphone","mid":"s","sessionDescription":{"type":"offer","sdp":"v=0"}}),
    )
    .await;
    {
        let parent_id = parent["id"].as_str().unwrap().parse::<Uuid>().unwrap();
        s.registry
            .lock()
            .await
            .participants
            .get_mut(&parent_id)
            .unwrap()
            .lease = Timestamp::now() - LEASE;
    }
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/snapshot",
            Some(sender_token),
            json!({})
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    spawn_cleanup(s.clone());
    tokio::time::timeout(Duration::from_secs(1), async {
        while !s.registry.lock().await.participants.is_empty()
            || mock.revocations.lock().await.len() < 2
            || !mock.closes.lock().await.iter().any(|(_, mid)| mid == "s")
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(mock.closes.lock().await.iter().any(|(_, mid)| mid == "s"));
    assert_eq!(mock.revocations.lock().await.len(), 2);
}
#[tokio::test]
async fn capacity_is_enforced() {
    let (s, _) = state();
    let mut first = None;
    for n in 0..MAX_PARTICIPANTS {
        let p = joined(&s, &format!("p{n}")).await;
        assert_eq!(p["name"], Value::Null);
        first.get_or_insert(p);
    }
    // A full call can still run a mic test; its monitors take no seat.
    let token = first.unwrap()["token"].as_str().unwrap().to_owned();
    for role in ["sender", "receiver"] {
        assert_eq!(monitor_joined(&s, &token, role).await.0, StatusCode::OK);
    }
    let (status, body) = call(
        app(s),
        "POST",
        "/api/media/join",
        None,
        json!({"name":"extra"}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    // Clients show this text as-is.
    assert_eq!(body["error"], "This call is full.");
    assert_eq!(body["code"], "call_full");
}
#[tokio::test]
async fn ownership_subscription_and_negotiation() {
    let (s, m) = state();
    let a = joined(&s, "a").await;
    let b = joined(&s, "b").await;
    let ta = a["token"].as_str().unwrap();
    let tb = b["token"].as_str().unwrap();
    let (_, snap) = call(
        app(s.clone()),
        "POST",
        "/api/media/snapshot",
        Some(ta),
        json!({}),
    )
    .await;
    assert_eq!(snap["participants"].as_array().unwrap().len(), 2);
    let (_, other_snapshot) = call(
        app(s.clone()),
        "POST",
        "/api/media/snapshot",
        Some(tb),
        json!({}),
    )
    .await;
    assert_eq!(
        snap, other_snapshot,
        "both visitors see the same names and IDs"
    );
    let (_, published) = call(
        app(s.clone()),
        "POST",
        "/api/media/publish",
        Some(ta),
        json!({"kind":"microphone","mid":"0","sessionDescription":{"type":"offer","sdp":"v=0"}}),
    )
    .await;
    assert_eq!(published["sessionDescription"]["type"], "answer");
    let (_, snap) = call(
        app(s.clone()),
        "POST",
        "/api/media/snapshot",
        Some(tb),
        json!({}),
    )
    .await;
    let track = &snap["participants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "a")
        .unwrap()["tracks"][0]["id"];
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/subscribe",
            Some(ta),
            json!({"trackId":track})
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/subscribe",
            Some(tb),
            json!({"trackId":track})
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/subscribe",
            Some(tb),
            json!({"trackId":track})
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/negotiate",
            Some(tb),
            json!({"sessionDescription":{"type":"answer","sdp":"v=0"}})
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/close",
            Some(tb),
            json!({"mid":"0"})
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/close",
            Some(ta),
            json!({"mid":"0"})
        )
        .await
        .0,
        StatusCode::OK
    );
    retry_backlog(&s).await;
    assert!(
        m.closes
            .lock()
            .await
            .iter()
            .any(|(_, mid)| mid == "remote-mid")
    );
}
#[tokio::test]
async fn expiry_removes_and_cleans() {
    let (s, m) = state();
    let a = joined(&s, "a").await;
    let token = a["token"].as_str().unwrap();
    call(
        app(s.clone()),
        "POST",
        "/api/media/publish",
        Some(token),
        json!({"kind":"microphone","mid":"1","sessionDescription":{"type":"offer","sdp":"v=0"}}),
    )
    .await;
    {
        let mut r = s.registry.lock().await;
        r.participants.values_mut().next().unwrap().lease = Timestamp::now() - LEASE;
    }
    let id = {
        s.registry
            .lock()
            .await
            .participants
            .keys()
            .next()
            .copied()
            .unwrap()
    };
    remove_participant(&s, id).await;
    assert!(s.registry.lock().await.participants.is_empty());
    assert!(
        m.closes.lock().await.is_empty(),
        "local removal never waits for provider cleanup"
    );
    retry_backlog(&s).await;
    assert!(m.closes.lock().await.iter().any(|(_, mid)| mid == "1"));
    assert_eq!(*m.revocations.lock().await, vec!["temporary-user-1"]);
}

#[test]
fn provider_errors_and_unsupported_turn_are_rejected() {
    assert!(validate_provider_envelope(&json!({"errorCode":"bad"})).is_err());
    assert!(validate_provider_envelope(&json!({"tracks":[{"errorCode":123}]})).is_err());
    let supported = json!([
        "stun:stun.cloudflare.com:3478",
        "turn:turn.cloudflare.com:3478?transport=udp",
        "turn:turn.cloudflare.com:3478?transport=tcp",
        "turn:turn.cloudflare.com:80?transport=tcp",
        "turns:turn.cloudflare.com:5349?transport=tcp",
        "turns:turn.cloudflare.com:443?transport=tcp"
    ]);
    let mut urls = supported.clone();
    for url in [
        "stun:stun.cloudflare.com:53",
        "stuns:relay.example:53",
        "turn:turn.cloudflare.com:53?transport=udp",
        "turn:relay.example:53?transport=tcp",
        "turns:relay.example:53?transport=tcp",
    ] {
        urls.as_array_mut().unwrap().push(json!(url));
        let mut single = json!(url);
        filter_unsupported_ice_urls(&mut single);
        assert_eq!(single, json!([]));
    }
    filter_unsupported_ice_urls(&mut urls);
    assert_eq!(urls, supported);
    let mut single = json!("stun:stun.cloudflare.com:3478");
    filter_unsupported_ice_urls(&mut single);
    assert_eq!(single, json!("stun:stun.cloudflare.com:3478"));
    assert_eq!(MAX_TRACKS, 3);
    assert_eq!(MAX_SUBSCRIPTIONS, 32);
}

#[tokio::test]
async fn expired_tokens_nonmicrophone_kinds_and_extra_publications_are_rejected() {
    let (s, _) = state();
    let joined = joined(&s, "a").await;
    let token = joined["token"].as_str().unwrap();
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/publish",
            Some(token),
            json!({"kind":"camera","mid":"1","sessionDescription":{"type":"offer","sdp":"v=0"}})
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/publish",
            Some(token),
            json!({"kind":"microphone","mid":"1","sessionDescription":{"type":"offer","sdp":"v=0"}})
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/publish",
            Some(token),
            json!({"kind":"microphone","mid":"2","sessionDescription":{"type":"offer","sdp":"v=0"}})
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    s.registry
        .lock()
        .await
        .participants
        .values_mut()
        .next()
        .unwrap()
        .lease = Timestamp::now() - LEASE;
    assert_eq!(
        call(
            app(s),
            "POST",
            "/api/media/snapshot",
            Some(token),
            json!({})
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn subscription_without_offer_does_not_require_negotiation_and_cannot_duplicate() {
    let (s, mock) = state();
    mock.remote_offer.store(false, Ordering::SeqCst);
    let a = joined(&s, "a").await;
    let b = joined(&s, "b").await;
    let ta = a["token"].as_str().unwrap();
    let tb = b["token"].as_str().unwrap();
    call(
        app(s.clone()),
        "POST",
        "/api/media/publish",
        Some(ta),
        json!({"kind":"microphone","mid":"0","sessionDescription":{"type":"offer","sdp":"v=0"}}),
    )
    .await;
    let snapshot = call(
        app(s.clone()),
        "POST",
        "/api/media/snapshot",
        Some(tb),
        json!({}),
    )
    .await
    .1;
    let track = snapshot["participants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "a")
        .unwrap()["tracks"][0]["id"]
        .clone();
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/subscribe",
            Some(tb),
            json!({"trackId":track})
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        call(
            app(s.clone()),
            "POST",
            "/api/media/negotiate",
            Some(tb),
            json!({"sessionDescription":{"type":"answer","sdp":"v=0"}})
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        call(
            app(s),
            "POST",
            "/api/media/subscribe",
            Some(tb),
            json!({"trackId":track})
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn cloudflare_session_creation_sends_no_body() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut config = Config::test(true);
    config.provider_base = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new().route(
        "/apps/app/sessions/new",
        post(|body: axum::body::Bytes| async move {
            assert!(body.is_empty(), "Cloudflare rejects an empty JSON object");
            (
                StatusCode::CREATED,
                Json(json!({"sessionId":"test-session"})),
            )
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let result = Cloudflare::new().create_session(&config).await;
    server.abort();
    assert_eq!(result.unwrap(), "test-session");
}

#[tokio::test]
async fn cloudflare_turn_filters_blocked_stun_without_losing_relay_credentials() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut config = Config::test(true);
    config.provider_base = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new().route(
        "/turn/keys/turn/credentials/generate-ice-servers",
        post(|Json(body): Json<Value>| async move {
            // Cloudflare's maximum lifetime, independent of call/lease age.
            assert_eq!(body, json!({"ttl":172800}));
            (StatusCode::CREATED, Json(json!({"iceServers":[
                {"urls":["stun:stun.cloudflare.com:3478","stun:stun.cloudflare.com:53"]},
                {"urls":"stun:stun.cloudflare.com:53"},
                {"urls":["turn:turn.cloudflare.com:53?transport=udp","turns:turn.cloudflare.com:443?transport=tcp"],"username":"temporary-user","credential":"temporary-credential"}
            ]})))
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let result = Cloudflare::new().turn(&config).await;
    server.abort();
    let servers = result.unwrap();
    assert_eq!(servers.len(), 2);
    assert_eq!(servers[0].urls, json!(["stun:stun.cloudflare.com:3478"]));
    assert_eq!(
        servers[1].urls,
        json!(["turns:turn.cloudflare.com:443?transport=tcp"])
    );
    assert_eq!(servers[1].username.as_deref(), Some("temporary-user"));
    assert_eq!(
        servers[1].credential.as_deref(),
        Some("temporary-credential")
    );
}

#[test]
fn database_url_requires_postgres_and_tls() {
    let options = crate::db::connect_options(
        "postgres://caper:secret@example.horizon.psdb.cloud:5432/caper?sslmode=disable",
    )
    .unwrap();
    assert!(matches!(
        options.get_ssl_mode(),
        sqlx::postgres::PgSslMode::VerifyFull
    ));
    let local = crate::db::connect_options(
        "postgres://caper:secret@127.0.0.1:54320/caperchat?sslmode=disable",
    )
    .unwrap();
    assert!(matches!(
        local.get_ssl_mode(),
        sqlx::postgres::PgSslMode::Disable
    ));
    assert_eq!(
        crate::db::connect_options("mysql://caper:secret@db/caper").unwrap_err(),
        "DATABASE_URL must be a PostgreSQL URL"
    );
}

#[test]
fn live_media_streams_survive_transient_access_check_failures() {
    let unavailable = StatusCode::SERVICE_UNAVAILABLE;
    assert!(crate::skips_transient_failure(unavailable, "heartbeat", 0));
    assert!(crate::skips_transient_failure(unavailable, "changed", 2));
    // Setup events still fail fast so the client retries the whole stream.
    assert!(!crate::skips_transient_failure(unavailable, "ready", 0));
    assert!(!crate::skips_transient_failure(unavailable, "snapshot", 0));
    // A sustained outage still ends the stream.
    assert!(!crate::skips_transient_failure(unavailable, "heartbeat", 3));
    // Revocation and expiry are never tolerated.
    for denied in [
        StatusCode::UNAUTHORIZED,
        StatusCode::FORBIDDEN,
        StatusCode::NOT_FOUND,
    ] {
        assert!(!crate::skips_transient_failure(denied, "heartbeat", 0));
    }
}

#[tokio::test]
async fn message_edits_get_their_own_body_limit() {
    let app = crate::app(AppState::new(
        Config::test(true),
        Arc::new(Cloudflare::new()),
    ));
    let put = |bytes: usize| {
        let body = json!({"text": "a".repeat(bytes), "expectedRevision": 1}).to_string();
        app.clone().oneshot(
            Request::put("/api/chat/channels/general/messages/one")
                .header("content-type", "application/json")
                .header("content-length", body.len())
                .body(Body::from(body))
                .unwrap(),
        )
    };
    // Past the app-wide 256 KiB, an edit still reaches its handler, which
    // has no chat store to write to here.
    let response = put(300 * 1024).await.unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let response = put(chat::MESSAGE_BODY_LIMIT).await.unwrap();
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    // Sending a message keeps the small limit.
    let body = json!({"text": "a".repeat(300 * 1024)}).to_string();
    let response = app
        .clone()
        .oneshot(
            Request::post("/api/chat/channels/general/messages")
                .header("content-type", "application/json")
                .header("content-length", body.len())
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable Postgres DATABASE_URL"]
async fn voice_sessions_record_each_stay_and_reconcile_lost_writes(pool: sqlx::PgPool) {
    let mut users = Vec::new();
    for name in ["voice-talker", "voice-listener"] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO public.users(external_id,username,display_name) VALUES ($1,replace($1,'-','_'),$1) RETURNING id",
        )
        .bind(name)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES ($1,$2,now()+interval '1 hour')")
            .bind(Sha256::digest(name.as_bytes()).as_slice()).bind(id).execute(&pool).await.unwrap();
        users.push(id);
    }
    let space: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES ('voice-space','Voice',$1) RETURNING id")
        .bind(users[0]).fetch_one(&pool).await.unwrap();
    let channel: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name) VALUES ('voicechan001',$1,'lounge') RETURNING id")
        .bind(space).fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.space_members(space_id,user_id) SELECT $1, unnest($2::int8[])")
        .bind(space)
        .bind(&users)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO public.channel_joins(channel_id,user_id) SELECT $1, unnest($2::int8[])",
    )
    .bind(channel)
    .bind(&users)
    .execute(&pool)
    .await
    .unwrap();
    let (mut s, _) = state();
    s.database = Some(pool.clone());
    s.auth = auth::AuthVerifier::new();
    s.media_channel = Some("voicechan001".into());
    let join = |token: &'static str, started: Timestamp| {
        let mut s = s.clone();
        s.media_session = Some(Sha256::digest(token.as_bytes()).to_vec());
        async move {
            let response = app(s)
                .oneshot(
                    Request::post("/api/media/join")
                        .header("content-type", "application/json")
                        .header("authorization", format!("Bearer {token}"))
                        .body(Body::from(
                            json!({"name":token,"joinStartedAt":started}).to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let body: Value =
                serde_json::from_slice(&to_bytes(response.into_body(), BODY_LIMIT).await.unwrap())
                    .unwrap();
            body["id"].as_str().unwrap().parse::<Uuid>().unwrap()
        }
    };
    // Writes run after the room commits, off the request path.
    let row = |id: Uuid| {
        let pool = pool.clone();
        async move {
            sqlx::query_as::<_, (i64, i64, Option<i64>)>(
                "SELECT user_id, (extract(epoch FROM joined_at)*1000)::int8, (extract(epoch FROM left_at)*1000)::int8
                 FROM public.voice_sessions WHERE participant_id=$1",
            )
            .bind(id)
            .fetch_optional(&pool)
            .await
            .unwrap()
        }
    };
    let settled = |id: Uuid, closed: bool| async move {
        for _ in 0..100 {
            if let Some(found) = row(id).await
                && found.2.is_some() == closed
            {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("voice session {id} never settled (closed: {closed})");
    };

    let clicked = Timestamp::now() - Duration::from_millis(4_321);
    let talker = join("voice-talker", clicked).await;
    let (user, joined_at, _) = settled(talker, false).await;
    assert_eq!(user, users[0]);
    // The stay starts when the person clicked join, like the call timer.
    assert_eq!(joined_at, clicked.millis());
    let left_before = Timestamp::now();
    s.update(|r| {
        remove_participant_locked(r, talker);
        Ok(())
    })
    .await
    .unwrap();
    let (_, _, left_at) = settled(talker, true).await;
    assert!(left_at.unwrap() >= left_before.millis());

    // A listener whose join write was lost, an orphan from an exited process,
    // and a join too recent for this pass to have seen.
    let listener = join("voice-listener", Timestamp::now()).await;
    settled(listener, false).await;
    sqlx::query("DELETE FROM public.voice_sessions WHERE participant_id=$1")
        .bind(listener)
        .execute(&pool)
        .await
        .unwrap();
    let (orphan, recent) = (Uuid::new_v4(), Uuid::new_v4());
    for (id, age) in [(orphan, "1 hour"), (recent, "1 second")] {
        sqlx::query("INSERT INTO public.voice_sessions(participant_id,channel_id,user_id,joined_at)
                     SELECT $1, id, $2, now()-$3::interval FROM public.channels WHERE external_id='voicechan001'")
            .bind(id).bind(users[1]).bind(age).execute(&pool).await.unwrap();
    }
    voice_log::reconcile(&s, &pool).await.unwrap();
    assert!(row(listener).await.unwrap().2.is_none());
    assert!(row(orphan).await.unwrap().2.is_some());
    assert!(row(recent).await.unwrap().2.is_none());
    // A finished stay is never reopened.
    assert!(row(talker).await.unwrap().2.is_some());

    // Screen shares, and each person watching one, are recorded the same way.
    let viewer = join("voice-talker", Timestamp::now()).await;
    settled(viewer, false).await;
    let (share, video) = (Uuid::new_v4(), Uuid::new_v4());
    s.update(|r| {
        let now = Timestamp::now();
        let p = r.participants.get_mut(&listener).unwrap();
        p.tracks.insert(
            "screen".into(),
            Track {
                id: video,
                kind: Kind::Screen,
                provider_name: format!("caper-{video}"),
                sender: None,
            },
        );
        p.share = Some(Share {
            id: share,
            started: now,
            confirmed: now,
            audio: false,
        });
        let watcher = r.participants.get_mut(&viewer).unwrap();
        watcher.subscriptions.insert("watch".into(), video);
        Ok(())
    })
    .await
    .unwrap();
    let screen = |closed: bool| {
        let pool = pool.clone();
        async move {
            for _ in 0..100 {
                let share_row: Option<(i64, bool, bool)> = sqlx::query_as(
                    "SELECT user_id, audio, ended_at IS NOT NULL FROM public.screen_shares WHERE share_id=$1",
                )
                .bind(share)
                .fetch_optional(&pool)
                .await
                .unwrap();
                let rows = (
                    share_row,
                    sqlx::query_as::<_, (i64, bool)>(
                        "SELECT user_id, ended_at IS NOT NULL FROM public.screen_share_views WHERE share_id=$1",
                    )
                    .bind(share)
                    .fetch_all(&pool)
                    .await
                    .unwrap(),
                );
                if rows.0.is_some_and(|(_, _, ended)| ended == closed)
                    && rows.1.len() == 1
                    && rows.1[0].1 == closed
                {
                    return rows;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            panic!("screen share {share} never settled (closed: {closed})");
        }
    };
    let (shared, watched) = screen(false).await;
    assert_eq!(shared, Some((users[1], false, false)));
    assert_eq!(watched, [(users[0], false)]);
    // Sound added once the share is running (the Mac's) reaches its row.
    s.update(|r| {
        let p = r.participants.get_mut(&listener).unwrap();
        p.share.as_mut().unwrap().audio = true;
        Ok(())
    })
    .await
    .unwrap();
    let mut audio = false;
    for _ in 0..100 {
        audio = sqlx::query_scalar("SELECT audio FROM public.screen_shares WHERE share_id=$1")
            .bind(share)
            .fetch_one(&pool)
            .await
            .unwrap();
        if audio {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(audio, "the share's row never recorded its sound");
    // Stopping the share ends its row and its viewer's, never the stays.
    s.update(|r| {
        stop_share_locked(r, listener);
        Ok(())
    })
    .await
    .unwrap();
    screen(true).await;
    assert!(row(listener).await.unwrap().2.is_none());
    // A share a lost write left open closes on the next pass.
    let lost = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO public.screen_shares(share_id,participant_id,channel_id,user_id,audio,started_at)
         SELECT $1, $2, id, $3, false, now()-interval '1 hour' FROM public.channels WHERE external_id='voicechan001'",
    )
    .bind(lost)
    .bind(listener)
    .bind(users[1])
    .execute(&pool)
    .await
    .unwrap();
    voice_log::reconcile(&s, &pool).await.unwrap();
    let closed: bool = sqlx::query_scalar(
        "SELECT ended_at IS NOT NULL FROM public.screen_shares WHERE share_id=$1",
    )
    .bind(lost)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(closed);
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable Postgres DATABASE_URL"]
async fn stats_count_live_records_of_all_time(pool: sqlx::PgPool) {
    let fixture = |sql: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>(sql)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    // Migrations add the Caper team account, which is not a person.
    let owner = fixture("INSERT INTO public.users(external_id,username,display_name) VALUES ('stats-owner','stats_owner','Owner') RETURNING id").await;
    let other = fixture("INSERT INTO public.users(external_id,username,display_name) VALUES ('stats-other','stats_other','Other') RETURNING id").await;
    fixture("INSERT INTO public.users(external_id,username,display_name,deleted_at) VALUES ('stats-gone','stats_gone','Gone',now()) RETURNING id").await;
    let bind = |sql: &'static str, ids: Vec<i64>| {
        let pool = pool.clone();
        async move {
            let mut query = sqlx::query_scalar::<_, i64>(sql);
            for id in ids {
                query = query.bind(id);
            }
            query.fetch_one(&pool).await.unwrap()
        }
    };
    let space = bind("INSERT INTO public.spaces(external_id,name,owner_id) VALUES ('stats-space','Stats',$1) RETURNING id", vec![owner]).await;
    bind("INSERT INTO public.spaces(external_id,name,owner_id,deleted_at) VALUES ('stats-gone','Gone',$1,now()) RETURNING id", vec![owner]).await;
    let demo = fixture("INSERT INTO public.spaces(external_id,name,demo) VALUES ('stats-demo','Demo',true) ON CONFLICT DO NOTHING RETURNING id").await;
    let channel = bind("INSERT INTO public.channels(external_id,space_id,name) VALUES ('statschan001',$1,'general') RETURNING id", vec![space]).await;
    bind("INSERT INTO public.channels(external_id,space_id,name,deleted_at) VALUES ('statschan002',$1,'old',now()) RETURNING id", vec![space]).await;
    let demo_channel = bind("INSERT INTO public.channels(external_id,space_id,name) VALUES ('statschan003',$1,'general') RETURNING id", vec![demo]).await;
    let direct = fixture("INSERT INTO public.channels(external_id,name,private) VALUES ('statsdirect1','dm',true) RETURNING id").await;
    let session = bind("INSERT INTO public.chat_sessions(external_id,token_hash,name,user_id) VALUES ('stats-session','\\x00','Owner',$1) RETURNING id", vec![owner]).await;
    let mut seq = 0_i64;
    let mut message = |channel: i64, age_days: i64, deleted: bool| {
        seq += 1;
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                "INSERT INTO public.messages(external_id,channel_id,session_id,user_id,client_message_id,request_hash,channel_seq,payload,created_at,deleted_at)
                 VALUES ('stats-message-'||$4::int8,$1,$2,$6,gen_random_uuid(),'\\x00',$4,'{}',now()-make_interval(days => $3::int),CASE WHEN $5 THEN now() END)
                 RETURNING id",
            )
            .bind(channel).bind(session).bind(age_days as i32).bind(seq).bind(deleted).bind(owner)
            .fetch_one(&pool).await.unwrap()
        }
    };
    let recent = message(channel, 1, false).await;
    let old = message(channel, 40, false).await;
    let deleted = message(channel, 1, true).await;
    let dm = message(direct, 2, false).await;
    let demo_message = message(demo_channel, 1, false).await;
    // Live reactions: 🎉 on six (message, person) pairs, 😂 on five, down to
    // 💯 on one, so only the top five make the list.
    let pairs = [
        (recent, owner),
        (recent, other),
        (old, owner),
        (old, other),
        (dm, owner),
        (dm, other),
    ];
    let mut reactions: Vec<(i64, &str, i64, bool)> = Vec::new();
    for (emoji, count) in [
        ("🎉", 6),
        ("😂", 5),
        ("🔥", 4),
        ("👀", 3),
        ("🙏", 2),
        ("💯", 1),
    ] {
        reactions.extend(
            pairs[..count]
                .iter()
                .map(|&(message, user)| (message, emoji, user, false)),
        );
    }
    // A custom emoji on all six pairs counts apart: it ties 🎉 and would sort
    // first if the top list showed custom emoji.
    reactions.extend(
        pairs
            .iter()
            .map(|&(message, user)| (message, "custom:statsparrot1", user, false)),
    );
    // Removed reactions and reactions on uncounted messages; counting them
    // would put 🔥 first.
    reactions.extend([
        (dm, "🔥", other, true),
        (recent, "👍", owner, true),
        (deleted, "🔥", owner, false),
        (deleted, "🔥", other, false),
        (demo_message, "🔥", owner, false),
    ]);
    for (message, emoji, user, removed) in reactions {
        sqlx::query(
            "INSERT INTO public.message_reactions(message_id,emoji,user_id,deleted_at)
                     VALUES ($1,$2,$3,CASE WHEN $4 THEN now() END)",
        )
        .bind(message)
        .bind(emoji)
        .bind(user)
        .bind(removed)
        .execute(&pool)
        .await
        .unwrap();
    }
    // (name, voice message, on message, asset removed, asset retired). Voice
    // messages are audio assets too, but count apart from other attachments;
    // retired originals replaced by an edit stay attached to their message for
    // quota but are not shown or counted.
    for (external, voice, message, removed, retired) in [
        ("stats-voice", true, Some(recent), false, false),
        ("stats-audio", false, Some(recent), false, false),
        ("stats-photo", false, Some(recent), false, false),
        ("stats-removed", false, Some(recent), true, false),
        ("stats-retired", false, Some(recent), false, true),
        ("stats-on-deleted", false, Some(deleted), false, false),
        ("stats-on-demo", true, Some(demo_message), false, false),
        ("stats-draft", true, None, false, false),
    ] {
        sqlx::query("INSERT INTO public.assets(external_id,owner_id,purpose,channel_id,message_id,kind,content_type,filename,byte_size,uploaded_at,voice,deleted_at,retired_at)
                     VALUES ($1,$2,'attachment',$3,$4,'audio','audio/mp4','a.m4a',10,now(),$5,CASE WHEN $6 THEN now() END,CASE WHEN $7 THEN now() END)")
            .bind(external).bind(owner).bind(channel).bind(message).bind(voice).bind(removed).bind(retired).execute(&pool).await.unwrap();
    }
    // (channel, person, joined ago, left ago): 60 + 45 + 10 + 11 + 10 minutes
    // closed, and an open stay of 10 min 15 s (both edges move by the same
    // amount between insert and query). Four calls: the other person's
    // stays are inside the owner's 45-minute call or carry it on after the
    // owner leaves, while the DM stay at the same time is a call of its own.
    for (channel, user, joined, left) in [
        (channel, owner, "40 days", Some("40 days -1 hour")),
        (channel, owner, "2 days", Some("2 days -45 minutes")),
        (
            channel,
            other,
            "2 days -10 minutes",
            Some("2 days -20 minutes"),
        ),
        (
            channel,
            other,
            "2 days -44 minutes",
            Some("2 days -55 minutes"),
        ),
        (
            direct,
            other,
            "2 days -5 minutes",
            Some("2 days -15 minutes"),
        ),
        (channel, owner, "10 minutes 15 seconds", None),
    ] {
        sqlx::query(
            "INSERT INTO public.voice_sessions(participant_id,channel_id,user_id,joined_at,left_at)
                     VALUES (gen_random_uuid(),$1,$2,now()-$3::interval,now()-$4::interval)",
        )
        .bind(channel)
        .bind(user)
        .bind(joined)
        .bind(left)
        .execute(&pool)
        .await
        .unwrap();
    }

    // Shares of 30 and 12½ minutes; 20 + 5½ minutes watched.
    for (share, user, started, ended) in [
        (
            "00000000-0000-0000-0000-00000000000a",
            owner,
            "40 minutes",
            Some("10 minutes"),
        ),
        (
            "00000000-0000-0000-0000-00000000000b",
            other,
            "12 minutes 30 seconds",
            None,
        ),
    ] {
        sqlx::query(
            "INSERT INTO public.screen_shares(share_id,participant_id,channel_id,user_id,audio,started_at,ended_at)
             VALUES ($1::uuid,gen_random_uuid(),$2,$3,true,now()-$4::interval,now()-$5::interval)",
        )
        .bind(share)
        .bind(channel)
        .bind(user)
        .bind(started)
        .bind(ended)
        .execute(&pool)
        .await
        .unwrap();
    }
    for (share, user, started, ended) in [
        (
            "00000000-0000-0000-0000-00000000000a",
            other,
            "35 minutes",
            "15 minutes",
        ),
        (
            "00000000-0000-0000-0000-00000000000b",
            owner,
            "6 minutes",
            "30 seconds",
        ),
    ] {
        sqlx::query(
            "INSERT INTO public.screen_share_views(view_id,share_id,channel_id,user_id,started_at,ended_at)
             VALUES (gen_random_uuid(),$1::uuid,$2,$3,now()-$4::interval,now()-$5::interval)",
        )
        .bind(share)
        .bind(channel)
        .bind(user)
        .bind(started)
        .bind(ended)
        .execute(&pool)
        .await
        .unwrap();
    }

    sqlx::query(
        "INSERT INTO public.caper_squish_totals(client,squishes,flings) VALUES ('ios',14,3),('web',6,1)",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO public.caper_squish_moods(mood,total) VALUES ('love',7),('starry',3),('happy',0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO public.caper_squish_countries(country,squishes,flings) VALUES ('CA',4,0),('US',9,1),('MX',0,2)",
    )
    .execute(&pool)
    .await
    .unwrap();

    // One live custom emoji; a removed one and one in a deleted space aren't counted.
    for (external, removed) in [("statsparrot1", false), ("statsparrot2", true)] {
        let asset = format!("{external}-asset");
        sqlx::query("INSERT INTO public.assets(external_id,owner_id,purpose,space_id,kind,content_type,filename,byte_size,uploaded_at)
                     VALUES ($1,$2,'emoji',$3,'image','image/png','e.png',10,now())")
            .bind(&asset).bind(owner).bind(space).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO public.space_emojis(external_id,space_id,asset_id,name,created_by,deleted_at)
                     VALUES ($1,$2,$3,$1,$4,CASE WHEN $5 THEN now() END)")
            .bind(external).bind(space).bind(&asset).bind(owner).bind(removed).execute(&pool).await.unwrap();
    }
    let (mut state, _) = state();
    state.database = Some(pool.clone());
    let response = app(state)
        .oneshot(Request::get("/api/stats").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "public, max-age=300");
    let mut body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap();
    assert!(
        body.as_object_mut()
            .unwrap()
            .remove("updatedAt")
            .unwrap()
            .is_string()
    );
    assert_eq!(
        body,
        json!({
            "accounts": 2,
            "spaces": 1,
            "channels": 1,
            "messages": 3,
            "reactions": 27,
            "customEmojis": 1,
            "voiceMessages": 1,
            "attachments": 2,
            "voiceMinutes": 60 + 45 + 10 + 11 + 10 + 10,
            "voiceCalls": 4,
            // Each call from its first join to its last leave: 60, 55, 10 and 10¼.
            "voiceCallMinutes": 135,
            "longestVoiceCallMinutes": 60,
            "screenShares": 2,
            // 30 + 12½ (the open share counts up to now), in whole minutes.
            "screenShareMinutes": 42,
            "screenWatchMinutes": 25,
            "longestScreenShareMinutes": 30,
            // Only squishes with a country: CA 4 + US 9 + MX 0, not the 20 overall.
            "caperSquishes": 13,
            "caperFlings": 4,
            "caperMoods": [
                { "mood": "love", "count": 7 },
                { "mood": "starry", "count": 3 },
            ],
            "caperCountries": [
                { "country": "US", "squishes": 9 },
                { "country": "CA", "squishes": 4 },
            ],
            "topReactions": [
                { "emoji": "🎉", "count": 6 },
                { "emoji": "😂", "count": 5 },
                { "emoji": "🔥", "count": 4 },
                { "emoji": "👀", "count": 3 },
                { "emoji": "🙏", "count": 2 },
            ],
        })
    );
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable Postgres DATABASE_URL"]
async fn caper_squishes_track_global_and_per_account_totals(pool: sqlx::PgPool) {
    let user_id: i64 = sqlx::query_scalar(
        "INSERT INTO public.users(external_id,username,display_name) VALUES ('squish-user','squisher','Squisher') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let token = "squish-session-token";
    sqlx::query(
        "INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES ($1,$2,now()+interval '1 hour')",
    )
    .bind(Sha256::digest(token.as_bytes()).as_slice())
    .bind(user_id)
    .execute(&pool)
    .await
    .unwrap();

    let (mut state, _) = state();
    state.database = Some(pool.clone());
    state.auth = auth::AuthVerifier::new();

    // Signed-out squish counts toward global totals only.
    let signed_out = app(state.clone())
        .oneshot(
            Request::post("/api/squishes")
                .header("content-type", "application/json")
                .header("cf-connecting-ip", "203.0.113.10")
                .header("cf-ipcountry", "US")
                .body(Body::from(
                    json!({"squishes": 5, "flings": 1, "client": "ios"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(signed_out.status(), StatusCode::NO_CONTENT);
    assert_eq!(signed_out.headers()["cache-control"], "no-store");

    // Signed-in squishes accumulate both per-account and globally.
    // Unknown (XX) locations count globally but on no country.
    for (payload, country) in [
        (json!({"squishes": 7, "flings": 2, "client": "web"}), "CA"),
        (json!({"squishes": 3, "flings": 0, "client": "macos"}), "us"),
        (json!({"squishes": 2, "flings": 0, "client": "linux"}), "XX"),
    ] {
        let response = app(state.clone())
            .oneshot(
                Request::post("/api/squishes")
                    .header("content-type", "application/json")
                    .header("cf-ipcountry", country)
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }

    // Callers can ask which country their squishes count toward.
    for (header, expected) in [
        (Some("ca"), json!("CA")),
        (Some("XX"), Value::Null),
        (None, Value::Null),
    ] {
        let mut request = Request::get("/api/squishes");
        if let Some(country) = header {
            request = request.header("cf-ipcountry", country);
        }
        let response = app(state.clone())
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["cache-control"], "no-store");
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1024).await.unwrap()).unwrap();
        assert_eq!(body, json!({ "country": expected }));
    }

    // Invalid empty batch is rejected.
    let bad = app(state.clone())
        .oneshot(
            Request::post("/api/squishes")
                .header("content-type", "application/json")
                .body(Body::from(json!({"squishes": 0, "flings": 0}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);

    // Per-account endpoint returns only the signed-in user's totals.
    let mine = app(state.clone())
        .oneshot(
            Request::get("/api/account/squishes")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(mine.status(), StatusCode::OK);
    let mine_body: Value =
        serde_json::from_slice(&to_bytes(mine.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(mine_body, json!({"squishes": 12, "flings": 2}));

    // Public stats endpoint aggregates across signed-in and signed-out clients.
    let stats_response = app(state)
        .oneshot(Request::get("/api/stats").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(stats_response.status(), StatusCode::OK);
    let stats_body: Value =
        serde_json::from_slice(&to_bytes(stats_response.into_body(), 65536).await.unwrap())
            .unwrap();
    // The XX batch has no country, so it isn't shown.
    assert_eq!(stats_body["caperSquishes"], json!(15));
    // Squishing while signed in records where the account uses Caper from.
    let account_country: Option<String> =
        sqlx::query_scalar("SELECT country FROM public.users WHERE id=$1")
            .bind(user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(account_country.as_deref(), Some("US"));
    assert_eq!(
        stats_body["caperCountries"],
        json!([
            { "country": "US", "squishes": 8 },
            { "country": "CA", "squishes": 7 },
        ])
    );
    assert_eq!(stats_body["caperFlings"], json!(3));
    assert_eq!(
        stats_body["caperMoods"],
        json!([
            { "mood": "happy", "count": 14 },
            { "mood": "dizzy", "count": 3 },
        ])
    );
}

#[tokio::test]
async fn compression_layer_runs_after_picture_signing_and_skips_sse() {
    let picture = "a".repeat(crate::pictures::ID_LENGTH);
    let picture_for_route = picture.clone();
    let test_routes = Router::new()
        .route(
            "/_test/picture",
            get(move || {
                let picture = picture_for_route.clone();
                async move {
                    // Exceed the 1 KiB compression threshold so gzip/br activates.
                    Json(json!({
                        "account": {"id": "me", "avatarId": 1, "avatarAsset": picture},
                        "padding": "0123456789abcdef".repeat(80),
                    }))
                }
            }),
        )
        .route("/_test/small", get(|| async { Json(json!({"ok": true})) }))
        .route(
            "/_test/sse",
            get(|| async {
                Sse::new(stream::iter([Ok::<_, std::convert::Infallible>(
                    Event::default().data("hello".repeat(256)),
                )]))
            }),
        );

    let lazy_pool = sqlx::PgPool::connect_lazy("postgres://127.0.0.1/unused").unwrap();
    let lazy_broker = redis::Client::open("redis://127.0.0.1/").unwrap();
    let mut chat = crate::chat::Chat::new(lazy_pool, lazy_broker);
    chat.cdn = Some(Arc::new(crate::assets::CdnSigner::new(
        "https://cdn.test".into(),
        vec![7; 32],
    )));
    let mut signed_state = AppState::new(Config::test(false), Arc::new(Mock::new()));
    signed_state.chat = Some(chat);

    let unsigned_state = AppState::new(Config::test(false), Arc::new(Mock::new()));

    let signed_app = app_router(signed_state, test_routes.clone());
    let unsigned_app = app_router(unsigned_state, test_routes);

    // 1. Uncompressed response gets picture URLs signed by `sign_picture_urls`.
    let plain = signed_app
        .clone()
        .oneshot(Request::get("/_test/picture").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(plain.status(), StatusCode::OK);
    assert!(plain.headers().get("content-encoding").is_none());
    let plain_body: Value =
        serde_json::from_slice(&to_bytes(plain.into_body(), 65536).await.unwrap()).unwrap();
    assert!(
        plain_body["account"]["avatarUrl"]
            .as_str()
            .is_some_and(|url| url.starts_with("https://cdn.test/assets/")),
        "expected signed avatarUrl in {plain_body}"
    );

    // 2. Gzip response compresses AFTER `sign_picture_urls` signs the uncompressed body.
    let gzip_signed = signed_app
        .clone()
        .oneshot(
            Request::get("/_test/picture")
                .header("accept-encoding", "gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(gzip_signed.status(), StatusCode::OK);
    assert_eq!(
        gzip_signed
            .headers()
            .get("content-encoding")
            .and_then(|v| v.to_str().ok()),
        Some("gzip")
    );
    let gzip_signed_bytes = to_bytes(gzip_signed.into_body(), 65536).await.unwrap();
    assert_eq!(&gzip_signed_bytes[..2], &[0x1f, 0x8b]);

    let gzip_unsigned = unsigned_app
        .oneshot(
            Request::get("/_test/picture")
                .header("accept-encoding", "gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let gzip_unsigned_bytes = to_bytes(gzip_unsigned.into_body(), 65536).await.unwrap();
    // Adding the signed avatarUrl changes the compressed payload length (proving
    // `sign_picture_urls` saw the uncompressed JSON before gzip ran).
    assert!(
        gzip_signed_bytes.len() > gzip_unsigned_bytes.len(),
        "signed gzip ({}) should include signed avatarUrl compared to unsigned gzip ({})",
        gzip_signed_bytes.len(),
        gzip_unsigned_bytes.len()
    );

    // 3. Brotli compression works when requested on payloads > 1 KiB.
    let br_response = signed_app
        .clone()
        .oneshot(
            Request::get("/api/limits")
                .header("accept-encoding", "br")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(br_response.status(), StatusCode::OK);
    assert_eq!(
        br_response
            .headers()
            .get("content-encoding")
            .and_then(|v| v.to_str().ok()),
        Some("br")
    );

    // 4. Small responses (<= 1 KiB) skip compression.
    let small = signed_app
        .clone()
        .oneshot(
            Request::get("/_test/small")
                .header("accept-encoding", "gzip, br")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(small.status(), StatusCode::OK);
    assert!(
        small.headers().get("content-encoding").is_none(),
        "small responses (<= 1 KiB) should not be compressed"
    );

    // 5. SSE (`text/event-stream`) must remain uncompressed.
    let sse = signed_app
        .oneshot(
            Request::get("/_test/sse")
                .header("accept-encoding", "gzip, br")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sse.status(), StatusCode::OK);
    assert!(
        sse.headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.starts_with("text/event-stream"))
    );
    assert!(
        sse.headers().get("content-encoding").is_none(),
        "SSE responses must not be compressed"
    );
}
