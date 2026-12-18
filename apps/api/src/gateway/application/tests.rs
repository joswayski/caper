use super::*;
use futures_util::{SinkExt, StreamExt};
use sqlx::{
    Connection, Executor,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{future::IntoFuture, str::FromStr};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

// Only provider provisioning is mocked; sockets, authorization and shared state
// below use the real implementations and disposable Postgres/Valkey.
struct Provider {
    entered: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
}
#[async_trait::async_trait]
impl crate::Provider for Provider {
    async fn create_session(&self, _: &Config) -> Result<String, crate::ProviderError> {
        self.entered.notify_one();
        self.release.notified().await;
        Ok(Uuid::new_v4().to_string())
    }
    async fn turn(&self, _: &Config) -> Result<Vec<crate::IceServer>, crate::ProviderError> {
        Ok(vec![])
    }
    async fn revoke_turn(&self, _: &Config, _: &str) -> Result<(), crate::ProviderError> {
        Ok(())
    }
    async fn session_tracks(&self, _: &Config, _: &str) -> Result<Value, crate::ProviderError> {
        Ok(json!({"tracks":[]}))
    }
    async fn tracks_new(
        &self,
        _: &Config,
        _: &str,
        _: Value,
    ) -> Result<Value, crate::ProviderError> {
        unreachable!("no audio negotiation in gateway test")
    }
    async fn negotiate(
        &self,
        _: &Config,
        _: &str,
        _: Value,
    ) -> Result<Value, crate::ProviderError> {
        unreachable!("no audio negotiation in gateway test")
    }
    async fn close(&self, _: &Config, _: &str, _: &str) -> Result<Value, crate::ProviderError> {
        unreachable!("no audio tracks in gateway test")
    }
}

#[test]
fn protocol_limits_and_path_validation_are_explicit() {
    assert!(valid_id("Ab0123456789"));
    assert!(!valid_id("../secret/id"));
    assert!(!valid_id(""));
    assert!(serde_json::from_value::<Frame>(json!({"type":"subscribe","id":"a","kind":"presence","userIds":["user"],"arbitrary":true})).is_err());
    assert!(
        serde_json::from_value::<Frame>(json!({"type":"activity","activityAgeMs":-1})).is_err()
    );
    assert!(serde_json::from_value::<Frame>(json!({"type":"subscribe","id":"a","kind":"chat","channelId":"Ab0123456789","after":"9007199254740993"})).is_ok());
}

#[test]
fn presence_snapshot_frames_keep_their_bytes() {
    // Every client parses this frame; building it without `json!` copies must
    // not change a byte.
    let members = vec![
        json!({"userId":"zed123456789","status":"online"}),
        json!({"userId":"amy123456789","status":"offline"}),
    ];
    let frame = event_frame(
        "presence-1",
        presence_snapshot(Value::Array(members.clone())),
    );
    let expected = r#"{"event":{"members":[{"status":"online","userId":"zed123456789"},{"status":"offline","userId":"amy123456789"}],"type":"snapshot"},"id":"presence-1","type":"event"}"#;
    assert_eq!(frame.to_string(), expected);
    assert_eq!(
        json!({"type":"event","id":"presence-1","event":json!({"type":"snapshot","members":json!(members)})}).to_string(),
        expected
    );
}

#[test]
fn room_read_presence_snapshot_shares_arc_for_non_participants_and_marks_own_for_participant() {
    let mut registry = crate::Registry {
        revision: 7,
        ..Default::default()
    };
    let participant_id = Uuid::new_v4();
    let now = crate::Timestamp::now();
    registry.participants.insert(
        participant_id,
        crate::Participant {
            id: participant_id,
            token: "tok".into(),
            account_session: None,
            user_id: Some(42),
            avatar_id: Some(3),
            avatar_asset: None,
            name: "Alice".into(),
            session: "sess".into(),
            receive_session: None,
            turn_usernames: Vec::new(),
            turn: None,
            turn_retired: Vec::new(),
            turn_claim: None,
            turn_attempts: VecDeque::new(),
            muted: false,
            deafened: false,
            listening: true,
            state_sequence: 0,
            lease: now,
            joined: now,
            voice_join_pending: false,
            tracks: HashMap::new(),
            subscriptions: HashMap::new(),
            pending_offer: false,
            operation: false,
            operation_started: None,
            restart: None,
            restart_acknowledged: 0,
            operations: VecDeque::new(),
            monitor: None,
            events: None,
            share: None,
        },
    );
    let read = RoomRead {
        registry: Arc::new(registry),
        access: Arc::new(HashMap::new()),
        public_snapshot: Arc::new(std::sync::OnceLock::new()),
        presence_snapshot: Arc::new(std::sync::OnceLock::new()),
    };

    let viewer_a = read.presence_snapshot_for(Some(99), None);
    let viewer_b = read.presence_snapshot_for(Some(100), None);
    let anon = read.presence_snapshot_for(None, None);
    assert!(
        Arc::ptr_eq(&viewer_a, &viewer_b),
        "non-participant watchers must share one serialized Arc<str>"
    );
    assert!(Arc::ptr_eq(&viewer_a, &anon));
    let parsed_other: Value = serde_json::from_str(&viewer_a).unwrap();
    assert_eq!(parsed_other["type"], "snapshot");
    assert!(parsed_other["participants"][0].get("own").is_none());

    let self_view = read.presence_snapshot_for(Some(42), None);
    assert!(!Arc::ptr_eq(&viewer_a, &self_view));
    let parsed_self: Value = serde_json::from_str(&self_view).unwrap();
    assert_eq!(parsed_self["type"], "snapshot");
    assert_eq!(parsed_self["participants"][0]["own"], true);

    assert!(Arc::ptr_eq(
        &viewer_a,
        &read.presence_snapshot_for(Some(101), None)
    ));
}

#[test]
fn delta_channel_registration_marks_only_pending_feeds_ready() {
    let app = Application::default();
    let a = app.channel("ch_a");
    let b = app.channel("ch_b");
    assert!(!*a.registered.borrow());
    assert!(!*b.registered.borrow());

    let mut pending = app.take_pending_channels();
    pending.sort();
    assert_eq!(pending, vec!["ch_a", "ch_b"]);
    assert!(app.take_pending_channels().is_empty());

    app.mark_registered(&["ch_a".to_owned()]);
    assert!(*a.registered.borrow());
    assert!(!*b.registered.borrow());

    let _ = app.channel("ch_a");
    assert!(app.take_pending_channels().is_empty());
    let _ = app.channel("ch_b");
    assert_eq!(app.take_pending_channels(), vec!["ch_b"]);
}

#[test]
fn activity_age_accumulates_without_subtracting_from_instant() {
    let now = tokio::time::Instant::now();
    // Large reported ages (e.g. 24h on a freshly booted Linux kernel) never underflow.
    let age = current_activity_age_ms(now, 86_400_000);
    assert!(age >= 86_400_000);
    // Overflow saturates at u64::MAX instead of wrapping.
    assert_eq!(current_activity_age_ms(now, u64::MAX), u64::MAX);
}

#[test]
fn tick_activity_age_skips_renewal_until_client_reports() {
    assert_eq!(tick_activity_age_ms(None), None);
    let now = tokio::time::Instant::now();
    let age = tick_activity_age_ms(Some((now, 1_500))).expect("reported activity");
    assert!(age >= 1_500);
}

#[tokio::test(start_paused = true)]
async fn activity_renews_presence_only_when_the_stored_input_falls_behind() {
    assert!(activity_renewal_due(None, 0));
    let renewed = tokio::time::Instant::now();
    // Steady input reports a fresh age every second: the stored one holds.
    tokio::time::advance(Duration::from_millis(4_000)).await;
    assert!(!activity_renewal_due(Some((renewed, 0)), 0));
    tokio::time::advance(Duration::from_millis(1_000)).await;
    assert!(activity_renewal_due(Some((renewed, 0)), 0));
    // Input after a quiet spell renews at once, even right after a heartbeat.
    let renewed = tokio::time::Instant::now();
    assert!(activity_renewal_due(Some((renewed, 30_000)), 0));
    assert!(!activity_renewal_due(Some((renewed, 30_000)), 27_000));
}

#[test]
fn subscription_limit_allows_replacing_existing_id_at_cap() {
    assert!(can_accept_subscription(
        MAX_SUBSCRIPTIONS - 1,
        false,
        "sub-1"
    ));
    assert!(!can_accept_subscription(
        MAX_SUBSCRIPTIONS,
        false,
        "new-sub"
    ));
    assert!(can_accept_subscription(
        MAX_SUBSCRIPTIONS,
        true,
        "existing-sub"
    ));
    assert!(!can_accept_subscription(0, false, ""));
    assert!(!can_accept_subscription(0, true, &"a".repeat(65)));
}

#[tokio::test]
async fn local_fanout_does_not_wake_unrelated_channels() {
    let app = Application::default();
    let left = app.channel("left");
    let right = app.channel("right");
    let mut a = left.events.subscribe();
    let mut b = right.events.subscribe();
    let mut a_ephemeral = left.ephemeral_events.subscribe();
    let mut b_ephemeral = right.ephemeral_events.subscribe();
    let payload = json!({"type":"typing.updated","channelId":"right"});
    app.dispatch(payload.clone(), None);
    let received = b_ephemeral.recv().await.unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&received.json).unwrap(),
        payload
    );
    assert!(matches!(
        a_ephemeral.try_recv(),
        Err(broadcast::error::TryRecvError::Empty)
    ));
    // Ephemeral traffic must never land on or evict the durable channel.
    assert!(matches!(
        b.try_recv(),
        Err(broadcast::error::TryRecvError::Empty)
    ));
    let durable = json!({"type":"message.created","channelId":"right","seq":"1"});
    app.dispatch(durable.clone(), None);
    let received = b.recv().await.unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&received.json).unwrap(),
        durable
    );
    assert!(matches!(
        a.try_recv(),
        Err(broadcast::error::TryRecvError::Empty)
    ));
}

#[tokio::test]
async fn wait_drained_returns_once_inflight_sockets_and_commands_finish() {
    let gateway = Gateway::new(Chat::new(
        PgPoolOptions::new()
            .connect_lazy("postgres://localhost:1/unused")
            .unwrap(),
        redis::Client::open("redis://localhost:1").unwrap(),
    ));
    tokio::time::timeout(Duration::from_millis(100), gateway.wait_drained())
        .await
        .expect("idle gateway must drain immediately");
    let guard = gateway.track_inflight();
    let waiter = tokio::spawn({
        let gateway = gateway.clone();
        async move {
            gateway.wait_drained().await;
        }
    });
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert!(
        !waiter.is_finished(),
        "drain must wait while a socket or detached command is still active"
    );
    drop(guard);
    tokio::time::timeout(Duration::from_millis(200), waiter)
        .await
        .expect("drain must complete as soon as inflight work finishes")
        .unwrap();
}

#[tokio::test]
async fn retired_unscoped_media_cannot_subscribe_or_replay_commands() {
    let gateway = Gateway::new(Chat::new(
        PgPoolOptions::new()
            .connect_lazy("postgres://localhost:1/unused")
            .unwrap(),
        redis::Client::open("redis://localhost:1").unwrap(),
    ));
    for hash in [None, Some(vec![1])] {
        let identity = Identity {
            headers: Arc::new(HeaderMap::new()),
            user: hash.as_ref().map(|_| 1),
            external_id: None,
            hash,
            auth: None,
        };
        let error = room(&gateway, &identity, None).await.err().unwrap();
        assert_eq!(error.status, StatusCode::NOT_FOUND);
        for method in ["media.join", "media.snapshot", "media.state", "typing"] {
            let command: Command = serde_json::from_value(json!({
                "id": Uuid::new_v4(), "issuedAt": chrono::Utc::now().timestamp_millis(),
                "method": method, "token": "existing-demo-capability", "body": {}
            }))
            .unwrap();
            assert_eq!(
                execute(&gateway, &identity, &command)
                    .await
                    .unwrap_err()
                    .status,
                StatusCode::NOT_FOUND
            );
        }
    }
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn next(socket: &mut Socket, kind: &str, id: Option<&str>) -> Value {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let text = socket.next().await.unwrap().unwrap().into_text().unwrap();
            let value: Value = serde_json::from_str(&text).unwrap();
            if value["type"] == "heartbeat" {
                transmit(socket, json!({"type":"heartbeat","activityAgeMs":0})).await;
            }
            if value["type"] == kind && id.is_none_or(|id| value["id"] == id) {
                return value;
            }
        }
    })
    .await
    .expect("gateway event timeout")
}

async fn transmit(socket: &mut Socket, value: Value) {
    socket
        .send(tokio_tungstenite::tungstenite::Message::Text(
            value.to_string().into(),
        ))
        .await
        .unwrap();
}

async fn connect(address: std::net::SocketAddr, token: &str) -> Socket {
    let mut request = format!("ws://{address}/api/chat/events")
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("cookie", format!("caper_session={token}").parse().unwrap());
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    assert_eq!(
        next(&mut socket, "hello", None).await["idleTimeoutSeconds"],
        600
    );
    transmit(&mut socket, json!({"type":"heartbeat","activityAgeMs":0})).await;
    socket
}

#[tokio::test]
#[ignore = "requires disposable loopback CHAT_TEST_DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn multiplexed_presence_commands_and_cross_gateway_handoff() {
    let options =
        PgConnectOptions::from_str(&std::env::var("CHAT_TEST_DATABASE_URL").unwrap()).unwrap();
    assert!(matches!(options.get_host(), "127.0.0.1" | "localhost"));
    let mut admin = sqlx::PgConnection::connect_with(&options).await.unwrap();
    let database = format!("gateway_test_{}", Uuid::new_v4().simple());
    admin
        .execute(sqlx::AssertSqlSafe(format!("CREATE DATABASE {database}")))
        .await
        .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(12)
        .connect_with(options.database(&database))
        .await
        .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    chat::seed(&pool).await.unwrap();
    let user_external = crate::auth::random_id(12);
    let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,'owner','Owner') RETURNING id")
        .bind(&user_external).fetch_one(&pool).await.unwrap();
    let token = Uuid::new_v4().to_string();
    let hash = Sha256::digest(token.as_bytes()).to_vec();
    sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 hour')")
        .bind(&hash).bind(user).execute(&pool).await.unwrap();
    let space = crate::auth::random_id(12);
    let space_id: i64 = sqlx::query_scalar(
        "INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,'Space',$2) RETURNING id",
    )
    .bind(&space)
    .bind(user)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
        .bind(space_id)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    let channel = crate::auth::random_id(12);
    sqlx::query("INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,'general')")
        .bind(&channel)
        .bind(space_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) SELECT id,$2 FROM public.channels WHERE external_id=$1")
        .bind(&channel).bind(user).execute(&pool).await.unwrap();
    let redis_url = std::env::var("CHAT_TEST_VALKEY_URL").unwrap();
    assert!(
        redis_url.starts_with("redis://127.0.0.1:") || redis_url.starts_with("redis://localhost:")
    );
    let broker = redis::Client::open(redis_url).unwrap();
    let chat = Chat::new(pool.clone(), broker.clone());
    let chat_token = Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,user_id,name,account_session_hash) VALUES($1,$2,$3,'Owner',$4)")
        .bind(crate::auth::random_id(12)).bind(Sha256::digest(chat_token.as_bytes()).to_vec())
        .bind(user).bind(&hash).execute(&pool).await.unwrap();
    let mut servers = Vec::new();
    let mut gateways = Vec::new();
    let media_key = format!("caper:{{gateway-test-{}}}:state", Uuid::new_v4());
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    for _ in 0..2 {
        let mut app = AppState::with_database(
            Config::test(true),
            Arc::new(Provider {
                entered: entered.clone(),
                release: release.clone(),
            }),
            Some(pool.clone()),
        );
        app.auth = crate::auth::AuthVerifier::new();
        app.chat = Some(chat.clone());
        app.connect_media_store(&std::env::var("CHAT_TEST_VALKEY_URL").unwrap(), &media_key)
            .await
            .unwrap();
        let application = Application {
            state: Some(app),
            presence: Some(
                Presence::new(&broker, Duration::from_secs(600))
                    .await
                    .unwrap(),
            ),
            broker: Mutex::new(Some(Application::connect(&chat).await.unwrap())),
            idle_seconds: 600,
            ..Application::default()
        };
        let mut gateway = Gateway::new(chat.clone());
        gateway.application = Arc::new(application);
        gateway.start();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        servers.push(tokio::spawn(
            axum::serve(listener, super::super::router(gateway.clone())).into_future(),
        ));
        gateways.push((gateway, address));
    }
    let mut old = connect(gateways[0].1, &token).await;
    transmit(
        &mut old,
        json!({"type":"subscribe","kind":"chat","id":"chat","channelId":channel,"after":"0"}),
    )
    .await;
    assert_eq!(
        next(&mut old, "event", Some("chat")).await["event"]["cursor"],
        "0"
    );
    next(&mut old, "subscribed", Some("chat")).await;
    transmit(&mut old, json!({"type":"subscribe","kind":"presence","id":"people","spaceId":space,"userIds":[user_external]})).await;
    let snapshot = next(&mut old, "event", Some("people")).await;
    assert_eq!(snapshot["event"]["members"][0]["status"], "online");
    assert_eq!(snapshot["event"]["members"][0].get("doNotDisturb"), None);
    next(&mut old, "subscribed", Some("people")).await;
    // Do Not Disturb shows on a connected person, and clears when it ends.
    sqlx::query("INSERT INTO public.notification_settings(user_id,paused_until) VALUES($1,now()+interval '1 hour')")
        .bind(user).execute(&pool).await.unwrap();
    let snapshot = next(&mut old, "event", Some("people")).await;
    assert_eq!(
        snapshot["event"]["members"][0],
        json!({"userId": user_external, "status": "online", "doNotDisturb": true})
    );
    // A chosen status shows instead of activity: idle keeps Do Not Disturb,
    // invisible reads offline with no Do Not Disturb to give it away.
    let choose = |presence: &'static str| {
        let (pool, chat) = (pool.clone(), chat.clone());
        let user_external = user_external.clone();
        async move {
            sqlx::query("UPDATE public.notification_settings SET presence=$2 WHERE user_id=$1")
                .bind(user)
                .bind(presence)
                .execute(&pool)
                .await
                .unwrap();
            chat.publish(
                crate::presence::CHANGES_TOPIC,
                &json!({"userId": user_external}),
            )
            .await;
        }
    };
    choose("idle").await;
    let snapshot = next(&mut old, "event", Some("people")).await;
    assert_eq!(
        snapshot["event"]["members"][0],
        json!({"userId": user_external, "status": "idle", "doNotDisturb": true})
    );
    choose("invisible").await;
    let snapshot = next(&mut old, "event", Some("people")).await;
    assert_eq!(
        snapshot["event"]["members"][0],
        json!({"userId": user_external, "status": "offline"})
    );
    choose("online").await;
    let snapshot = next(&mut old, "event", Some("people")).await;
    assert_eq!(
        snapshot["event"]["members"][0],
        json!({"userId": user_external, "status": "online", "doNotDisturb": true})
    );
    sqlx::query("UPDATE public.notification_settings SET paused_until=now()-interval '1 second' WHERE user_id=$1")
        .bind(user).execute(&pool).await.unwrap();
    let snapshot = next(&mut old, "event", Some("people")).await;
    assert_eq!(
        snapshot["event"]["members"][0],
        json!({"userId": user_external, "status": "online"})
    );
    // The server-derived roster uses one subscription even beyond the explicit
    // ID limit, and never includes another space's members.
    let mut roster_socket = connect(gateways[1].1, &token).await;
    let mut member_ids = Vec::new();
    for index in 0..102 {
        let external = crate::auth::random_id(12);
        let id: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,$2,'Member') RETURNING id")
            .bind(&external).bind(format!("member{index}")).fetch_one(&pool).await.unwrap();
        if index < 101 {
            sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
                .bind(space_id)
                .bind(id)
                .execute(&pool)
                .await
                .unwrap();
            member_ids.push(external);
        } else {
            let other_space: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,'Other',$2) RETURNING id")
                .bind(crate::auth::random_id(12)).bind(id).fetch_one(&pool).await.unwrap();
            sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
                .bind(other_space)
                .bind(id)
                .execute(&pool)
                .await
                .unwrap();
        }
    }
    transmit(
        &mut roster_socket,
        json!({"type":"subscribe","kind":"presence","id":"all","spaceId":space,"allMembers":true}),
    )
    .await;
    let snapshot = next(&mut roster_socket, "event", Some("all")).await;
    let members = snapshot["event"]["members"].as_array().unwrap();
    assert_eq!(members.len(), 102);
    assert!(
        members
            .iter()
            .all(|member| member["userId"] == user_external
                || member_ids.iter().any(|id| member["userId"] == *id))
    );
    next(&mut roster_socket, "subscribed", Some("all")).await;
    transmit(&mut roster_socket, json!({"type":"subscribe","kind":"presence","id":"too-many","spaceId":space,"userIds":member_ids})).await;
    assert_eq!(
        next(&mut roster_socket, "error", Some("too-many")).await["status"],
        400
    );
    transmit(&mut roster_socket, json!({"type":"subscribe","kind":"presence","id":"mixed","spaceId":space,"allMembers":true,"userIds":[user_external]})).await;
    assert_eq!(
        next(&mut roster_socket, "error", Some("mixed")).await["status"],
        400
    );
    sqlx::query("UPDATE public.space_members SET deleted_at=now() WHERE space_id=$1 AND user_id=(SELECT id FROM public.users WHERE external_id=$2)")
        .bind(space_id).bind(&member_ids[0]).execute(&pool).await.unwrap();
    let snapshot = next(&mut roster_socket, "event", Some("all")).await;
    let members = snapshot["event"]["members"].as_array().unwrap();
    assert_eq!(members.len(), 101);
    assert!(
        members
            .iter()
            .all(|member| member["userId"] != member_ids[0])
    );
    sqlx::query("UPDATE public.space_members SET deleted_at=NULL WHERE space_id=$1 AND user_id=(SELECT id FROM public.users WHERE external_id=$2)")
        .bind(space_id).bind(&member_ids[0]).execute(&pool).await.unwrap();
    assert_eq!(
        next(&mut roster_socket, "event", Some("all")).await["event"]["members"]
            .as_array()
            .unwrap()
            .len(),
        102
    );
    // A restored member gets a live watch as well as the repair snapshot.
    gateways[1]
        .0
        .application
        .presence
        .as_ref()
        .unwrap()
        .renew(&member_ids[0], "test-roster-connection", 0)
        .await
        .unwrap();
    // The published transition arrives well before the next full sweep.
    let snapshot = tokio::time::timeout(
        Duration::from_secs(2),
        next(&mut roster_socket, "event", Some("all")),
    )
    .await
    .expect("a published status change reaches watchers without waiting for a sweep");
    assert!(
        snapshot["event"]["members"]
            .as_array()
            .unwrap()
            .iter()
            .any(|member| member["userId"] == member_ids[0] && member["status"] == "online")
    );
    // Presence fields name the sign-in session, so phone push can tell it apart.
    let mut presence_broker = broker.get_multiplexed_async_connection().await.unwrap();
    let fields: Vec<String> = redis::cmd("HKEYS")
        .arg(format!("caper:presence:v1:{{{user_external}}}:sessions"))
        .query_async(&mut presence_broker)
        .await
        .unwrap();
    let tag = format!("{}:", crate::presence::session_tag(&hash));
    assert!(
        fields.iter().any(|field| field.starts_with(&tag)),
        "{fields:?}"
    );

    // Subscriptions that ended with an error free their slot without an
    // explicit unsubscribe, so they cannot exhaust the socket's limit.
    let mut refused = connect(gateways[0].1, &token).await;
    for index in 0..=MAX_SUBSCRIPTIONS {
        let id = format!("refused-{index}");
        transmit(
            &mut refused,
            json!({"type":"subscribe","kind":"unknown","id":id}),
        )
        .await;
        assert_eq!(next(&mut refused, "error", Some(&id)).await["status"], 400);
    }
    transmit(
        &mut refused,
        json!({"type":"subscribe","kind":"profiles","id":"profiles"}),
    )
    .await;
    next(&mut refused, "subscribed", Some("profiles")).await;
    drop(refused);

    // Commit two events but publish only the second: replay must repair the gap
    // and preserve order, rather than treating the broker as an ordered log.
    let mut tx = pool.begin().await.unwrap();
    for seq in 1..=2i64 {
        sqlx::query("INSERT INTO public.channel_events(channel_id,seq,payload) SELECT id,$2,$3 FROM public.channels WHERE external_id=$1")
            .bind(&channel).bind(seq).bind(json!({"type":"message.created","channelId":channel,"seq":seq.to_string()}))
            .execute(&mut *tx).await.unwrap();
    }
    sqlx::query("UPDATE public.channels SET last_seq=2 WHERE external_id=$1")
        .bind(&channel)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let mut connection = broker.get_multiplexed_async_connection().await.unwrap();
    let _: i64 = redis::cmd("PUBLISH")
        .arg(format!("{}:{channel}", chat::TOPIC))
        .arg(json!({"type":"message.created","channelId":channel,"seq":"2"}).to_string())
        .query_async(&mut connection)
        .await
        .unwrap();
    assert_eq!(
        next(&mut old, "event", Some("chat")).await["event"]["seq"],
        "1"
    );
    assert_eq!(
        next(&mut old, "event", Some("chat")).await["event"]["seq"],
        "2"
    );

    let mut typing_feed = broker.get_async_pubsub().await.unwrap();
    typing_feed
        .subscribe(format!("{}:{channel}", chat::TYPING_TOPIC))
        .await
        .unwrap();
    let mut pulses = typing_feed.on_message();
    let typing_id = Uuid::new_v4().to_string();
    // Reusing an ID with a different typing state must publish the new pulse,
    // rather than replaying a cached result or rejecting a receipt conflict.
    for active in [true, false] {
        transmit(&mut old, json!({"type":"command","id":typing_id,"issuedAt":chrono::Utc::now().timestamp_millis(),"method":"typing","channelId":channel,"chatToken":chat_token,"body":{"typing":active}})).await;
        assert_eq!(
            next(&mut old, "result", Some(&typing_id)).await["status"],
            204
        );
        let pulse = tokio::time::timeout(Duration::from_secs(2), pulses.next())
            .await
            .unwrap()
            .unwrap();
        let event: Value = serde_json::from_str(&pulse.get_payload::<String>().unwrap()).unwrap();
        assert_eq!(event["typing"], active);
        assert_eq!(event["author"]["id"], user_external);
        assert_eq!(event["channelId"], channel);
    }
    let receipts: Vec<String> = redis::cmd("KEYS")
        .arg(format!("*{typing_id}"))
        .query_async(&mut connection)
        .await
        .unwrap();
    assert!(
        receipts.is_empty(),
        "typing must not retain command receipts"
    );
    transmit(&mut old, json!({"type":"command","id":typing_id,"issuedAt":chrono::Utc::now().timestamp_millis(),"method":"typing","channelId":channel,"chatToken":"invalid-token","body":{"typing":true}})).await;
    assert_eq!(
        next(&mut old, "result", Some(&typing_id)).await["status"],
        401
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(100), pulses.next())
            .await
            .is_err(),
        "no receipt must not mean no authorization"
    );

    let id = Uuid::new_v4().to_string();
    let command = json!({"type":"command","id":id,"issuedAt":chrono::Utc::now().timestamp_millis(),"method":"media.join","channelId":channel,"body":{"name":"Owner"}});
    transmit(&mut old, command.clone()).await;
    tokio::time::timeout(Duration::from_secs(5), entered.notified())
        .await
        .unwrap();
    gateways[0].0.begin_shutdown();
    next(&mut old, "migrating", None).await;
    let http = crate::test_http_client();
    for (index, (_, address)) in gateways.iter().enumerate() {
        assert_eq!(
            http.get(format!("http://{address}/health"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            http.get(format!("http://{address}/readyz"))
                .send()
                .await
                .unwrap()
                .status(),
            [StatusCode::SERVICE_UNAVAILABLE, StatusCode::NO_CONTENT][index]
        );
    }
    let mut request = format!("ws://{}/api/chat/events", gateways[0].1)
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("cookie", format!("caper_session={token}").parse().unwrap());
    let error = tokio_tungstenite::connect_async(request)
        .await
        .err()
        .unwrap();
    assert!(matches!(
        error,
        tokio_tungstenite::tungstenite::Error::Http(response)
            if response.status() == StatusCode::SERVICE_UNAVAILABLE
    ));
    let mut replacement = connect(gateways[1].1, &token).await;
    // Every stream and command needs an account, so anonymous sockets are
    // refused before they can hold one of the gateway's connection slots.
    let anonymous = format!("ws://{}/api/chat/events", gateways[1].1)
        .into_client_request()
        .unwrap();
    let error = tokio_tungstenite::connect_async(anonymous)
        .await
        .err()
        .unwrap();
    assert!(matches!(
        error,
        tokio_tungstenite::tungstenite::Error::Http(response)
            if response.status() == StatusCode::UNAUTHORIZED
    ));
    // The current multiplexed protocol must keep delivering chat while the old
    // gateway drains, not just recover an accepted media command afterward.
    transmit(
        &mut replacement,
        json!({"type":"subscribe","kind":"chat","id":"chat","channelId":channel,"after":"1"}),
    )
    .await;
    assert_eq!(
        next(&mut replacement, "event", Some("chat")).await["event"]["seq"],
        "2",
        "the replacement replays only the missing message"
    );
    assert_eq!(
        next(&mut replacement, "event", Some("chat")).await["event"]["cursor"],
        "2"
    );
    next(&mut replacement, "subscribed", Some("chat")).await;
    chat::spawn_publisher(chat.clone());
    let response = crate::app(gateways[1].0.application.state.clone().unwrap())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/chat/channels/{channel}/messages"))
                .header("content-type", "application/json")
                .header("x-caper-chat-token", &chat_token)
                .body(Body::from(json!({"clientMessageId":Uuid::new_v4(),"text":"sent while the gateway is draining"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let during_rollout: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 128 * 1024).await.unwrap()).unwrap();
    assert_eq!(during_rollout["seq"], "3");
    assert_eq!(
        during_rollout["content"]["text"],
        "sent while the gateway is draining"
    );
    assert_eq!(during_rollout["author"]["id"], user_external);
    for socket in [&mut old, &mut replacement] {
        assert_eq!(
            next(socket, "event", Some("chat")).await["event"]["message"],
            during_rollout,
            "both sockets deliver the message during overlap"
        );
    }
    let draining_id = Uuid::new_v4().to_string();
    transmit(&mut old, json!({"type":"command","id":draining_id,"issuedAt":chrono::Utc::now().timestamp_millis(),"method":"media.status","channelId":channel})).await;
    let refused = next(&mut old, "result", Some(&draining_id)).await;
    assert_eq!(refused["status"], 503);
    assert_eq!(refused["body"]["code"], "gateway_draining");
    // Lose the original socket while the provider is still accepting Join.
    // Its detached command must finish; another gateway must not execute it.
    drop(old);
    transmit(&mut replacement, command.clone()).await;
    let pending = next(&mut replacement, "result", Some(&id)).await;
    assert_eq!(pending["status"], 409);
    assert_eq!(pending["body"]["code"], "command_pending");
    release.notify_one();
    let result = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            transmit(&mut replacement, command.clone()).await;
            let response = next(&mut replacement, "result", Some(&id)).await;
            if response["status"] != 409 {
                break response;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("detached Join never completed");
    assert_eq!(result["status"], 200, "{result}");
    let media_token = result["body"]["token"].as_str().unwrap();
    transmit(&mut replacement, command.clone()).await;
    assert_eq!(next(&mut replacement, "result", Some(&id)).await, result);
    let mut conflict = command;
    conflict["body"] = json!({"different":true});
    transmit(&mut replacement, conflict).await;
    assert_eq!(
        next(&mut replacement, "result", Some(&id)).await["status"],
        409
    );
    let statuses = gateways[1]
        .0
        .application
        .presence
        .as_ref()
        .unwrap()
        .statuses(std::slice::from_ref(&user_external))
        .await
        .unwrap();
    assert_eq!(
        statuses[0]["status"], "online",
        "old socket disappearing cannot clear its replacement"
    );

    transmit(&mut replacement, json!({"type":"subscribe","kind":"media","id":"room","channelId":channel,"token":media_token})).await;
    let roster = next(&mut replacement, "event", Some("room")).await;
    assert_eq!(
        roster["event"]["participants"].as_array().unwrap().len(),
        1,
        "retry Join cannot create another participant"
    );
    assert_eq!(roster["event"]["participants"][0]["name"], "Owner");
    assert_eq!(roster["event"]["participants"][0]["muted"], false);
    next(&mut replacement, "subscribed", Some("room")).await;
    // A spectator of the same room shares the room's reads on this gateway.
    transmit(
        &mut replacement,
        json!({"type":"subscribe","kind":"media","id":"watch","channelId":channel}),
    )
    .await;
    let watched = next(&mut replacement, "event", Some("watch")).await;
    assert_eq!(watched["event"]["participants"][0]["name"], "Owner");
    assert_eq!(watched["event"]["revision"], roster["event"]["revision"]);
    assert!(
        watched["event"]["participants"][0].get("token").is_none(),
        "spectators get no capabilities"
    );
    let mute = Uuid::new_v4().to_string();
    transmit(&mut replacement, json!({"type":"command","id":mute,"issuedAt":chrono::Utc::now().timestamp_millis(),"method":"media.state","channelId":channel,"token":media_token,"body":{"muted":true,"deafened":false,"sequence":1}})).await;
    // Result and pushed state can arrive in either order; neither is discarded.
    let (mut accepted, mut pushed, mut spectated) = (false, false, false);
    tokio::time::timeout(Duration::from_secs(8), async {
        while !accepted || !pushed || !spectated {
            let value: Value = serde_json::from_str(
                &replacement
                    .next()
                    .await
                    .unwrap()
                    .unwrap()
                    .into_text()
                    .unwrap(),
            )
            .unwrap();
            if value["type"] == "result" && value["id"] == mute {
                assert_eq!(value["status"], 204);
                accepted = true;
            }
            if value["type"] == "event" && value["id"] == "room" {
                assert_eq!(value["event"]["participants"][0]["muted"], true);
                pushed = true;
            }
            if value["type"] == "event" && value["id"] == "watch" {
                assert_eq!(value["event"]["participants"][0]["muted"], true);
                spectated = true;
            }
        }
    })
    .await
    .unwrap();

    transmit(&mut replacement, json!({"type":"subscribe","kind":"presence","id":"denied","spaceId":space,"userIds":["NotAMember12"]})).await;
    assert_eq!(
        next(&mut replacement, "error", Some("denied")).await["status"],
        403
    );
    sqlx::query("UPDATE public.space_members SET deleted_at=now() WHERE space_id=$1 AND user_id=$2 AND deleted_at IS NULL")
        .bind(space_id)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        next(&mut roster_socket, "error", Some("all")).await["status"],
        403
    );
    // Even a now-empty space cannot retain or establish an all-members feed.
    sqlx::query(
        "UPDATE public.space_members SET deleted_at=now() WHERE space_id=$1 AND deleted_at IS NULL",
    )
    .bind(space_id)
    .execute(&pool)
    .await
    .unwrap();
    transmit(&mut roster_socket, json!({"type":"subscribe","kind":"presence","id":"empty-denied","spaceId":space,"allMembers":true})).await;
    assert_eq!(
        next(&mut roster_socket, "error", Some("empty-denied")).await["status"],
        403
    );
    drop(roster_socket);
    transmit(
        &mut replacement,
        json!({"type":"subscribe","kind":"chat","id":"revoked","channelId":channel,"after":"0"}),
    )
    .await;
    let denied = next(&mut replacement, "error", Some("revoked")).await;
    assert!(matches!(denied["status"].as_u64(), Some(403 | 404)));
    // The removed member's spectator subscription ends at the room's next
    // change, without showing it.
    let mut room = gateways[1].0.application.state.clone().unwrap();
    room.media_channel = Some(channel.clone());
    room.update(|r| {
        for participant in r.participants.values_mut() {
            participant.deafened = true;
        }
        Ok(())
    })
    .await
    .unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let text = replacement
                .next()
                .await
                .unwrap()
                .unwrap()
                .into_text()
                .unwrap();
            let value: Value = serde_json::from_str(&text).unwrap();
            assert!(
                !(value["type"] == "event" && value["id"] == "watch"),
                "a removed member saw the change: {value}"
            );
            if value["type"] == "error" && value["id"] == "watch" {
                break value;
            }
        }
    })
    .await
    .expect("the removed member's room subscription never ended");
    assert!(
        matches!(ended["status"].as_u64(), Some(403 | 404)),
        "{ended}"
    );
    drop(replacement);
    for server in servers {
        server.abort();
    }
    pool.close().await;
    admin
        .execute(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE {database} WITH (FORCE)"
        )))
        .await
        .unwrap();
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn account_notifications_skip_history_replay_gaps_and_recheck_private_access(
    pool: sqlx::PgPool,
) {
    let mut users = Vec::new();
    for name in ["sender", "recipient", "unrelated"] {
        let external = crate::auth::random_id(12);
        let id: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name,avatar_id) VALUES($1,$2,$2,317) RETURNING id")
            .bind(external).bind(name).fetch_one(&pool).await.unwrap();
        let token = Uuid::new_v4().to_string();
        let hash = Sha256::digest(token.as_bytes()).to_vec();
        sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 hour')")
            .bind(&hash).bind(id).execute(&pool).await.unwrap();
        users.push((id, token, hash));
    }
    let sender = users[0].0;
    let recipient = users[1].0;
    let space: i64 = sqlx::query_scalar(
        "INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,'Studio',$2) RETURNING id",
    )
    .bind(crate::auth::random_id(12))
    .bind(sender)
    .fetch_one(&pool)
    .await
    .unwrap();
    let external = crate::auth::random_id(12);
    let channel: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name,private) VALUES($1,$2,'private',true) RETURNING id")
        .bind(&external).bind(space).fetch_one(&pool).await.unwrap();
    for user in [sender, recipient] {
        sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
            .bind(space)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) VALUES($1,$2)")
            .bind(channel)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO public.channel_members(channel_id,user_id) VALUES($1,$2)")
        .bind(channel)
        .bind(recipient)
        .execute(&pool)
        .await
        .unwrap();
    let session: i64 = sqlx::query_scalar("INSERT INTO public.chat_sessions(external_id,token_hash,user_id,name,account_session_hash) VALUES($1,$2,$3,'Sender',$4) RETURNING id")
        .bind(crate::auth::random_id(12)).bind(Sha256::digest(b"notification-test-chat").to_vec()).bind(sender).bind(&users[0].2).fetch_one(&pool).await.unwrap();
    let broker = redis::Client::open(std::env::var("CHAT_TEST_VALKEY_URL").unwrap()).unwrap();
    let chat = Chat::new(pool.clone(), broker.clone());
    let insert = |seq: i64, user: i64| {
        let pool = pool.clone();
        let chat = chat.clone();
        async move {
            let message: i64 = sqlx::query_scalar("INSERT INTO public.messages(external_id,channel_id,session_id,user_id,client_message_id,request_hash,channel_seq,payload) VALUES($1,$2,$3,$4,$5,$6,$7,$8) RETURNING id")
                .bind(crate::auth::random_id(15)).bind(channel).bind(session).bind(sender).bind(Uuid::new_v4()).bind(vec![1u8]).bind(seq)
                .bind(json!({"content":{"version":1,"type":"text","text":"private preview"}})).fetch_one(&pool).await.unwrap();
            let id = sqlx::query_scalar::<_, i64>("INSERT INTO public.notifications(user_id,kind,message_id,channel_id,space_id,actor_id) VALUES($1,'channel.message',$2,$3,$4,$5) RETURNING id")
                .bind(user).bind(message).bind(channel).bind(space).bind(sender).fetch_one(&pool).await.unwrap();
            crate::push::announce(Some(&chat), vec![user]);
            id
        }
    };
    let historical = insert(1, recipient).await;
    insert(2, users[2].0).await; // Global IDs are deliberately not contiguous per account.
    let mut state = AppState::with_database(
        Config::test(false),
        Arc::new(Cloudflare::new()),
        Some(pool.clone()),
    );
    state.chat = Some(chat.clone());
    let mut gateway = Gateway::new(chat.clone());
    gateway.application = Arc::new(Application {
        state: Some(state),
        presence: Some(
            Presence::new(&broker, Duration::from_secs(600))
                .await
                .unwrap(),
        ),
        broker: Mutex::new(Some(Application::connect(&chat).await.unwrap())),
        idle_seconds: 600,
        ..Application::default()
    });
    gateway.start();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(axum::serve(listener, super::super::router(gateway)).into_future());
    let mut socket = connect(address, &users[1].1).await;
    transmit(
        &mut socket,
        json!({"type":"subscribe","kind":"notifications","id":"alerts"}),
    )
    .await;
    assert_eq!(
        next(&mut socket, "event", Some("alerts")).await["event"],
        json!({"type":"ready","cursor":historical.to_string()})
    );
    next(&mut socket, "subscribed", Some("alerts")).await;
    // Do not discard notification frames while waiting for an unrelated error:
    // an unchanged head must not insert another ready before the live event.
    let started = tokio::time::Instant::now();
    let live = insert(3, recipient).await;
    let event = next(&mut socket, "event", Some("alerts")).await["event"].clone();
    // The announcement delivers it, well before the gateway's next full sweep.
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(event["type"], "notification.created");
    assert_eq!(event["seq"], live.to_string());
    assert_eq!(event["senderAvatarId"], 317);
    assert_eq!(event["channelId"], external);
    assert_eq!(event["body"], "private preview");
    assert!(event.get("senderAvatarUrl").is_none());
    // Resolve the current profile at delivery, not a picture frozen on the message.
    let picture = crate::auth::random_id(crate::pictures::ID_LENGTH);
    sqlx::query("INSERT INTO public.assets(external_id,owner_id,purpose,kind,content_type,filename,byte_size,uploaded_at) VALUES($1,$2,'avatar','image','image/png','avatar.png',10,now())")
        .bind(&picture).bind(sender).execute(&pool).await.unwrap();
    sqlx::query("UPDATE public.users SET avatar_asset=$1 WHERE id=$2")
        .bind(&picture)
        .bind(sender)
        .execute(&pool)
        .await
        .unwrap();
    let signer = crate::assets::CdnSigner::new("https://cdn.test".into(), vec![5; 32]);
    let alerts = crate::push::live::read(&pool, recipient, historical, live, Some(&signer))
        .await
        .unwrap();
    let url = reqwest::Url::parse(
        alerts[0].1.as_ref().unwrap()["senderAvatarUrl"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(url.host_str(), Some("cdn.test"));
    assert_eq!(url.path(), format!("/assets/{picture}"));
    assert!(
        url.query_pairs()
            .any(|(key, value)| key == "sig" && !value.is_empty())
    );
    assert_eq!(
        next(&mut socket, "event", Some("alerts")).await["event"],
        json!({"type":"ready","cursor":live.to_string()})
    );
    // A subscription that asks for it hears inbox changes that sent no alert.
    transmit(
        &mut socket,
        json!({"type":"subscribe","kind":"notifications","id":"inbox","inbox":true}),
    )
    .await;
    next(&mut socket, "subscribed", Some("inbox")).await;
    let started = tokio::time::Instant::now();
    crate::push::inbox_changed(Some(&chat), vec![users[2].0, recipient]);
    assert_eq!(
        next(&mut socket, "event", Some("inbox")).await["event"],
        json!({"type":"inbox.changed"})
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    transmit(&mut socket, json!({"type":"subscribe","kind":"notifications","id":"other","userIds":[users[0].0.to_string()]})).await;
    assert_eq!(
        next(&mut socket, "error", Some("other")).await["status"],
        400
    );
    drop(socket);
    // Another sign-in session (a phone) just saw input: this one still alerts,
    // as Discord's desktop does. Only phone pushes wait for the device in use.
    let recipient_external: String =
        sqlx::query_scalar("SELECT external_id FROM public.users WHERE id=$1")
            .bind(recipient)
            .fetch_one(&pool)
            .await
            .unwrap();
    let presence = Presence::new(&broker, Duration::from_secs(600))
        .await
        .unwrap();
    // Resume includes only this account's rows, even though the cursor is global.
    let mut replay = connect(address, &users[1].1).await;
    // Answer the connection's first heartbeat (which `next` reports as fresh
    // activity) before declaring this desktop idle, so that reply can't land
    // after the declaration and race the replay below.
    next(&mut replay, "heartbeat", None).await;
    // This desktop was last touched minutes ago; the phone just now.
    transmit(
        &mut replay,
        json!({"type":"heartbeat","activityAgeMs":300_000}),
    )
    .await;
    presence
        .renew(&recipient_external, "0123456789abcdef:phone", 0)
        .await
        .unwrap();
    transmit(
        &mut replay,
        json!({"type":"subscribe","kind":"notifications","id":"alerts","after":"0"}),
    )
    .await;
    for seq in [historical, live] {
        let event = next(&mut replay, "event", Some("alerts")).await["event"].clone();
        assert_eq!(event["type"], "notification.created");
        assert_eq!(event["seq"], seq.to_string());
        assert!(
            event.get("quiet").is_none(),
            "a desktop banner never goes quiet"
        );
    }
    assert_eq!(
        next(&mut replay, "event", Some("alerts")).await["event"],
        json!({"type":"ready","cursor":live.to_string()})
    );
    drop(replay);
    sqlx::query(
        "UPDATE public.channel_members SET deleted_at=now() WHERE channel_id=$1 AND user_id=$2",
    )
    .bind(channel)
    .bind(recipient)
    .execute(&pool)
    .await
    .unwrap();
    let suppressed = insert(4, recipient).await;
    let mut replay = connect(address, &users[1].1).await;
    transmit(
        &mut replay,
        json!({"type":"subscribe","kind":"notifications","id":"alerts","after":live.to_string()}),
    )
    .await;
    assert_eq!(
        next(&mut replay, "event", Some("alerts")).await["event"],
        json!({"type":"ready","cursor":suppressed.to_string()})
    );
    next(&mut replay, "subscribed", Some("alerts")).await;
    let suppressed_live = insert(5, recipient).await;
    assert_eq!(
        next(&mut replay, "event", Some("alerts")).await["event"],
        json!({"type":"ready","cursor":suppressed_live.to_string()})
    );
    sqlx::query("UPDATE public.account_sessions SET revoked_at=now() WHERE token_hash=$1")
        .bind(&users[1].2)
        .execute(&pool)
        .await
        .unwrap();
    transmit(
        &mut replay,
        json!({"type":"subscribe","kind":"notifications","id":"expired"}),
    )
    .await;
    assert_eq!(
        next(&mut replay, "error", Some("expired")).await["status"],
        401
    );
    drop(replay);
    server.abort();
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn profile_and_space_changes_reach_only_people_who_can_see_them(pool: sqlx::PgPool) {
    let mut users = Vec::new();
    for name in ["changer", "member", "stranger"] {
        let external = crate::auth::random_id(12);
        let id: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name,avatar_id) VALUES($1,$2,$2,317) RETURNING id")
            .bind(&external).bind(name).fetch_one(&pool).await.unwrap();
        let token = Uuid::new_v4().to_string();
        sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 hour')")
            .bind(Sha256::digest(token.as_bytes()).to_vec()).bind(id).execute(&pool).await.unwrap();
        users.push((id, external, token));
    }
    let (changer, member) = (users[0].0, users[1].0);
    let space_external = crate::auth::random_id(12);
    let space: i64 = sqlx::query_scalar(
        "INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,'Studio',$2) RETURNING id",
    )
    .bind(&space_external)
    .bind(changer)
    .fetch_one(&pool)
    .await
    .unwrap();
    for user in [changer, member] {
        sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
            .bind(space)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
    }
    let picture = crate::auth::random_id(crate::pictures::ID_LENGTH);
    sqlx::query("INSERT INTO public.assets(external_id,owner_id,purpose,kind,content_type,filename,byte_size,uploaded_at) VALUES($1,$2,'avatar','image','image/gif','avatar.gif',10,now())")
        .bind(&picture).bind(changer).execute(&pool).await.unwrap();
    sqlx::query("UPDATE public.users SET avatar_asset=$1, display_name='Renamed' WHERE id=$2")
        .bind(&picture)
        .bind(changer)
        .execute(&pool)
        .await
        .unwrap();

    let broker = redis::Client::open(std::env::var("CHAT_TEST_VALKEY_URL").unwrap()).unwrap();
    let mut chat = Chat::new(pool.clone(), broker.clone());
    let signer = Arc::new(crate::assets::CdnSigner::new(
        "https://cdn.test".into(),
        vec![5; 32],
    ));
    chat.cdn = Some(signer.clone());
    let mut state = AppState::with_database(
        Config::test(false),
        Arc::new(Cloudflare::new()),
        Some(pool.clone()),
    );
    state.chat = Some(chat.clone());
    let mut gateway = Gateway::new(chat.clone());
    gateway.application = Arc::new(Application {
        state: Some(state.clone()),
        presence: Some(
            Presence::new(&broker, Duration::from_secs(600))
                .await
                .unwrap(),
        ),
        broker: Mutex::new(Some(Application::connect(&chat).await.unwrap())),
        idle_seconds: 600,
        ..Application::default()
    });
    gateway.start();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(axum::serve(listener, super::super::router(gateway)).into_future());

    let mut sockets = Vec::new();
    for (_, _, token) in &users[1..] {
        let mut socket = connect(address, token).await;
        transmit(
            &mut socket,
            json!({"type":"subscribe","kind":"profiles","id":"profiles"}),
        )
        .await;
        next(&mut socket, "subscribed", Some("profiles")).await;
        sockets.push(socket);
    }
    let [mut watcher, mut stranger] = <[Socket; 2]>::try_from(sockets).ok().unwrap();
    transmit(
        &mut watcher,
        json!({"type":"subscribe","kind":"profiles","id":"bad","after":"1"}),
    )
    .await;
    assert_eq!(
        next(&mut watcher, "error", Some("bad")).await["status"],
        400
    );

    // Retry until the gateway's broker subscription is up; delivery is best effort.
    let mut update = None;
    for _ in 0..10 {
        crate::profiles::publish_account(&state, changer)
            .await
            .unwrap();
        if let Ok(event) = tokio::time::timeout(
            Duration::from_millis(500),
            next(&mut watcher, "event", Some("profiles")),
        )
        .await
        {
            update = Some(event["event"].clone());
            break;
        }
    }
    let update = update.expect("profile update delivered");
    let signed = signer.url(
        &crate::assets::original_key(&picture),
        chrono::Utc::now().timestamp(),
    );
    assert_eq!(
        update,
        json!({"type":"profile.updated","person":{"id":users[0].1,"username":"changer",
            "displayName":"Renamed","avatarId":317,"avatarAsset":picture,"avatarUrl":signed,"admin":false}})
    );
    crate::profiles::publish_space(&state, space).await.unwrap();
    let space_update = next(&mut watcher, "event", Some("profiles")).await["event"].clone();
    assert_eq!(space_update["type"], "space.updated");
    assert_eq!(space_update["space"]["id"], space_external);
    assert_eq!(space_update["space"]["name"], "Studio");
    assert!(space_update["space"].get("iconAsset").is_none());

    // Someone sharing no space or DM hears about neither.
    assert!(
        tokio::time::timeout(
            Duration::from_millis(500),
            next(&mut stranger, "event", Some("profiles"))
        )
        .await
        .is_err()
    );
    server.abort();
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL"]
async fn chat_replay_conceals_files_an_edit_replaced(pool: sqlx::PgPool) {
    let external = crate::auth::random_id(12);
    let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,'reader','Reader') RETURNING id")
        .bind(&external).fetch_one(&pool).await.unwrap();
    let hash = Sha256::digest(b"replay-reader").to_vec();
    sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 hour')")
        .bind(&hash).bind(user).execute(&pool).await.unwrap();
    let space: i64 = sqlx::query_scalar(
        "INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,'Space',$2) RETURNING id",
    )
    .bind(crate::auth::random_id(12))
    .bind(user)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
        .bind(space)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    let channel = crate::auth::random_id(12);
    let channel_id: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name,last_seq) VALUES($1,$2,'general',2) RETURNING id")
        .bind(&channel).bind(space).fetch_one(&pool).await.unwrap();
    let session: i64 = sqlx::query_scalar("INSERT INTO public.chat_sessions(external_id,token_hash,user_id,name) VALUES($1,$2,$3,'Reader') RETURNING id")
        .bind(crate::auth::random_id(12)).bind(Sha256::digest(b"replay-chat").to_vec()).bind(user).fetch_one(&pool).await.unwrap();
    let message: i64 = sqlx::query_scalar("INSERT INTO public.messages(external_id,channel_id,session_id,user_id,client_message_id,request_hash,channel_seq,payload) VALUES('replayed',$1,$2,$3,$4,$5,1,'{}') RETURNING id")
        .bind(channel_id).bind(session).bind(user).bind(Uuid::new_v4()).bind(vec![1u8]).fetch_one(&pool).await.unwrap();
    for (id, retired) in [("first-sent", true), ("render", false)] {
        sqlx::query("INSERT INTO public.assets(external_id,owner_id,purpose,channel_id,message_id,kind,content_type,filename,byte_size,uploaded_at,retired_at) VALUES($1,$2,'attachment',$3,$4,'image','image/avif','photo.avif',10,now(),CASE WHEN $5 THEN now() END)")
            .bind(id).bind(user).bind(channel_id).bind(message).bind(retired).execute(&pool).await.unwrap();
    }
    let file = |id: &str| json!({"id":id,"kind":"image","contentType":"image/avif","name":"photo.avif","size":10});
    for (seq, kind, files) in [
        (1, "message.created", vec![file("first-sent")]),
        (2, "message.edited", vec![file("render")]),
    ] {
        let message = json!({"id":"replayed","channelId":channel,"seq":"1","content":{"version":1,"type":"text","text":"","attachments":files},
            "forward":{"message":{"content":{"attachments":[file("first-sent")]}},"seq":"1"}});
        sqlx::query("INSERT INTO public.channel_events(channel_id,seq,payload) VALUES($1,$2,$3)")
            .bind(channel_id).bind(seq as i64)
            .bind(json!({"type":kind,"schemaVersion":1,"channelId":channel,"seq":seq.to_string(),"message":message}))
            .execute(&pool).await.unwrap();
    }
    let mut chat = Chat::new(
        pool.clone(),
        redis::Client::open("redis://127.0.0.1:1").unwrap(),
    );
    chat.cdn = Some(Arc::new(crate::assets::CdnSigner::new(
        "https://cdn.test".into(),
        vec![3; 32],
    )));
    let gateway = Gateway::new(chat);
    let identity = Identity {
        headers: Arc::new(HeaderMap::new()),
        hash: Some(hash),
        user: Some(user),
        external_id: Some(external),
        auth: None,
    };
    let sub: Subscribe =
        serde_json::from_value(json!({"id":"chat","kind":"chat","channelId":channel,"after":"0"}))
            .unwrap();
    let (out, mut frames) = mpsc::channel(8);
    let mut after = 0;
    let access = identity.check_channel(&gateway, &channel).await.unwrap();
    replay(&gateway, &identity, &sub, access, &out, &mut after)
        .await
        .unwrap();
    assert_eq!(after, 2);
    let frame_event = |frame: OutFrame| match frame {
        OutFrame::Json(value) | OutFrame::RawJson(value) => value["event"].clone(),
        OutFrame::Static(text) => serde_json::from_str::<Value>(text).unwrap()["event"].clone(),
        OutFrame::PreSignedEvent { event_json, .. } => serde_json::from_str(&event_json).unwrap(),
    };
    let created = frame_event(frames.recv().await.unwrap());
    let concealed = json!({"id":"first-sent","kind":"image","contentType":"image/avif","name":"Replaced file","size":0,"unavailable":true});
    assert_eq!(created["message"]["content"]["attachments"][0], concealed);
    assert_eq!(
        created["message"]["forward"]["message"]["content"]["attachments"][0],
        concealed
    );
    let edited = frame_event(frames.recv().await.unwrap());
    assert!(
        edited["message"]["content"]["attachments"][0]["url"]
            .as_str()
            .unwrap()
            .contains("/assets/render?")
    );
    assert_eq!(
        frame_event(frames.recv().await.unwrap()),
        json!({"type":"ready","cursor":"2"})
    );
}
