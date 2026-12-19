use super::*;
use crate::{Cloudflare, Config};
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use futures_util::StreamExt;
use tower::ServiceExt;

/// What a forward shows when its original can't be shared.
fn unavailable_forward() -> Value {
    json!({"message":null,"seq":"0"})
}

async fn request(
    app: &Router,
    method: &str,
    path: &str,
    user: &str,
    body: Value,
) -> (StatusCode, Value) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header("authorization", format!("Bearer {user}"))
                .header("x-caper-chat-token", user)
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[test]
fn shared_reply_never_grants_parent_or_sibling_access() {
    let original = json!({"id":"reply","clientMessageId":"retry","threadRootId":"private-root","broadcast":true,"thread":{"replyCount":20},"pin":{"author":"private"},"pinSeq":"8","forward":{"message":{"text":"private"}},"forwardSeq":"9","replyTo":{"id":"private-quote","text":"private"},"content":{"text":"shared"},"revision":4,"reactions":[{"emoji":"👀","authorIds":["alice"]}]});
    let shared = shared_message(original);
    assert_eq!(shared["content"]["text"], "shared");
    assert_eq!(shared["revision"], 4);
    assert_eq!(shared["reactions"][0]["emoji"], "👀");
    assert!(shared.get("threadRootId").is_none());
    assert!(shared.get("thread").is_none());
    assert!(shared.get("pin").is_none());
    assert!(shared.get("forward").is_none());
    assert!(shared.get("replyTo").is_none());
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL and Valkey on 6388 (or FORWARD_TEST_VALKEY_URL)"]
async fn live_forwards_are_destination_authorized_flattened_and_replayable(pool: PgPool) {
    assert!(matches!(
        reqwest::Url::parse(&std::env::var("DATABASE_URL").unwrap())
            .unwrap()
            .host_str(),
        Some("127.0.0.1" | "localhost")
    ));
    let mut users = Vec::new();
    for name in ["alice", "bob", "carol", "dave"] {
        let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name,avatar_id) VALUES($1,$1,$1,31) RETURNING id")
            .bind(name).fetch_one(&pool).await.unwrap();
        let hash = Sha256::digest(name.as_bytes()).to_vec();
        sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
            .bind(&hash).bind(user).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,user_id,account_session_hash,name) VALUES($1,$2,$3,$2,$1)")
            .bind(name).bind(hash).bind(user).execute(&pool).await.unwrap();
        users.push(user);
    }
    let mut channels = Vec::new();
    for (name, members) in [
        ("source", vec![users[0], users[1]]),
        ("destination", vec![users[0], users[2]]),
    ] {
        let space: i64 = sqlx::query_scalar(
            "INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,$1,$2) RETURNING id",
        )
        .bind(name)
        .bind(users[0])
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO public.space_members(space_id,user_id) SELECT $1,unnest($2::bigint[])",
        )
        .bind(space)
        .bind(&members)
        .execute(&pool)
        .await
        .unwrap();
        let id: i64=sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name,private) VALUES($1,$2,$1,true) RETURNING id")
            .bind(name).bind(space).fetch_one(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO public.channel_members(channel_id,user_id) SELECT $1,unnest($2::bigint[])",
        )
        .bind(id)
        .bind(&members)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO public.channel_joins(channel_id,user_id) SELECT $1,unnest($2::bigint[])",
        )
        .bind(id)
        .bind(members)
        .execute(&pool)
        .await
        .unwrap();
        channels.push(id);
    }
    let original = persist(
        &pool,
        "source",
        "alice",
        Uuid::new_v4(),
        "The live original",
    )
    .await
    .unwrap();
    let unrelated = persist(
        &pool,
        "source",
        "bob",
        Uuid::new_v4(),
        "Unrelated private history",
    )
    .await
    .unwrap();
    let first_reply = persist_message(
        &pool,
        "source",
        "bob",
        Uuid::new_v4(),
        "First reply",
        original["id"].as_str(),
        false,
    )
    .await
    .unwrap();
    let mut config = Config::test(false);
    config.auth_fixture = false;
    let mut state =
        AppState::with_database(config, Arc::new(Cloudflare::new()), Some(pool.clone()));
    let broker_url = std::env::var("FORWARD_TEST_VALKEY_URL")
        .unwrap_or_else(|_| "redis://127.0.0.1:6388".into());
    assert!(matches!(
        reqwest::Url::parse(&broker_url).unwrap().host_str(),
        Some("127.0.0.1" | "localhost")
    ));
    state.chat = Some(Chat::new(
        pool.clone(),
        redis::Client::open(broker_url).unwrap(),
    ));
    let chat = state.chat.clone().unwrap();
    let app = crate::app(state);
    let key = Uuid::new_v4();
    let input = json!({"sourceChannelId":"source","sourceMessageId":original["id"],"clientMessageId":key,"text":"Watch this conversation"});
    let (status, forward) = request(
        &app,
        "POST",
        "/api/chat/channels/destination/forwards",
        "alice",
        input.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{forward}");
    assert_eq!(
        forward["forward"]["message"]["content"]["text"],
        "The live original"
    );
    assert_eq!(forward["forward"]["message"]["thread"]["replyCount"], 1);
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/chat/channels/destination/forwards",
            "alice",
            input.clone()
        )
        .await
        .1["id"],
        forward["id"]
    );
    let mut changed = input.clone();
    changed["text"] = json!("different");
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/chat/channels/destination/forwards",
            "alice",
            changed
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let path = format!(
        "/api/chat/channels/destination/forwards/{}/thread",
        forward["id"].as_str().unwrap()
    );
    assert_eq!(
        request(
            &app,
            "PUT",
            &format!(
                "/api/chat/channels/destination/messages/{}",
                forward["id"].as_str().unwrap()
            ),
            "alice",
            json!({"text":"Cannot edit even my own wrapper note", "expectedRevision":1})
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let (status, view) = request(&app, "GET", &path, "carol", Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(
        view["source"],
        Value::Null,
        "An excerpt does not grant navigation into its source"
    );
    assert_eq!(view["messages"].as_array().unwrap().len(), 1);
    assert_eq!(view["messages"][0]["content"]["text"], "First reply");
    assert!(!view.to_string().contains("Unrelated private history"));
    let accessible = request(&app, "GET", &path, "alice", Value::Null).await.1;
    assert_eq!(accessible["source"]["spaceId"], "source");
    assert_eq!(accessible["source"]["message"]["id"], original["id"]);
    assert_eq!(
        request(
            &app,
            "GET",
            "/api/chat/channels/source/messages",
            "carol",
            Value::Null
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(&app, "GET", &path, "dave", Value::Null).await.0,
        StatusCode::NOT_FOUND
    );
    let guessed = format!(
        "/api/chat/channels/destination/forwards/{}/thread",
        unrelated["id"].as_str().unwrap()
    );
    assert_eq!(
        request(&app, "GET", &guessed, "carol", Value::Null).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/chat/channels/destination/forwards",
            "carol",
            input.clone()
        )
        .await
        .0,
        StatusCode::NOT_FOUND,
        "knowing a source ID is not permission to forward it"
    );
    let (status, dm) = request(
        &app,
        "POST",
        "/api/dms",
        "carol",
        json!({"username":"dave"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{dm}");
    let dm_id = dm["id"].as_str().unwrap();
    let (status,again)=request(&app,"POST",&format!("/api/chat/channels/{dm_id}/forwards"),"carol",json!({"sourceChannelId":"destination","sourceMessageId":forward["id"],"clientMessageId":Uuid::new_v4()})).await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["forward"]["message"]["id"], original["id"]);
    assert!(again["forward"]["message"].get("forward").is_none());
    let dm_path = format!(
        "/api/chat/channels/{dm_id}/forwards/{}/thread",
        again["id"].as_str().unwrap()
    );
    assert_eq!(
        request(&app, "GET", &dm_path, "dave", Value::Null).await.0,
        StatusCode::OK
    );
    assert_eq!(
        request(
            &app,
            "PUT",
            &format!(
                "/api/chat/channels/source/messages/{}/reactions",
                original["id"].as_str().unwrap()
            ),
            "dave",
            json!({"emoji":"👀","active":true})
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let reaction = persist_reaction(
        &pool,
        "source",
        original["id"].as_str().unwrap(),
        "bob",
        "👀",
        true,
    )
    .await
    .unwrap();
    let reaction_seq = reaction["seq"].as_str().unwrap().parse().unwrap();
    let event = reaction;
    let mut tx = pool.begin().await.unwrap();
    project_events(
        &mut tx,
        &[(channels[0], reaction_seq, event.clone(), None, None)],
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let history = history_page(&pool, "destination", None, Some(users[2]))
        .await
        .unwrap();
    assert_eq!(
        history["messages"][0]["forward"]["message"]["reactions"][0]["emoji"],
        "👀"
    );
    assert_eq!(
        history["messages"][0]["seq"], "1",
        "source updates do not move the destination message"
    );
    assert_eq!(
        history["messages"][0]["content"]["text"],
        "Watch this conversation"
    );
    let update: Value = sqlx::query_scalar(
        "SELECT payload FROM public.channel_events WHERE channel_id=$1 ORDER BY seq DESC LIMIT 1",
    )
    .bind(channels[1])
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(update["type"], "message.forward");
    assert_eq!(update["seq"], "2");
    assert_eq!(update["message"]["forwardSeq"], "2");
    assert_eq!(
        update["message"]["forward"]["message"]["id"],
        original["id"]
    );
    // Replayed outbox work emits no duplicate destination revision.
    let mut tx = pool.begin().await.unwrap();
    project_events(&mut tx, &[(channels[0], reaction_seq, event, None, None)])
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        history_page(&pool, "destination", None, Some(users[2]))
            .await
            .unwrap()["cursor"],
        "2"
    );
    // The real author-edit handler persists history and projects its outbox.
    let edit_path = format!(
        "/api/chat/channels/source/messages/{}",
        original["id"].as_str().unwrap()
    );
    let (status, edited) = request(
        &app,
        "PUT",
        &edit_path,
        "alice",
        json!({"text":"Edited live original", "expectedRevision":1}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(edited["revision"], 2);
    assert_eq!(edited["seq"], original["seq"]);
    assert_eq!(edited["thread"], forward["forward"]["message"]["thread"]);
    assert_eq!(
        request(
            &app,
            "GET",
            &format!("{edit_path}/versions"),
            "carol",
            Value::Null
        )
        .await
        .0,
        StatusCode::NOT_FOUND,
        "sharing current content does not grant source history"
    );
    let versions = request(
        &app,
        "GET",
        &format!("{edit_path}/versions"),
        "alice",
        Value::Null,
    )
    .await
    .1;
    assert_eq!(
        versions["versions"][0]["content"]["text"],
        "Edited live original"
    );
    assert_eq!(
        versions["versions"][1]["content"]["text"],
        "The live original"
    );
    while publish_pending(&chat).await.unwrap() {}
    assert_eq!(
        history_page(&pool, "destination", None, Some(users[2]))
            .await
            .unwrap()["messages"][0]["forward"]["message"]["content"]["text"],
        "Edited live original"
    );
    // Existing and future reply pagination is selected by root, not channel.
    for index in 0i64..53 {
        persist_message(
            &pool,
            "source",
            if index % 2 == 0 { "alice" } else { "bob" },
            Uuid::new_v4(),
            &format!("reply {index}"),
            original["id"].as_str(),
            false,
        )
        .await
        .unwrap();
    }
    let page = request(&app, "GET", &path, "carol", Value::Null).await.1;
    assert_eq!(page["messages"].as_array().unwrap().len(), 50);
    assert_eq!(page["messages"][0]["content"]["text"], "reply 3");
    assert_eq!(page["messages"][49]["content"]["text"], "reply 52");
    assert_eq!(page["hasMore"], true);
    let earlier = request(
        &app,
        "GET",
        &format!(
            "{path}?before={}",
            page["messages"][0]["seq"].as_str().unwrap()
        ),
        "carol",
        Value::Null,
    )
    .await
    .1;
    assert_eq!(earlier["messages"].as_array().unwrap().len(), 4);
    assert_eq!(earlier["messages"][0]["content"]["text"], "First reply");
    assert_eq!(earlier["hasMore"], false);
    let root_summary = page["root"]["thread"].clone();
    let (status, edited_reply) = request(
        &app,
        "PUT",
        &format!(
            "/api/chat/channels/source/messages/{}",
            first_reply["id"].as_str().unwrap()
        ),
        "bob",
        json!({"text":"Edited first reply", "expectedRevision":1}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited_reply}");
    assert_eq!(edited_reply["seq"], first_reply["seq"]);
    let earlier = request(
        &app,
        "GET",
        &format!(
            "{path}?before={}",
            page["messages"][0]["seq"].as_str().unwrap()
        ),
        "carol",
        Value::Null,
    )
    .await
    .1;
    assert_eq!(
        earlier["messages"][0]["content"]["text"],
        "Edited first reply"
    );
    assert_eq!(
        earlier["root"]["thread"], root_summary,
        "content edits do not alter reply count/revision"
    );
    // Exercise the real publisher and Valkey fanout, not just the projection.
    while publish_pending(&chat).await.unwrap() {}
    let mut subscriber = chat.broker.get_async_pubsub().await.unwrap();
    subscriber
        .subscribe(format!("{TOPIC}:destination"))
        .await
        .unwrap();
    persist_reaction(
        &pool,
        "source",
        original["id"].as_str().unwrap(),
        "bob",
        "🎉",
        true,
    )
    .await
    .unwrap();
    // A broker outage after projection commits leaves the source event pending
    // (projection holds no locks across the broker call); the retry re-projects
    // as a no-op, so the destination gets exactly one update.
    // Forward events written for this reaction, and whether the reaction
    // itself is still waiting to be published.
    let state = || {
        sqlx::query_as::<_, (i64, i64)>(
            "SELECT count(*) FILTER (WHERE payload->>'type'='message.forward'),
                    count(*) FILTER (WHERE payload->>'type'='message.reactions' AND published_at IS NULL)
             FROM public.channel_events",
        )
        .fetch_one(&pool)
    };
    let (forwards, _) = state().await.unwrap();
    let down = Chat::new(
        pool.clone(),
        redis::Client::open("redis://127.0.0.1:1").unwrap(),
    );
    assert!(publish_pending(&down).await.is_err());
    let (projected_forwards, pending) = state().await.unwrap();
    assert!(
        projected_forwards > forwards,
        "projection commits before publishing"
    );
    assert_eq!(pending, 1, "the source event stays pending");
    while publish_pending(&chat).await.unwrap() {}
    assert_eq!(
        state().await.unwrap(),
        (projected_forwards, 0),
        "the retry publishes without projecting again"
    );
    let mut stream = subscriber.on_message();
    let published = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .unwrap()
        .unwrap();
    let projected: Value =
        serde_json::from_str(&published.get_payload::<String>().unwrap()).unwrap();
    assert_eq!(projected["type"], "message.forward");
    assert_eq!(projected["channelId"], "destination");
    assert_eq!(
        projected["message"]["forward"]["message"]["content"]["text"],
        "Edited live original"
    );
    assert_eq!(
        projected["message"]["forward"]["message"]["thread"]["replyCount"],
        54
    );
    assert!(
        projected["message"]["forward"]["message"]["reactions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reaction| reaction["emoji"] == "🎉")
    );
    assert_eq!(projected["message"]["seq"], "1");
    assert!(
        !publish_pending(&chat).await.unwrap(),
        "drained replay creates no duplicate events"
    );
    let destination_reply = persist_message(
        &pool,
        "destination",
        "carol",
        Uuid::new_v4(),
        "Destination-only reply",
        forward["id"].as_str(),
        false,
    )
    .await
    .unwrap();
    assert_eq!(destination_reply["threadRootId"], forward["id"]);
    let local_path = format!(
        "/api/chat/channels/destination/messages/{}/thread",
        forward["id"].as_str().unwrap()
    );
    let local_thread = request(&app, "GET", &local_path, "carol", Value::Null)
        .await
        .1;
    assert_eq!(local_thread["messages"].as_array().unwrap().len(), 1);
    assert_eq!(
        local_thread["messages"][0]["content"]["text"],
        "Destination-only reply"
    );
    assert_eq!(local_thread["root"]["thread"]["replyCount"], 1);
    assert_eq!(
        request(&app, "GET", &path, "carol", Value::Null).await.1["root"]["thread"]["replyCount"],
        54
    );
    // Deleting a wrapper revokes its scoped grant, not the independent DM
    // forward. Subsequent source changes must never restore that grant.
    let deleted = request(
        &app,
        "DELETE",
        &format!(
            "/api/chat/channels/destination/messages/{}",
            forward["id"].as_str().unwrap()
        ),
        "alice",
        Value::Null,
    )
    .await;
    assert_eq!(deleted.0, StatusCode::OK);
    let unavailable = json!({"message":null,"seq":"0"});
    assert_eq!(deleted.1["forward"], unavailable);
    assert_eq!(deleted.1["forwardSeq"], deleted.1["editSeq"]);
    let retry = request(
        &app,
        "POST",
        "/api/chat/channels/destination/forwards",
        "alice",
        input.clone(),
    )
    .await;
    assert_eq!(retry.0, StatusCode::OK);
    assert_eq!(retry.1["forward"], unavailable);
    assert_eq!(
        request(&app, "GET", &path, "carol", Value::Null).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(request(&app, "POST", &format!("/api/chat/channels/{dm_id}/forwards"), "carol", json!({"sourceChannelId":"destination","sourceMessageId":forward["id"],"clientMessageId":Uuid::new_v4()})).await.0, StatusCode::NOT_FOUND);
    persist_reaction(
        &pool,
        "source",
        original["id"].as_str().unwrap(),
        "bob",
        "🔥",
        true,
    )
    .await
    .unwrap();
    while publish_pending(&chat).await.unwrap() {}
    let history = history_page(&pool, "destination", None, Some(users[2]))
        .await
        .unwrap();
    let tombstone = history["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == forward["id"])
        .unwrap();
    assert_eq!(tombstone["forward"], unavailable);
    assert_eq!(tombstone["forwardSeq"], deleted.1["forwardSeq"]);
    let replay: Vec<Value> = sqlx::query_scalar("SELECT payload FROM public.channel_events WHERE channel_id=$1 AND payload->'message'->>'id'=$2")
        .bind(channels[1]).bind(forward["id"].as_str()).fetch_all(&pool).await.unwrap();
    assert!(!replay.is_empty());
    for event in replay {
        assert_eq!(event["message"]["forward"], unavailable);
        if event["type"] == "message.forward" {
            // Redaction must preserve each projection event's wire revision.
            assert_eq!(event["message"]["forwardSeq"], event["seq"]);
        }
    }
    let control = request(&app, "GET", &dm_path, "dave", Value::Null).await;
    assert_eq!(control.0, StatusCode::OK);
    assert_eq!(control.1["root"]["id"], original["id"]);
    // Legacy deleted wrappers can still contain a stored source snapshot.
    sqlx::query(
        "UPDATE public.messages SET payload=jsonb_set(payload,'{forward}',$2) WHERE external_id=$1",
    )
    .bind(forward["id"].as_str())
    .bind(&forward["forward"])
    .execute(&pool)
    .await
    .unwrap();
    let legacy = request(
        &app,
        "GET",
        &format!(
            "/api/chat/channels/destination/messages/{}",
            forward["id"].as_str().unwrap()
        ),
        "carol",
        Value::Null,
    )
    .await;
    assert_eq!(legacy.0, StatusCode::OK);
    assert_eq!(legacy.1["forward"], unavailable);
    // Removing destination membership revokes scoped reads, not just browsing.
    sqlx::query("UPDATE public.space_members SET deleted_at=now() WHERE user_id=$1")
        .bind(users[2])
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        request(&app, "GET", &path, "carol", Value::Null).await.0,
        StatusCode::NOT_FOUND
    );
    // The independent DM forward remains usable, even after the intermediate
    // conversation becomes inaccessible to the person who re-forwarded it.
    assert_eq!(
        request(&app, "GET", &dm_path, "dave", Value::Null).await.0,
        StatusCode::OK
    );
    // One account's forwards of an original are bounded; retries still resolve.
    let original_id: i64 =
        sqlx::query_scalar("SELECT id FROM public.messages WHERE external_id=$1")
            .bind(original["id"].as_str())
            .fetch_one(&pool)
            .await
            .unwrap();
    let (alice_session, alice_user): (i64, Option<i64>) =
        sqlx::query_as("SELECT id, user_id FROM public.chat_sessions WHERE external_id='alice'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let existing: i64 = sqlx::query_scalar(
        // Deleted forwards give their place back.
        "SELECT count(*) FROM public.messages WHERE forward_source_id=$1 AND session_id=$2 AND deleted_at IS NULL",
    )
    .bind(original_id)
    .bind(alice_session)
    .fetch_one(&pool)
    .await
    .unwrap();
    for n in existing..10 {
        sqlx::query("INSERT INTO public.messages(external_id,channel_id,session_id,user_id,client_message_id,request_hash,channel_seq,payload,forward_source_id) VALUES($1,$2,$3,$4,$5,$6,$7,'{}'::jsonb,$8)")
            .bind(format!("capped-{n}")).bind(channels[1]).bind(alice_session).bind(alice_user).bind(Uuid::new_v4())
            .bind(b"hash".as_slice()).bind(10_000 + n).bind(original_id).execute(&pool).await.unwrap();
    }
    let mut another = input.clone();
    another["clientMessageId"] = json!(Uuid::new_v4());
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/chat/channels/destination/forwards",
            "alice",
            another
        )
        .await,
        (
            StatusCode::CONFLICT,
            json!({"error":"this message can't be forwarded again"})
        )
    );
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/chat/channels/destination/forwards",
            "alice",
            input.clone()
        )
        .await
        .1["id"],
        forward["id"]
    );
    // Single-message reads hydrate like history, so a deleted source's stored
    // snapshot is never served.
    let single = format!(
        "/api/chat/channels/destination/messages/{}",
        forward["id"].as_str().unwrap()
    );
    let (status, wrapper) = request(&app, "GET", &single, "alice", Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{wrapper}");
    assert_eq!(wrapper["forward"], json!({"message":null,"seq":"0"}));
    // A shared reply still hides its parent, but source members can navigate
    // to that exact reply in its real thread. Losing access clears this grant.
    let (status, reply_forward) = request(&app, "POST", "/api/chat/channels/destination/forwards", "alice",
        json!({"sourceChannelId":"source","sourceMessageId":first_reply["id"],"clientMessageId":Uuid::new_v4()})).await;
    assert_eq!(status, StatusCode::OK, "{reply_forward}");
    let reply_path = format!(
        "/api/chat/channels/destination/forwards/{}/thread",
        reply_forward["id"].as_str().unwrap()
    );
    let view = request(&app, "GET", &reply_path, "alice", Value::Null)
        .await
        .1;
    assert_eq!(view["root"]["threadRootId"], Value::Null);
    assert_eq!(view["source"]["message"]["id"], first_reply["id"]);
    assert_eq!(view["source"]["message"]["threadRootId"], original["id"]);
    sqlx::query("UPDATE public.space_members SET deleted_at=now() WHERE user_id=$1 AND space_id=(SELECT space_id FROM public.channels WHERE external_id='source')")
        .bind(users[0]).execute(&pool).await.unwrap();
    let (status, revoked) = request(&app, "GET", &reply_path, "alice", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(revoked["source"], Value::Null);
    assert_eq!(revoked["root"]["id"], first_reply["id"]);
    assert_eq!(revoked["root"]["threadRootId"], Value::Null);
    sqlx::query("UPDATE public.channels SET deleted_at=now() WHERE external_id='source'")
        .execute(&pool)
        .await
        .unwrap();
    let (status, wrapper) = request(&app, "GET", &single, "alice", Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{wrapper}");
    assert_eq!(wrapper["forward"], json!({"message":null,"seq":"0"}));
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL"]
async fn batched_hydration_and_projection_preserve_sources_and_unavailability(pool: PgPool) {
    let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,display_name,avatar_id) VALUES('author','Current name',31) RETURNING id")
        .fetch_one(&pool).await.unwrap();
    let session: i64 = sqlx::query_scalar("INSERT INTO public.chat_sessions(external_id,token_hash,user_id,name) VALUES('session',$1,$2,'Old name') RETURNING id")
        .bind(b"fixture-hash".as_slice()).bind(user).fetch_one(&pool).await.unwrap();
    let mut spaces = Vec::new();
    for name in ["live-space", "gone-space"] {
        spaces.push(
            sqlx::query_scalar::<_, i64>(
                "INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,$1,$2) RETURNING id",
            )
            .bind(name)
            .bind(user)
            .fetch_one(&pool)
            .await
            .unwrap(),
        );
    }
    let mut channels = Vec::new();
    let mut sources = Vec::new();
    for (index, space) in [
        Some(spaces[0]),
        Some(spaces[0]),
        Some(spaces[1]),
        None,
        Some(spaces[0]),
    ]
    .into_iter()
    .enumerate()
    {
        // The first source channel is public, so forwards of it name it.
        let channel: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name,last_seq,private) VALUES($1,$2,$1,$3,$4) RETURNING id")
            .bind(format!("channel-{index}")).bind(space).bind(40 + index as i64).bind(index != 0).fetch_one(&pool).await.unwrap();
        channels.push(channel);
        let payload = json!({"id":format!("source-{index}"),"author":{"id":"author","name":"Old name","avatarId":0},
            "content":{"version":1,"type":"text","text":format!("Current source {index}")},
            "threadRootId":"private-root","thread":{"replyCount":9},"pin":{"author":"private"},"pinSeq":"8"});
        sources.push(sqlx::query_scalar::<_, i64>("INSERT INTO public.messages(external_id,channel_id,session_id,user_id,client_message_id,request_hash,channel_seq,payload) VALUES($1,$2,$3,$4,$5,$6,1,$7) RETURNING id")
            .bind(format!("source-{index}")).bind(channel).bind(session).bind(user).bind(Uuid::new_v4()).bind(b"hash".as_slice()).bind(payload).fetch_one(&pool).await.unwrap());
    }
    let destination: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name,last_seq) VALUES('destination',$1,'destination',149) RETURNING id")
        .bind(spaces[0]).fetch_one(&pool).await.unwrap();
    let plain = json!({"id":"plain","content":{"text":"Ordinary message"}});
    let mut page = vec![plain.clone()];
    for index in 0..50 {
        let message = json!({"id":format!("forward-{index}"),"seq":(100 + index).to_string(),
            "content":{"text":format!("Note {index}")},"forwardSeq":"7",
            "forward":{"message":{"content":{"text":"Stale source"}},"seq":"1"}});
        sqlx::query("INSERT INTO public.messages(external_id,channel_id,session_id,user_id,client_message_id,request_hash,channel_seq,payload,forward_source_id) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)")
            .bind(message["id"].as_str()).bind(destination).bind(session).bind(user).bind(Uuid::new_v4()).bind(b"hash".as_slice())
            .bind(100 + index as i64).bind(&message).bind(sources[index % sources.len()]).execute(&pool).await.unwrap();
        page.push(message);
    }
    sqlx::query("UPDATE public.channels SET deleted_at=now() WHERE id=$1")
        .bind(channels[1])
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE public.spaces SET deleted_at=now() WHERE id=$1")
        .bind(spaces[1])
        .execute(&pool)
        .await
        .unwrap();
    // The same source can occur many times; caller order need not match SQL order.
    page.reverse();
    page.push(page[0].clone());
    let original = page.clone();
    let mut tx = pool.begin().await.unwrap();
    hydrate(&mut tx, &mut page).await.unwrap();
    for (message, before) in page.iter().zip(original) {
        assert_eq!(message["id"], before["id"]);
        assert_eq!(message["content"], before["content"]);
        assert_eq!(message["seq"], before["seq"]);
        assert_eq!(message["forwardSeq"], before["forwardSeq"]);
    }
    let events: Vec<_> = channels
        .iter()
        .enumerate()
        .map(|(index, channel)| {
            (
                *channel,
                40 + index as i64,
                json!({"type":"message.edited","message":{"id":format!("source-{index}")}}),
                None,
                None,
            )
        })
        .collect();
    project_events(&mut tx, &events).await.unwrap();
    tx.commit().await.unwrap();
    // Retrying a committed projection must not produce more destination events.
    let mut tx = pool.begin().await.unwrap();
    project_events(&mut tx, &events).await.unwrap();
    let projected: Vec<Value> = sqlx::query_scalar(
        "SELECT payload FROM public.channel_events WHERE channel_id=$1 ORDER BY seq",
    )
    .bind(destination)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert_eq!(projected.len(), 50);
    for (index, event) in projected.iter().enumerate() {
        assert_eq!(event["type"], "message.forward");
        assert_eq!(event["channelId"], "destination");
        assert_eq!(event["seq"], (150 + index).to_string());
        assert_eq!(event["message"]["forwardSeq"], event["seq"]);
        assert_eq!(event["message"]["id"], format!("forward-{index}"));
        assert_eq!(event["message"]["seq"], (100 + index).to_string());
        assert_eq!(event["message"]["content"]["text"], format!("Note {index}"));
        let stored: Value =
            sqlx::query_scalar("SELECT payload FROM public.messages WHERE external_id=$1")
                .bind(format!("forward-{index}"))
                .fetch_one(&mut *tx)
                .await
                .unwrap();
        assert_eq!(stored, event["message"]);
    }
    // Verify both read hydration and durable projection against the seeded
    // values, not against one another: both must clear unavailable originals.
    for message in page
        .iter()
        .chain(projected.iter().map(|event| &event["message"]))
    {
        if message["id"] == "plain" {
            assert_eq!(message, &plain);
            continue;
        }
        let index: usize = message["id"]
            .as_str()
            .unwrap()
            .trim_start_matches("forward-")
            .parse()
            .unwrap();
        let source = index % 5;
        if source == 1 || source == 2 {
            assert_eq!(message["forward"], json!({"message":null,"seq":"0"}));
        } else {
            assert_eq!(message["forward"]["seq"], (40 + source).to_string());
            // A private channel's or DM's name never reaches the forward.
            let origin = match source {
                0 => json!({"kind":"channel","name":"channel-0"}),
                3 => json!({"kind":"direct"}),
                _ => json!({"kind":"private"}),
            };
            assert_eq!(message["forward"]["origin"], origin);
            let shared = &message["forward"]["message"];
            assert_eq!(shared["id"], format!("source-{source}"));
            assert_eq!(
                shared["content"]["text"],
                format!("Current source {source}")
            );
            assert_eq!(shared["author"]["name"], "Current name");
            assert_eq!(shared["author"]["avatarId"], 31);
            for private in ["threadRootId", "thread", "pin", "pinSeq"] {
                assert!(shared.get(private).is_none(), "leaked {private}");
            }
        }
    }
    // Neither an empty page nor an ordinary message needs a forward query.
    hydrate(&mut tx, &mut []).await.unwrap();
    let mut ordinary = vec![plain.clone()];
    hydrate(&mut tx, &mut ordinary).await.unwrap();
    assert_eq!(ordinary, vec![plain]);
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL"]
async fn deleting_a_forward_revokes_its_original_and_frees_its_slot(pool: PgPool) {
    let mut users = Vec::new();
    for name in ["owner", "sharer"] {
        let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name,avatar_id) VALUES($1,$1,$1,31) RETURNING id")
            .bind(name).fetch_one(&pool).await.unwrap();
        let hash = Sha256::digest(name.as_bytes()).to_vec();
        sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
            .bind(&hash).bind(user).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,user_id,account_session_hash,name) VALUES($1,$2,$3,$2,$1)")
            .bind(name).bind(hash).bind(user).execute(&pool).await.unwrap();
        users.push(user);
    }
    let space: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES('revoke-space','Revoke',$1) RETURNING id")
        .bind(users[0]).fetch_one(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO public.space_members(space_id,user_id) SELECT $1,unnest($2::bigint[])",
    )
    .bind(space)
    .bind(&users)
    .execute(&pool)
    .await
    .unwrap();
    let mut channels = Vec::new();
    for name in ["origin", "shared"] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,$1) RETURNING id",
        )
        .bind(name)
        .bind(space)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO public.channel_joins(channel_id,user_id) SELECT $1,unnest($2::bigint[])",
        )
        .bind(id)
        .bind(&users)
        .execute(&pool)
        .await
        .unwrap();
        channels.push(id);
    }
    let original = persist(&pool, "origin", "owner", Uuid::new_v4(), "Shared original")
        .await
        .unwrap();
    let original_id = original["id"].as_str().unwrap();
    let input = |key: Uuid| ForwardInput {
        source_channel_id: "origin".into(),
        source_message_id: original_id.into(),
        client_message_id: key,
        text: "Look".into(),
    };
    let key = Uuid::new_v4();
    let forward = persist_forward(&pool, None, "shared", "sharer", input(key))
        .await
        .unwrap();
    let forward_id = forward["id"].as_str().unwrap();
    assert_eq!(
        forward["forward"]["message"]["content"]["text"],
        "Shared original"
    );

    let deleted = deletion::persist_delete(&pool, "shared", forward_id, "sharer")
        .await
        .unwrap();
    assert!(deleted["deletedAt"].is_string());
    assert_eq!(deleted["forward"], unavailable_forward());
    // Neither stored events nor reads hand out the original any more, even
    // when a forward deleted earlier still stores its last snapshot.
    let events: Vec<Value> =
        sqlx::query_scalar("SELECT payload FROM public.channel_events WHERE channel_id=$1")
            .bind(channels[1])
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .all(|event| !event.to_string().contains("Shared original"))
    );
    sqlx::query(
        "UPDATE public.messages SET payload=jsonb_set(payload,'{forward}',$2) WHERE external_id=$1",
    )
    .bind(forward_id)
    .bind(&forward["forward"])
    .execute(&pool)
    .await
    .unwrap();
    let history = history_page(&pool, "shared", None, Some(users[0]))
        .await
        .unwrap();
    assert_eq!(history["messages"][0]["id"], forward_id);
    assert_eq!(history["messages"][0]["forward"], unavailable_forward());
    assert!(!history.to_string().contains("Shared original"));
    // A retry of the deleted forward gets its tombstone, not the original.
    let retried = persist_forward(&pool, None, "shared", "sharer", input(key))
        .await
        .unwrap();
    assert_eq!(retried["id"], forward_id);
    assert_eq!(retried["forward"], unavailable_forward());
    // The deleted forward grants neither its source thread nor re-forwarding.
    let mut config = Config::test(false);
    config.auth_fixture = false;
    let mut state =
        AppState::with_database(config, Arc::new(Cloudflare::new()), Some(pool.clone()));
    // Neither request publishes, so no broker is contacted.
    state.chat = Some(Chat::new(
        pool.clone(),
        redis::Client::open("redis://127.0.0.1:1").unwrap(),
    ));
    let app = crate::app(state);
    assert_eq!(
        request(
            &app,
            "GET",
            &format!("/api/chat/channels/shared/forwards/{forward_id}/thread"),
            "owner",
            Value::Null
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(&app, "POST", "/api/chat/channels/origin/forwards", "owner",
            json!({"sourceChannelId":"shared","sourceMessageId":forward_id,"clientMessageId":Uuid::new_v4()}))
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    // Changes to the original no longer project into the deleted forward.
    let reaction = persist_reaction(&pool, "origin", original_id, "owner", "👀", true)
        .await
        .unwrap();
    let head = || {
        sqlx::query_scalar::<_, i64>("SELECT last_seq FROM public.channels WHERE id=$1")
            .bind(channels[1])
            .fetch_one(&pool)
    };
    let before = head().await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    project_events(
        &mut tx,
        &[(
            channels[0],
            reaction["seq"].as_str().unwrap().parse().unwrap(),
            reaction,
            None,
            None,
        )],
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(head().await.unwrap(), before);
    // Deleted forwards don't hold one of the account's forward slots.
    let (sharer, sharer_user): (i64, Option<i64>) =
        sqlx::query_as("SELECT id, user_id FROM public.chat_sessions WHERE external_id='sharer'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let source: i64 = sqlx::query_scalar("SELECT id FROM public.messages WHERE external_id=$1")
        .bind(original_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    for n in 1..MAX_FORWARDS_PER_ACCOUNT {
        sqlx::query("INSERT INTO public.messages(external_id,channel_id,session_id,user_id,client_message_id,request_hash,channel_seq,payload,forward_source_id) VALUES($1,$2,$3,$4,$5,$6,$7,'{}'::jsonb,$8)")
            .bind(format!("slot-{n}")).bind(channels[1]).bind(sharer).bind(sharer_user).bind(Uuid::new_v4())
            .bind(b"hash".as_slice()).bind(10_000 + n).bind(source).execute(&pool).await.unwrap();
    }
    let last = persist_forward(&pool, None, "shared", "sharer", input(Uuid::new_v4()))
        .await
        .unwrap();
    assert_eq!(
        last["forward"]["message"]["content"]["text"],
        "Shared original"
    );
    let capped = persist_forward(&pool, None, "shared", "sharer", input(Uuid::new_v4()))
        .await
        .unwrap_err();
    assert_eq!(capped.status, StatusCode::CONFLICT);
}
