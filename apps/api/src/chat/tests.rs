use super::*;
use sqlx::{
    Connection, Executor,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{future::IntoFuture, str::FromStr};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tower::ServiceExt;

#[test]
fn text_limits_count_unicode_and_preserve_literal_text() {
    let text = " BO2 <script>alert(1)</script>\n\t🙂";
    assert_eq!(prepare_text(text).unwrap()["text"], text);
    // Trailing whitespace would draw blank lines under the message.
    assert_eq!(
        prepare_text("Testing thread reply\n \n\t").unwrap()["text"],
        "Testing thread reply"
    );
    // Persist source, never the current renderer's bold/italic runs. Future
    // block and inline Markdown must survive this same send/edit boundary.
    let markdown = "# Heading\n\n**bold** and _italic_ with `code`\n\n```rust\nlet text = \"**literal**\";\n```\n\n> quote\n- item";
    assert_eq!(
        prepare_text(&format!("{markdown}\n")).unwrap(),
        json!({"version": 1, "type": "text", "text": markdown})
    );
    assert!(prepare_text(&"🙂".repeat(4000)).is_ok());
    assert!(prepare_text(&"🙂".repeat(4001)).is_err());
    assert!(prepare_text(" \n\t").is_err());
    assert_eq!(
        prepare_text("first\r\nsecond\rthird").unwrap()["text"],
        "first\nsecond\nthird"
    );
    let err = prepare_text("a\0b").unwrap_err();
    assert_eq!(err.message, "message contains an unsupported character");
}

#[test]
fn reactions_accept_one_standard_emoji_and_canonicalize_qualification() {
    assert_eq!(normalized_emoji("🚀").unwrap(), "🚀");
    assert_eq!(normalized_emoji("🐿").unwrap(), "🐿️");
    assert_eq!(normalized_emoji("👩‍💻").unwrap(), "👩‍💻");
    assert_eq!(normalized_emoji("👍🏽").unwrap(), "👍🏽");
    assert_eq!(normalized_emoji("🫨").unwrap(), "🫨");
    for invalid in ["", "hello", "🚀🚀", ":rocket:", "A️", "🫩"] {
        assert!(normalized_emoji(invalid).is_err(), "accepted {invalid:?}");
    }
}

#[test]
fn cursors_do_not_round_at_javascript_integer_limit() {
    assert_eq!(cursor("9007199254740993").unwrap(), 9_007_199_254_740_993);
    assert!(cursor("-1").is_err());
    assert!(cursor("9223372036854775808").is_err());
    assert!(cursor("1.5").is_err());
}

#[test]
fn external_ids_match_existing_alphabet_and_lengths() {
    for length in [12, 15] {
        let id = random_id(length);
        assert_eq!(id.len(), length);
        assert!(id.bytes().all(|v| v.is_ascii_alphanumeric()));
    }
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL"]
async fn threads_isolate_replies_and_broadcast_once_with_transactional_summaries(pool: PgPool) {
    let mut users = Vec::new();
    for name in ["alice", "bob", "preview", "outsider"] {
        let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name,avatar_id) VALUES($1,$1,$1,$2) RETURNING id")
            .bind(name).bind(31 + users.len() as i16).fetch_one(&pool).await.unwrap();
        let hash = Sha256::digest(name.as_bytes()).to_vec();
        sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
            .bind(&hash).bind(user).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,name,user_id,account_session_hash) VALUES($1,$2,$1,$3,$2)")
            .bind(name).bind(hash).bind(user).execute(&pool).await.unwrap();
        users.push(user);
    }
    let space: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES('thread-space','Threads',$1) RETURNING id")
        .bind(users[0]).fetch_one(&pool).await.unwrap();
    for user in &users[..3] {
        sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
            .bind(space)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
    }
    for channel in ["thread-channel", "other-channel"] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,$1) RETURNING id",
        )
        .bind(channel)
        .bind(space)
        .fetch_one(&pool)
        .await
        .unwrap();
        for user in &users[..2] {
            sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) VALUES($1,$2)")
                .bind(id)
                .bind(user)
                .execute(&pool)
                .await
                .unwrap();
        }
    }
    let channel = "thread-channel";
    let root = persist(&pool, channel, "alice", Uuid::new_v4(), "parent")
        .await
        .unwrap();
    let root = root["id"].as_str().unwrap();
    let other = persist(&pool, channel, "alice", Uuid::new_v4(), "different parent")
        .await
        .unwrap();
    let other = other["id"].as_str().unwrap();
    let empty = conversation_page(&pool, channel, None, Some(users[2]), Some(root))
        .await
        .unwrap();
    assert_eq!(empty["messages"], json!([]));
    assert_eq!(empty["root"]["id"], root);

    let key = Uuid::new_v4();
    let (one, retry) = tokio::join!(
        persist_message(&pool, channel, "bob", key, "thread only", Some(root), false),
        persist_message(&pool, channel, "bob", key, "thread only", Some(root), false)
    );
    let one = one.unwrap();
    assert_eq!(one, retry.unwrap());
    assert_eq!(one["seq"], "3");
    assert_eq!(one["threadRootId"], root);
    assert_eq!(one["thread"]["replyCount"], 1);
    let two = persist_message(
        &pool,
        channel,
        "alice",
        Uuid::new_v4(),
        "also in channel",
        Some(root),
        true,
    )
    .await
    .unwrap();
    let three = persist_message(
        &pool,
        channel,
        "bob",
        Uuid::new_v4(),
        "another thread",
        Some(other),
        false,
    )
    .await
    .unwrap();
    assert_eq!(three["thread"]["replyCount"], 1);
    let history = history_page(&pool, channel, None, Some(users[2]))
        .await
        .unwrap();
    assert_eq!(
        history["cursor"], "5",
        "thread-only events still advance the shared replay head"
    );
    let ids: Vec<&str> = history["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|message| message["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [root, other, two["id"].as_str().unwrap()]);
    assert_eq!(history["messages"][0]["thread"]["replyCount"], 2);
    assert_eq!(history["messages"][0]["thread"]["seq"], "4");
    assert_eq!(
        history["messages"][0]["thread"]["participants"],
        json!([
            {"id":"bob","name":"bob","isGuest":false,"avatarId":32},
            {"id":"alice","name":"alice","isGuest":false,"avatarId":31}
        ])
    );
    let thread = conversation_page(&pool, channel, None, Some(users[2]), Some(root))
        .await
        .unwrap();
    assert_eq!(thread["messages"], json!([one, two]));
    assert_eq!(thread["root"], history["messages"][0]);
    assert_eq!(thread["hasMore"], false);
    let before = conversation_page(&pool, channel, Some(4), Some(users[0]), Some(root))
        .await
        .unwrap();
    assert_eq!(before["messages"], json!([one]));
    let reaction = persist_reaction(
        &pool,
        channel,
        one["id"].as_str().unwrap(),
        "alice",
        "👍",
        true,
    )
    .await
    .unwrap();
    let reacted = conversation_page(&pool, channel, None, Some(users[0]), Some(root))
        .await
        .unwrap();
    assert_eq!(reacted["messages"][0]["reactions"], reaction["reactions"]);

    for (target, broadcast, text) in [
        (root, true, "thread only"),
        (other, false, "thread only"),
        (root, false, "changed"),
    ] {
        assert_eq!(
            persist_message(&pool, channel, "bob", key, text, Some(target), broadcast)
                .await
                .unwrap_err()
                .status,
            StatusCode::CONFLICT
        );
    }
    assert_eq!(
        persist(&pool, channel, "bob", key, "thread only")
            .await
            .unwrap_err()
            .status,
        StatusCode::CONFLICT
    );
    for (channel, target) in [
        (channel, one["id"].as_str().unwrap()),
        (channel, "absent"),
        ("other-channel", root),
    ] {
        assert_eq!(
            persist_message(
                &pool,
                channel,
                "alice",
                Uuid::new_v4(),
                "invalid",
                Some(target),
                false
            )
            .await
            .unwrap_err()
            .status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            conversation_page(&pool, channel, None, Some(users[0]), Some(target))
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
    }
    for reader in [None, Some(users[3])] {
        assert_eq!(
            conversation_page(&pool, channel, None, reader, Some(root))
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
    }
    for sender in ["preview", "outsider"] {
        assert_eq!(
            persist_message(
                &pool,
                channel,
                sender,
                Uuid::new_v4(),
                "denied",
                Some(root),
                false
            )
            .await
            .unwrap_err()
            .status,
            StatusCode::NOT_FOUND
        );
    }
    assert_eq!(
        persist_message(
            &pool,
            channel,
            "alice",
            Uuid::new_v4(),
            "invalid broadcast",
            None,
            true
        )
        .await
        .unwrap_err()
        .status,
        StatusCode::BAD_REQUEST
    );
    // Outbox failure must not increment the parent summary or leave a reply.
    pool.execute("ALTER TABLE public.channel_events ADD CONSTRAINT thread_reject CHECK (seq < 7)")
        .await
        .unwrap();
    assert!(
        persist_message(
            &pool,
            channel,
            "alice",
            Uuid::new_v4(),
            "rollback",
            Some(root),
            false
        )
        .await
        .is_err()
    );
    let after = conversation_page(&pool, channel, None, Some(users[0]), Some(root))
        .await
        .unwrap();
    assert_eq!(after, reacted);
    pool.execute("ALTER TABLE public.channel_events DROP CONSTRAINT thread_reject")
        .await
        .unwrap();
    let events: Vec<Value> =
        sqlx::query_scalar("SELECT payload FROM public.channel_events ORDER BY seq")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(events[2]["message"], one);
    assert_eq!(events[3]["message"], two);
    assert_eq!(events.len(), 6);

    // Cross the 50-reply boundary with alternating authors and an older root.
    // The channel head includes replies, but the channel page must not include them.
    for index in 0..51 {
        let message = persist_message(
            &pool,
            channel,
            if index % 2 == 0 { "alice" } else { "bob" },
            Uuid::new_v4(),
            &format!("paged reply {index}"),
            Some(root),
            false,
        )
        .await
        .unwrap();
        assert_eq!(message["seq"], (7 + index).to_string());
    }
    let latest = conversation_page(&pool, channel, None, Some(users[0]), Some(root))
        .await
        .unwrap();
    assert_eq!(latest["hasMore"], true);
    assert_eq!(latest["cursor"], "57");
    assert_eq!(
        latest["root"]["seq"], "1",
        "summary revisions never revise root identity"
    );
    assert_eq!(latest["root"]["thread"]["replyCount"], 53);
    let replies = latest["messages"].as_array().unwrap();
    assert_eq!(replies.len(), 50);
    assert_eq!(replies[0]["seq"], "8");
    assert_eq!(replies[0]["content"]["text"], "paged reply 1");
    assert_eq!(replies[49]["seq"], "57");
    assert_eq!(replies[49]["content"]["text"], "paged reply 50");
    let older = conversation_page(&pool, channel, Some(8), Some(users[0]), Some(root))
        .await
        .unwrap();
    assert_eq!(older["hasMore"], false);
    assert_eq!(
        older["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|message| message["seq"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["3", "4", "7"]
    );
    let channel_page = history_page(&pool, channel, None, Some(users[0]))
        .await
        .unwrap();
    assert_eq!(channel_page["messages"].as_array().unwrap().len(), 3);
    assert_eq!(channel_page["cursor"], "57");

    // An asymmetric thread boundary counts messages, not event sequences:
    // sequences 5 and 6 are reaction events, not context rows.
    let boundary = conversation_window(
        &pool,
        channel,
        &HistoryQuery {
            around: Some(replies[0]["id"].as_str().unwrap().into()),
            ..Default::default()
        },
        Some(users[0]),
        Some(root),
    )
    .await
    .unwrap();
    let rows = boundary["messages"].as_array().unwrap();
    assert_eq!(rows.len(), 34);
    assert_eq!(rows[0]["seq"], "3");
    assert_eq!(rows[3]["seq"], "8");
    assert_eq!(rows[33]["seq"], "38");
    assert_eq!(boundary["hasMore"], false);
    assert_eq!(boundary["hasNewer"], true);
    for index in 0..40 {
        // Simulate history accumulated over time, not a send-rate stress test.
        pool.execute("UPDATE public.messages SET created_at=now()-interval '2 minutes'")
            .await
            .unwrap();
        persist_message(
            &pool,
            channel,
            "alice",
            Uuid::new_v4(),
            &format!("later reply {index}"),
            Some(root),
            false,
        )
        .await
        .unwrap();
    }
    let middle = conversation_window(
        &pool,
        channel,
        &HistoryQuery {
            around: Some(replies[29]["id"].as_str().unwrap().into()),
            ..Default::default()
        },
        Some(users[0]),
        Some(root),
    )
    .await
    .unwrap();
    let rows = middle["messages"].as_array().unwrap();
    assert_eq!(rows.len(), 61);
    assert_eq!(rows[0]["seq"], "7");
    assert_eq!(rows[30]["seq"], "37");
    assert_eq!(rows[60]["seq"], "67");
    assert_eq!(middle["hasMore"], true);
    assert_eq!(middle["hasNewer"], true);

    let mut messages = Vec::new();
    for index in 0..95 {
        pool.execute("UPDATE public.messages SET created_at=now()-interval '2 minutes'")
            .await
            .unwrap();
        messages.push(
            persist(
                &pool,
                channel,
                "bob",
                Uuid::new_v4(),
                &format!("channel context {index}"),
            )
            .await
            .unwrap(),
        );
    }
    let query = HistoryQuery {
        around: Some(messages[35]["id"].as_str().unwrap().into()),
        ..Default::default()
    };
    let middle = conversation_window(&pool, channel, &query, Some(users[0]), None)
        .await
        .unwrap();
    let rows = middle["messages"].as_array().unwrap();
    assert_eq!(rows.len(), 61);
    for (offset, row) in rows.iter().enumerate() {
        assert_eq!(row["id"], messages[5 + offset]["id"]);
    }
    assert_eq!(middle["cursor"], "192");
    assert_eq!(middle["hasMore"], true);
    assert_eq!(middle["hasNewer"], true);
    let after = conversation_window(
        &pool,
        channel,
        &HistoryQuery {
            after: Some("163".into()),
            ..Default::default()
        },
        Some(users[0]),
        None,
    )
    .await
    .unwrap();
    assert_eq!(after["messages"].as_array().unwrap().len(), 29);
    assert_eq!(after["messages"][0]["seq"], "164");
    assert_eq!(after["messages"][28]["seq"], "192");
    assert_eq!(after["hasNewer"], false);
    let after = conversation_window(
        &pool,
        channel,
        &HistoryQuery {
            after: Some("98".into()),
            ..Default::default()
        },
        Some(users[0]),
        None,
    )
    .await
    .unwrap();
    assert_eq!(after["messages"].as_array().unwrap().len(), 50);
    assert_eq!(after["messages"][0]["seq"], "99");
    assert_eq!(after["messages"][49]["seq"], "148");
    assert_eq!(after["hasNewer"], true);
    for (channel, user, root, anchor) in [
        ("other-channel", Some(users[0]), None, query.around.clone()),
        (channel, Some(users[3]), None, query.around.clone()),
        (channel, None, None, query.around.clone()),
        (
            channel,
            Some(users[0]),
            None,
            Some(one["id"].as_str().unwrap().into()),
        ),
        (
            channel,
            Some(users[0]),
            Some(other),
            Some(one["id"].as_str().unwrap().into()),
        ),
    ] {
        assert_eq!(
            conversation_window(
                &pool,
                channel,
                &HistoryQuery {
                    around: anchor,
                    ..Default::default()
                },
                user,
                root
            )
            .await
            .unwrap_err()
            .status,
            StatusCode::NOT_FOUND
        );
    }
    assert!(
        HistoryQuery {
            before: Some("2".into()),
            around: query.around,
            ..Default::default()
        }
        .validate()
        .is_err()
    );

    // Inline replies are ordinary channel messages, including replies to replies.
    // They do not move the source or increment its thread summary.
    let key = Uuid::new_v4();
    let reply = send_message(
        &pool,
        channel,
        "bob",
        key,
        "inline reply",
        &[],
        None,
        false,
        Some(root),
    )
    .await
    .unwrap();
    assert_eq!(reply["seq"], "193");
    assert!(reply.get("threadRootId").is_none());
    assert!(reply.get("thread").is_none());
    assert_eq!(
        reply["replyTo"],
        json!({"id":root,"author":{"id":"alice","name":"alice","isGuest":false,"avatarId":31},"text":"parent","hasAttachments":false})
    );
    assert_eq!(
        send_message(
            &pool,
            channel,
            "bob",
            key,
            "inline reply",
            &[],
            None,
            false,
            Some(root)
        )
        .await
        .unwrap(),
        reply
    );
    for target in [None, Some(other)] {
        assert_eq!(
            send_message(
                &pool,
                channel,
                "bob",
                key,
                "inline reply",
                &[],
                None,
                false,
                target
            )
            .await
            .unwrap_err()
            .status,
            StatusCode::CONFLICT
        );
    }
    let nested = send_message(
        &pool,
        channel,
        "alice",
        Uuid::new_v4(),
        "reply to a reply",
        &[],
        None,
        false,
        reply["id"].as_str(),
    )
    .await
    .unwrap();
    assert_eq!(nested["replyTo"]["id"], reply["id"]);
    assert!(nested["replyTo"].get("replyTo").is_none());
    let own_thread = persist_message(
        &pool,
        channel,
        "bob",
        Uuid::new_v4(),
        "thread on an inline reply",
        reply["id"].as_str(),
        false,
    )
    .await
    .unwrap();
    assert_eq!(own_thread["threadRootId"], reply["id"]);
    let history = history_page(&pool, channel, None, Some(users[0]))
        .await
        .unwrap();
    assert_eq!(
        history["messages"].as_array().unwrap().last().unwrap()["id"],
        nested["id"]
    );
    let original = conversation_page(&pool, channel, None, Some(users[0]), Some(root))
        .await
        .unwrap();
    assert_eq!(original["root"]["seq"], "1");
    assert_eq!(original["root"]["thread"]["replyCount"], 93);
    for (destination, target) in [
        ("other-channel", root),
        (channel, one["id"].as_str().unwrap()),
        (channel, "missing"),
    ] {
        assert_eq!(
            send_message(
                &pool,
                destination,
                "alice",
                Uuid::new_v4(),
                "invalid reply",
                &[],
                None,
                false,
                Some(target)
            )
            .await
            .unwrap_err()
            .status,
            StatusCode::NOT_FOUND
        );
    }
    // In-thread references are scoped to that thread, including its root.
    let quoted = send_message(
        &pool,
        channel,
        "alice",
        Uuid::new_v4(),
        "in thread",
        &[],
        Some(root),
        false,
        one["id"].as_str(),
    )
    .await
    .unwrap();
    assert_eq!(quoted["replyTo"]["threadRootId"], root);
    assert_eq!(
        send_message(
            &pool,
            channel,
            "alice",
            Uuid::new_v4(),
            "wrong thread",
            &[],
            Some(other),
            false,
            one["id"].as_str()
        )
        .await
        .unwrap_err()
        .status,
        StatusCode::NOT_FOUND
    );
    let full_text = format!("{}🙂🚀{}", "a".repeat(199), "z".repeat(3799));
    let long_source = persist(&pool, channel, "alice", Uuid::new_v4(), &full_text)
        .await
        .unwrap();
    let quoted = send_message(
        &pool,
        channel,
        "bob",
        Uuid::new_v4(),
        "bounded quote",
        &[],
        None,
        false,
        long_source["id"].as_str(),
    )
    .await
    .unwrap();
    assert_eq!(quoted["replyTo"]["text"], format!("{}🙂", "a".repeat(199)));
    assert_eq!(quoted["replyTo"]["fullText"], full_text);
    let event: Value = sqlx::query_scalar("SELECT payload FROM public.channel_events WHERE channel_id=(SELECT id FROM public.channels WHERE external_id=$1) AND seq=$2")
        .bind(channel).bind(quoted["seq"].as_str().unwrap().parse::<i64>().unwrap()).fetch_one(&pool).await.unwrap();
    assert_eq!(event["message"]["replyTo"], quoted["replyTo"]);

    // Media comes from the current source at delivery, including for legacy
    // references that only stored hasAttachments. Never persist expiring URLs.
    let files = json!([{"id":"quote-photo","kind":"image","contentType":"image/png","name":"photo.png","size":42,"preview":{},"spoiler":true}]);
    sqlx::query("UPDATE public.messages SET payload=jsonb_set(payload,'{content,attachments}',$2) WHERE external_id=$1")
        .bind(long_source["id"].as_str().unwrap()).bind(&files).execute(&pool).await.unwrap();
    let signer = assets::CdnSigner::new("https://cdn.test".into(), vec![1; 32]);
    // Quoted mentions, GIFs, embeds and join events come from the source too.
    let mentions = json!([{"type":"user","id":"alice-id","username":"alice"}]);
    let gif = json!({"provider":"klipy","id":"dog-gif","kind":"gif","title":"Happy dog","url":"https://media.klipy.com/dog.mp4","previewUrl":"https://media.klipy.com/dog.webp","width":200,"height":150});
    let embeds = json!([{"version":1,"url":"https://example.com/post","site":{"name":"Example","domain":"example.com"},"blocks":[{"type":"title","text":"Example post"}]}]);
    sqlx::query("UPDATE public.messages SET payload=jsonb_set(jsonb_set(jsonb_set(payload,'{content,mentions}',$2),'{content,gif}',$3),'{content,embeds}',$4) WHERE external_id=$1")
        .bind(long_source["id"].as_str().unwrap()).bind(&mentions).bind(&gif).bind(&embeds).execute(&pool).await.unwrap();
    let mut delivered = [quoted.clone()];
    deliver(&pool, Some(&signer), &mut delivered).await.unwrap();
    assert_eq!(delivered[0]["replyTo"]["mentions"], mentions);
    assert_eq!(delivered[0]["replyTo"]["gif"], gif);
    assert_eq!(delivered[0]["replyTo"]["embeds"], embeds);
    assert!(delivered[0]["content"].get("mentions").is_none());
    assert_eq!(delivered[0]["replyTo"]["attachments"][0]["spoiler"], true);
    assert!(
        delivered[0]["replyTo"]["attachments"][0]["previewUrl"]
            .as_str()
            .unwrap()
            .starts_with("https://cdn.test/preview/quote-photo?")
    );
    let mut replay = [event];
    assets::reply_attachments(&pool, &mut replay).await.unwrap();
    assert_eq!(replay[0]["message"]["replyTo"]["attachments"], files);
    assert_eq!(replay[0]["message"]["replyTo"]["gif"], gif);
    assert_eq!(replay[0]["message"]["replyTo"]["embeds"], embeds);
    // Suppressed embeds are never projected onto quotes.
    sqlx::query("UPDATE public.messages SET payload=jsonb_set(payload,'{content,suppressEmbeds}','true') WHERE external_id=$1")
        .bind(long_source["id"].as_str().unwrap()).execute(&pool).await.unwrap();
    assets::reply_attachments(&pool, &mut replay).await.unwrap();
    assert!(replay[0]["message"]["replyTo"].get("embeds").is_none());
    // Replaced files disappear on the next delivery; deleted sources expose none.
    sqlx::query("UPDATE public.messages SET payload=jsonb_set(payload,'{content,attachments}','[]') WHERE external_id=$1")
        .bind(long_source["id"].as_str().unwrap()).execute(&pool).await.unwrap();
    deliver(&pool, Some(&signer), &mut delivered).await.unwrap();
    assert_eq!(delivered[0]["replyTo"]["attachments"], json!([]));
    sqlx::query("UPDATE public.messages SET deleted_at=now() WHERE external_id=$1")
        .bind(long_source["id"].as_str().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    assets::reply_attachments(&pool, &mut replay).await.unwrap();
    assert!(replay[0]["message"]["replyTo"].get("attachments").is_none());
    assert!(replay[0]["message"]["replyTo"].get("mentions").is_none());
    assert!(replay[0]["message"]["replyTo"].get("gif").is_none());
    assert!(replay[0]["message"]["replyTo"].get("embeds").is_none());
}

#[tokio::test]
#[ignore = "requires disposable loopback CHAT_TEST_DATABASE_URL"]
async fn pins_are_shared_idempotent_authorized_and_transactional() {
    let options =
        PgConnectOptions::from_str(&std::env::var("CHAT_TEST_DATABASE_URL").unwrap()).unwrap();
    assert!(matches!(options.get_host(), "127.0.0.1" | "localhost"));
    let mut admin = sqlx::PgConnection::connect_with(&options).await.unwrap();
    let database = format!("pins_test_{}", Uuid::new_v4().simple());
    admin
        .execute(sqlx::AssertSqlSafe(format!("CREATE DATABASE {database}")))
        .await
        .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect_with(options.database(&database))
        .await
        .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    let mut actors = Vec::new();
    for token in ["pin-owner", "pin-member"] {
        let id: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name,avatar_id) VALUES($1,$1,$1,255) RETURNING id")
            .bind(token).fetch_one(&pool).await.unwrap();
        let hash = Sha256::digest(token.as_bytes()).to_vec();
        sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
            .bind(&hash).bind(id).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,name,user_id,account_session_hash) VALUES($1,$2,$1,$3,$2)")
            .bind(token).bind(&hash).bind(id).execute(&pool).await.unwrap();
        actors.push(id);
    }
    let owner = actors[0];
    let member = actors[1];
    let space: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES('pin-space','Pins',$1) RETURNING id")
        .bind(owner).fetch_one(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO public.space_members(space_id,user_id) SELECT $1,id FROM public.users",
    )
    .bind(space)
    .execute(&pool)
    .await
    .unwrap();
    let channel = "pin-channel";
    let channel_id: i64 = sqlx::query_scalar(
        "INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,'pins') RETURNING id",
    )
    .bind(channel)
    .bind(space)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO public.channel_joins(channel_id,user_id) SELECT $1,id FROM public.users",
    )
    .bind(channel_id)
    .execute(&pool)
    .await
    .unwrap();
    let original = persist(
        &pool,
        channel,
        "pin-owner",
        Uuid::new_v4(),
        "An old shared pin",
    )
    .await
    .unwrap();
    let message = original["id"].as_str().unwrap();
    let pin = persist_pin(&pool, channel, message, "pin-member", true)
        .await
        .unwrap();
    assert_eq!(pin["seq"], "2");
    assert_eq!(pin["message"]["seq"], "1");
    assert_eq!(pin["message"]["pinSeq"], "2");
    assert_eq!(pin["message"]["pin"]["author"]["id"], "pin-member");
    assert_eq!(pin["message"]["author"]["avatarId"], 255);
    let (one, two) = tokio::join!(
        persist_pin(&pool, channel, message, "pin-owner", true),
        persist_pin(&pool, channel, message, "pin-member", true)
    );
    assert_eq!(one.unwrap(), pin);
    assert_eq!(two.unwrap(), pin);
    persist_reaction(&pool, channel, message, "pin-owner", "🚀", true)
        .await
        .unwrap();
    let history = history_page(&pool, channel, None, Some(owner))
        .await
        .unwrap();
    assert_eq!(history["cursor"], "3");
    assert_eq!(history["pinnedMessages"][0]["reactionSeq"], "3");
    assert_eq!(history["messages"][0]["pin"], pin["message"]["pin"]);
    let unpin = persist_pin(&pool, channel, message, "pin-owner", false)
        .await
        .unwrap();
    assert_eq!(unpin["seq"], "4");
    assert!(unpin["message"]["pin"].is_null());
    assert_eq!(unpin["message"]["reactionSeq"], "3");
    pool.execute("ALTER TABLE public.channel_events ADD CONSTRAINT reject_pin CHECK (seq < 5)")
        .await
        .unwrap();
    assert!(
        persist_pin(&pool, channel, message, "pin-owner", true)
            .await
            .is_err()
    );
    let rolled_back = history_page(&pool, channel, None, Some(owner))
        .await
        .unwrap();
    assert_eq!(rolled_back["cursor"], "4");
    assert_eq!(rolled_back["pinnedMessages"], json!([]));
    let activity: i64 = sqlx::query_scalar("SELECT count(*) FROM public.message_pin_activity")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(activity, 2);
    pool.execute("ALTER TABLE public.channel_events DROP CONSTRAINT reject_pin")
        .await
        .unwrap();

    let broker_url = std::env::var("CHAT_TEST_VALKEY_URL").unwrap();
    assert!(
        broker_url.starts_with("redis://127.0.0.1:")
            || broker_url.starts_with("redis://localhost:")
    );
    let chat = Chat::new(pool.clone(), redis::Client::open(broker_url).unwrap());
    let mut state = AppState::new(
        crate::Config::test(false),
        Arc::new(crate::Cloudflare::new()),
    );
    state.chat = Some(chat.clone());
    let app = crate::app(state);
    for (token, body, expected) in [
        (None, json!({"active":true}), StatusCode::UNAUTHORIZED),
        (
            Some("pin-owner"),
            json!({"active":"true"}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            Some("pin-owner"),
            json!({"active":true,"authorId":"spoofed"}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (Some("pin-owner"), json!({"active":false}), StatusCode::OK),
    ] {
        let mut request = axum::http::Request::builder()
            .method("PUT")
            .uri(format!(
                "/api/chat/channels/{channel}/messages/{message}/pin"
            ))
            .header("content-type", "application/json");
        if let Some(token) = token {
            request = request.header("x-caper-chat-token", token);
        }
        assert_eq!(
            app.clone()
                .oneshot(
                    request
                        .body(axum::body::Body::from(body.to_string()))
                        .unwrap()
                )
                .await
                .unwrap()
                .status(),
            expected
        );
    }
    // Two authenticated readers see the exact shared mutation and replay it.
    let gateway = crate::gateway::Gateway::new(chat.clone());
    gateway.start();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server =
        tokio::spawn(axum::serve(listener, crate::gateway::router(gateway.clone())).into_future());
    tokio::time::timeout(Duration::from_secs(5), async {
        while crate::test_http_client()
            .get(format!("http://{address}/readyz"))
            .send()
            .await
            .unwrap()
            .status()
            != StatusCode::NO_CONTENT
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let mut readers = Vec::new();
    for token in ["pin-owner", "pin-member"] {
        let mut reader = chat_socket(address, token, channel, "3").await.unwrap();
        let replayed = event(&mut reader).await;
        assert_eq!(replayed["type"], "message.pin");
        assert_eq!(replayed["message"]["author"]["avatarId"], 255);
        assert!(replayed["message"]["pin"].is_null());
        assert_eq!(event(&mut reader).await["cursor"], "4");
        readers.push(reader);
    }
    let shared = persist_pin(&pool, channel, message, "pin-member", true)
        .await
        .unwrap();
    publish_pending(&chat).await.unwrap();
    for reader in &mut readers {
        assert_eq!(event(reader).await, shared);
    }
    persist_pin(&pool, channel, message, "pin-owner", false)
        .await
        .unwrap();
    for mut reader in readers {
        reader.close(None).await.unwrap();
    }
    gateway.begin_shutdown();
    server.abort();

    // Readable previews do not grant mutations; private grants gate reads too.
    sqlx::query(
        "UPDATE public.channel_joins SET deleted_at=now() WHERE channel_id=$1 AND user_id=$2",
    )
    .bind(channel_id)
    .bind(member)
    .execute(&pool)
    .await
    .unwrap();
    assert!(
        history_page(&pool, channel, None, Some(member))
            .await
            .is_ok()
    );
    for active in [true, false] {
        assert_eq!(
            persist_pin(&pool, channel, message, "pin-member", active)
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
    }
    pool.execute("UPDATE public.channels SET private=true")
        .await
        .unwrap();
    sqlx::query(
        "UPDATE public.channel_joins SET deleted_at=NULL WHERE channel_id=$1 AND user_id=$2",
    )
    .bind(channel_id)
    .bind(member)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO public.channel_members(channel_id,user_id,deleted_at) VALUES($1,$2,now())",
    )
    .bind(channel_id)
    .bind(member)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        history_page(&pool, channel, None, Some(member))
            .await
            .unwrap_err()
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        persist_pin(&pool, channel, message, "pin-member", true)
            .await
            .unwrap_err()
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        persist_pin(&pool, channel, message, "wrong-token", true)
            .await
            .unwrap_err()
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        persist_pin(&pool, channel, "missing-message", "pin-owner", true)
            .await
            .unwrap_err()
            .status,
        StatusCode::NOT_FOUND
    );

    // Disposable SQL fixtures bypass send rate limits, not production behavior.
    sqlx::query("INSERT INTO public.messages(external_id,channel_id,session_id,user_id,client_message_id,request_hash,channel_seq,payload) SELECT 'pinfixture'||lpad(n::text,5,'0'),m.channel_id,m.session_id,m.user_id,md5(n::text)::uuid,m.request_hash,n,m.payload || jsonb_build_object('id','pinfixture'||lpad(n::text,5,'0'),'seq',n::text,'clientMessageId',md5(n::text)::uuid) FROM public.messages m CROSS JOIN generate_series(5,106) n WHERE m.external_id=$1")
        .bind(message).execute(&pool).await.unwrap();
    pool.execute("UPDATE public.channels SET last_seq=106")
        .await
        .unwrap();
    let repin = persist_pin(&pool, channel, message, "pin-owner", true)
        .await
        .unwrap();
    let page = history_page(&pool, channel, None, Some(member)).await;
    assert!(page.is_err());
    let page = history_page(&pool, channel, None, Some(owner))
        .await
        .unwrap();
    assert_eq!(page["messages"].as_array().unwrap().len(), 50);
    assert!(
        page["messages"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["id"] != message)
    );
    assert_eq!(page["pinnedMessages"][0]["id"], message);
    assert_eq!(page["pinnedMessages"][0]["pinSeq"], "107");
    assert_eq!(page["cursor"], "107");
    // Older pages only extend the timeline; pins come from the first page.
    let older = history_page(&pool, channel, Some(58), Some(owner))
        .await
        .unwrap();
    assert!(!older["messages"].as_array().unwrap().is_empty());
    assert_eq!(older["pinnedMessages"], json!([]));
    sqlx::query("UPDATE public.messages SET payload=payload || jsonb_build_object('pin',$1::jsonb,'pinSeq',channel_seq::text) WHERE channel_seq BETWEEN 5 AND 103")
        .bind(&repin["message"]["pin"]).execute(&pool).await.unwrap();
    assert_eq!(
        persist_pin(&pool, channel, "pinfixture00106", "pin-owner", true)
            .await
            .unwrap_err()
            .status,
        StatusCode::CONFLICT
    );
    persist_pin(&pool, channel, message, "pin-owner", false)
        .await
        .unwrap();
    let new_pin = persist_pin(&pool, channel, "pinfixture00106", "pin-owner", true)
        .await
        .unwrap();
    let page = history_page(&pool, channel, None, Some(owner))
        .await
        .unwrap();
    assert_eq!(page["pinnedMessages"].as_array().unwrap().len(), 100);
    assert_eq!(page["pinnedMessages"][0]["id"], "pinfixture00106");

    // No-op retries remain free at the rate boundary; real toggles do not.
    sqlx::query("INSERT INTO public.message_pin_activity(message_id,user_id) SELECT m.id,$1 FROM public.messages m CROSS JOIN generate_series(1,60) WHERE m.external_id=$2")
        .bind(owner).bind(message).execute(&pool).await.unwrap();
    assert_eq!(
        persist_pin(&pool, channel, "pinfixture00106", "pin-owner", true)
            .await
            .unwrap(),
        new_pin
    );
    assert_eq!(
        persist_pin(&pool, channel, "pinfixture00106", "pin-owner", false)
            .await
            .unwrap_err()
            .status,
        StatusCode::TOO_MANY_REQUESTS
    );
    pool.execute("UPDATE public.message_pin_activity SET created_at=now()-interval '2 minutes'")
        .await
        .unwrap();
    persist_pin(&pool, channel, "pinfixture00106", "pin-owner", false)
        .await
        .unwrap();

    // A revocation that wins the space lock must beat a waiting mutation.
    pool.execute("UPDATE public.channels SET private=false")
        .await
        .unwrap();
    sqlx::query(
        "UPDATE public.channel_joins SET deleted_at=NULL WHERE channel_id=$1 AND user_id=$2",
    )
    .bind(channel_id)
    .bind(member)
    .execute(&pool)
    .await
    .unwrap();
    let mut revocation = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM public.spaces WHERE id=$1 FOR UPDATE")
        .bind(space)
        .execute(&mut *revocation)
        .await
        .unwrap();
    let pending_pool = pool.clone();
    let pending_message = message.to_owned();
    let pending = tokio::spawn(async move {
        persist_pin(&pending_pool, channel, &pending_message, "pin-member", true).await
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!pending.is_finished());
    sqlx::query(
        "UPDATE public.space_members SET deleted_at=now() WHERE space_id=$1 AND user_id=$2",
    )
    .bind(space)
    .bind(member)
    .execute(&mut *revocation)
    .await
    .unwrap();
    revocation.commit().await.unwrap();
    assert_eq!(
        pending.await.unwrap().unwrap_err().status,
        StatusCode::NOT_FOUND
    );
    pool.close().await;
    admin
        .execute(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE {database} WITH (FORCE)"
        )))
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires disposable loopback CHAT_TEST_DATABASE_URL"]
async fn reactions_are_durable_idempotent_authorized_and_transactional() {
    let options =
        PgConnectOptions::from_str(&std::env::var("CHAT_TEST_DATABASE_URL").unwrap()).unwrap();
    assert!(matches!(options.get_host(), "127.0.0.1" | "localhost"));
    let mut admin = sqlx::PgConnection::connect_with(&options).await.unwrap();
    let database = format!("reactions_test_{}", Uuid::new_v4().simple());
    admin
        .execute(sqlx::AssertSqlSafe(format!("CREATE DATABASE {database}")))
        .await
        .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect_with(options.database(&database))
        .await
        .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    seed(&pool).await.unwrap();
    // Keep user primary keys distinct from chat-session keys and public IDs.
    pool.execute("ALTER TABLE public.users ALTER COLUMN id RESTART WITH 1000")
        .await
        .unwrap();
    // Keep the original actor IDs while exercising account-only channels.
    for token in ["guest-one", "guest-two"] {
        let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,$1,$1) RETURNING id")
            .bind(token).fetch_one(&pool).await.unwrap();
        let hash = Sha256::digest(token.as_bytes()).to_vec();
        sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
            .bind(&hash).bind(user).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,name,user_id,account_session_hash) VALUES($1,$2,$1,$3,$2)")
            .bind(token).bind(&hash).bind(user).execute(&pool).await.unwrap();
    }
    let reader: i64 =
        sqlx::query_scalar("SELECT id FROM public.users WHERE external_id='guest-one'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let shared_space: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES('reaction-space','Reactions',$1) RETURNING id")
        .bind(reader).fetch_one(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO public.space_members(space_id,user_id) SELECT $1,id FROM public.users",
    )
    .bind(shared_space)
    .execute(&pool)
    .await
    .unwrap();
    let channel = "reaction-channel".to_string();
    sqlx::query("INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,'reactions')")
        .bind(&channel)
        .bind(shared_space)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) SELECT c.id,u.id FROM public.channels c CROSS JOIN public.users u WHERE c.external_id=$1")
        .bind(&channel).execute(&pool).await.unwrap();
    let original = persist(
        &pool,
        &channel,
        "guest-one",
        Uuid::new_v4(),
        "reaction target",
    )
    .await
    .unwrap();
    let id = original["id"].as_str().unwrap();

    // A capability for one joined channel does not confer participation in
    // another readable channel. Reads remain available as a preview.
    let preview_channel = "reaction-preview-channel";
    let preview_channel_id: i64 = sqlx::query_scalar(
        "INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,'preview') RETURNING id",
    )
    .bind(preview_channel)
    .bind(shared_space)
    .fetch_one(&pool)
    .await
    .unwrap();
    let guest_two: i64 =
        sqlx::query_scalar("SELECT id FROM public.users WHERE external_id='guest-two'")
            .fetch_one(&pool)
            .await
            .unwrap();
    sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) VALUES($1,$2)")
        .bind(preview_channel_id)
        .bind(guest_two)
        .execute(&pool)
        .await
        .unwrap();
    let preview_message = persist(
        &pool,
        preview_channel,
        "guest-two",
        Uuid::new_v4(),
        "readable preview",
    )
    .await
    .unwrap();
    let preview_message_id = preview_message["id"].as_str().unwrap();
    assert!(
        history_page(&pool, preview_channel, None, Some(reader))
            .await
            .is_ok()
    );
    for active in [true, false] {
        assert_eq!(
            persist_reaction(
                &pool,
                preview_channel,
                preview_message_id,
                "guest-one",
                "👍",
                active,
            )
            .await
            .unwrap_err()
            .status,
            StatusCode::NOT_FOUND
        );
    }
    sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) VALUES($1,$2)")
        .bind(preview_channel_id)
        .bind(reader)
        .execute(&pool)
        .await
        .unwrap();
    persist_reaction(
        &pool,
        preview_channel,
        preview_message_id,
        "guest-one",
        "👍",
        true,
    )
    .await
    .unwrap();
    sqlx::query("UPDATE public.channel_joins SET deleted_at=now() WHERE channel_id=$1 AND user_id=$2 AND deleted_at IS NULL")
        .bind(preview_channel_id)
        .bind(reader)
        .execute(&pool)
        .await
        .unwrap();
    for active in [false, true] {
        assert_eq!(
            persist_reaction(
                &pool,
                preview_channel,
                preview_message_id,
                "guest-one",
                "👍",
                active,
            )
            .await
            .unwrap_err()
            .status,
            StatusCode::NOT_FOUND
        );
    }

    // A reaction queued behind leave must use a fresh READ COMMITTED snapshot
    // after the space lock and leave every reaction-related row unchanged.
    sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) VALUES($1,$2)")
        .bind(preview_channel_id)
        .bind(reader)
        .execute(&pool)
        .await
        .unwrap();
    let before: (Value, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT m.payload,c.last_seq,
                (SELECT count(*) FROM public.message_reactions WHERE message_id=m.id),
                (SELECT count(*) FROM public.message_reaction_activity WHERE message_id=m.id),
                (SELECT count(*) FROM public.channel_events WHERE channel_id=c.id)
         FROM public.messages m JOIN public.channels c ON c.id=m.channel_id
         WHERE m.external_id=$1",
    )
    .bind(preview_message_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let mut leaving = pool.begin().await.unwrap();
    let blocker: i32 =
        sqlx::query_scalar("SELECT pg_backend_pid() FROM public.spaces WHERE id=$1 FOR UPDATE")
            .bind(shared_space)
            .fetch_one(&mut *leaving)
            .await
            .unwrap();
    sqlx::query("UPDATE public.channel_joins SET deleted_at=now() WHERE channel_id=$1 AND user_id=$2 AND deleted_at IS NULL")
        .bind(preview_channel_id)
        .bind(reader)
        .execute(&mut *leaving)
        .await
        .unwrap();
    let reaction_pool = pool.clone();
    let queued_message = preview_message_id.to_owned();
    let queued = tokio::spawn(async move {
        persist_reaction(
            &reaction_pool,
            preview_channel,
            &queued_message,
            "guest-one",
            "👍",
            false,
        )
        .await
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let waiting: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE $1 = ANY(pg_blocking_pids(pid)))")
                .bind(blocker).fetch_one(&pool).await.unwrap();
            if waiting { break; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("reaction should wait behind leave");
    leaving.commit().await.unwrap();
    assert_eq!(
        queued.await.unwrap().unwrap_err().status,
        StatusCode::NOT_FOUND
    );
    let after: (Value, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT m.payload,c.last_seq,
                (SELECT count(*) FROM public.message_reactions WHERE message_id=m.id),
                (SELECT count(*) FROM public.message_reaction_activity WHERE message_id=m.id),
                (SELECT count(*) FROM public.channel_events WHERE channel_id=c.id)
         FROM public.messages m JOIN public.channels c ON c.id=m.channel_id
         WHERE m.external_id=$1",
    )
    .bind(preview_message_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        after, before,
        "denial must not mutate snapshot, sequence, reactions, activity, or outbox"
    );

    assert_eq!(
        persist_reaction(&pool, &channel, id, "wrong", "👍", true)
            .await
            .unwrap_err()
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        persist_reaction(&pool, &channel, "absent", "guest-one", "👍", true)
            .await
            .unwrap_err()
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        persist_reaction(&pool, &channel, id, "guest-one", "👍", false)
            .await
            .unwrap()["seq"],
        "0"
    );
    let (first, duplicate) = tokio::join!(
        persist_reaction(&pool, &channel, id, "guest-one", "👍", true),
        persist_reaction(&pool, &channel, id, "guest-one", "👍", true),
    );
    let first = first.unwrap();
    assert_eq!(first, duplicate.unwrap());
    assert_eq!(first["seq"], "2");
    assert_eq!(
        first["reactions"],
        json!([{"emoji":"👍","authorIds":["guest-one"]}])
    );
    for table in ["message_reactions", "message_reaction_activity"] {
        let stored_user: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT user_id FROM public.{table}"
        )))
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(
            stored_user, reader,
            "{table} must store the user's primary key"
        );
    }
    for statement in [
        "INSERT INTO public.message_reactions(message_id,emoji,user_id) SELECT id,'🤔',$2 FROM public.messages WHERE external_id=$1",
        "INSERT INTO public.message_reaction_activity(message_id,user_id) SELECT id,$2 FROM public.messages WHERE external_id=$1",
    ] {
        let error = sqlx::query(statement)
            .bind(id)
            .bind(i64::MAX)
            .execute(&pool)
            .await
            .unwrap_err();
        assert_eq!(
            error
                .as_database_error()
                .and_then(|error| error.code())
                .as_deref(),
            Some("23503"),
            "both tables must reject a nonexistent user via a foreign key"
        );
    }
    let other = persist_reaction(&pool, &channel, id, "guest-two", "👍", true)
        .await
        .unwrap();
    assert_eq!(other["seq"], "3");
    assert_eq!(
        other["reactions"][0]["authorIds"],
        json!(["guest-one", "guest-two"])
    );
    let removed = persist_reaction(&pool, &channel, id, "guest-one", "👍", false)
        .await
        .unwrap();
    assert_eq!(removed["seq"], "4");
    assert_eq!(removed["reactions"][0]["authorIds"], json!(["guest-two"]));
    assert_eq!(
        removed,
        persist_reaction(&pool, &channel, id, "guest-one", "👍", false)
            .await
            .unwrap()
    );
    // Failure at the outbox must also roll back membership, payload and head.
    pool.execute("ALTER TABLE public.channel_events ADD CONSTRAINT reject_next CHECK(seq < 5)")
        .await
        .unwrap();
    assert!(
        persist_reaction(&pool, &channel, id, "guest-one", "🎉", true)
            .await
            .is_err()
    );
    pool.execute("ALTER TABLE public.channel_events DROP CONSTRAINT reject_next")
        .await
        .unwrap();
    // History must refresh the avatar without dropping the reaction snapshot.
    sqlx::query("UPDATE public.users SET avatar_id=719 WHERE id=$1")
        .bind(reader)
        .execute(&pool)
        .await
        .unwrap();
    let page = history_page(&pool, &channel, None, Some(reader))
        .await
        .unwrap();
    assert_eq!(page["cursor"], "4");
    assert_eq!(page["messages"][0]["seq"], "1");
    assert_eq!(page["messages"][0]["reactionSeq"], "4");
    assert_eq!(page["messages"][0]["reactions"], removed["reactions"]);
    assert_eq!(page["messages"][0]["author"]["avatarId"], 719);
    assert_eq!(page["messages"][0]["author"]["id"], "guest-one");
    let events: Vec<Value> = sqlx::query_scalar(
        "SELECT payload FROM public.channel_events WHERE channel_id=(SELECT id FROM public.channels WHERE external_id=$1) ORDER BY seq",
    )
    .bind(&channel)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(events.len(), 4);
    assert_eq!(events[1], first);
    assert_eq!(events[3], removed);
    let next = persist(
        &pool,
        &channel,
        "guest-one",
        Uuid::new_v4(),
        "after reactions",
    )
    .await
    .unwrap();
    assert_eq!(next["seq"], "5");

    // Multiple capabilities for one account are one actor, not two votes.
    let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES('account','reactor','Reactor') RETURNING id").fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
        .bind(shared_space)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) SELECT id,$2 FROM public.channels WHERE external_id=$1")
        .bind(&channel).bind(user).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
        .bind(b"parent".as_slice()).bind(user).execute(&pool).await.unwrap();
    for token in ["account-one", "account-two"] {
        sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,name,user_id,account_session_hash) VALUES($1,$2,'Reactor',$3,$4)")
            .bind(token).bind(Sha256::digest(token.as_bytes()).as_slice()).bind(user).bind(b"parent".as_slice()).execute(&pool).await.unwrap();
    }
    let account = persist_reaction(&pool, &channel, id, "account-one", "❤️", true)
        .await
        .unwrap();
    assert_eq!(
        account,
        persist_reaction(&pool, &channel, id, "account-two", "❤️", true)
            .await
            .unwrap()
    );
    assert!(
        account["reactions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r == &json!({"emoji":"❤️","authorIds":["account"]}))
    );
    let space: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES('private-space','Private',$1) RETURNING id").bind(user).fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
        .bind(space)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    let private_id: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name,private) VALUES('private-channel',$1,'private',true) RETURNING id").bind(space).fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) VALUES($1,$2)")
        .bind(private_id)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    let private_message = persist(
        &pool,
        "private-channel",
        "account-one",
        Uuid::new_v4(),
        "private",
    )
    .await
    .unwrap();
    let private_message = private_message["id"].as_str().unwrap();
    assert_eq!(
        persist_reaction(
            &pool,
            "private-channel",
            private_message,
            "guest-one",
            "👍",
            true
        )
        .await
        .unwrap_err()
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        persist_reaction(&pool, &channel, private_message, "account-one", "👍", true)
            .await
            .unwrap_err()
            .status,
        StatusCode::NOT_FOUND
    );
    // Turn the actor into a non-owner member to check explicit grants.
    let owner: i64 = sqlx::query_scalar(
        "INSERT INTO public.users(external_id) VALUES('other-owner') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE public.spaces SET owner_id=$1 WHERE id=$2")
        .bind(owner)
        .bind(space)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        persist_reaction(
            &pool,
            "private-channel",
            private_message,
            "account-one",
            "👍",
            true
        )
        .await
        .unwrap_err()
        .status,
        StatusCode::NOT_FOUND
    );
    sqlx::query("INSERT INTO public.channel_members(channel_id,user_id) VALUES($1,$2)")
        .bind(private_id)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        persist_reaction(
            &pool,
            "private-channel",
            private_message,
            "account-one",
            "👍",
            true
        )
        .await
        .is_ok()
    );
    sqlx::query("UPDATE public.space_members SET deleted_at=now() WHERE space_id=$1 AND user_id=$2 AND deleted_at IS NULL")
        .bind(space)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        persist_reaction(
            &pool,
            "private-channel",
            private_message,
            "account-one",
            "👍",
            false
        )
        .await
        .unwrap_err()
        .status,
        StatusCode::NOT_FOUND
    );
    sqlx::query("UPDATE public.account_sessions SET revoked_at=now() WHERE user_id=$1")
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        persist_reaction(&pool, &channel, id, "account-two", "❤️", false)
            .await
            .unwrap_err()
            .status,
        StatusCode::UNAUTHORIZED
    );
    // The 60-mutation budget counts toggles, but not no-op retries.
    for index in 0..58 {
        persist_reaction(&pool, &channel, id, "guest-one", "🔥", index % 2 == 0)
            .await
            .unwrap();
    }
    assert_eq!(
        persist_reaction(&pool, &channel, id, "guest-one", "🔥", true)
            .await
            .unwrap_err()
            .status,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert!(
        persist_reaction(&pool, &channel, id, "guest-one", "🔥", false)
            .await
            .is_ok()
    );
    // A full set of kinds still allows joining an existing kind. Total
    // contributions have a separate boundary, and removal must work at it.
    let bounded = persist(&pool, &channel, "guest-two", Uuid::new_v4(), "limits")
        .await
        .unwrap();
    let bounded_id = bounded["id"].as_str().unwrap();
    // 50 distinct kinds, U+1F600 (😀) through U+1F631; 👍 is not among them.
    let kinds: Vec<String> = (0x1F600..0x1F632)
        .map(|code| char::from_u32(code).unwrap().to_string())
        .collect();
    sqlx::query("INSERT INTO public.message_reactions(message_id,emoji,user_id) SELECT m.id,emoji,$3 FROM public.messages m CROSS JOIN unnest($2::text[]) AS emoji WHERE m.external_id=$1")
        .bind(bounded_id).bind(kinds.as_slice()).bind(reader).execute(&pool).await.unwrap();
    assert!(
        persist_reaction(&pool, &channel, bounded_id, "guest-two", "😀", true)
            .await
            .is_ok()
    );
    assert_eq!(
        persist_reaction(&pool, &channel, bounded_id, "guest-two", "👍", true)
            .await
            .unwrap_err()
            .status,
        StatusCode::CONFLICT
    );
    sqlx::query("UPDATE public.message_reactions SET deleted_at=now() WHERE message_id=(SELECT id FROM public.messages WHERE external_id=$1) AND deleted_at IS NULL")
        .bind(bounded_id).execute(&pool).await.unwrap();
    sqlx::query("WITH actors AS (INSERT INTO public.users(external_id) SELECT 'fixture-'||n FROM generate_series(1,999) AS n RETURNING id) INSERT INTO public.message_reactions(message_id,emoji,user_id) SELECT m.id,'👍',actors.id FROM public.messages m CROSS JOIN actors WHERE m.external_id=$1")
        .bind(bounded_id).execute(&pool).await.unwrap();
    let full = persist_reaction(&pool, &channel, bounded_id, "guest-two", "👍", true)
        .await
        .unwrap();
    assert_eq!(
        full["reactions"][0]["authorIds"].as_array().unwrap().len(),
        1000
    );
    assert_eq!(
        persist_reaction(&pool, &channel, bounded_id, "guest-two", "🎉", true)
            .await
            .unwrap_err()
            .status,
        StatusCode::CONFLICT
    );
    assert!(
        persist_reaction(&pool, &channel, bounded_id, "guest-two", "👍", true)
            .await
            .is_ok()
    );
    let removed = persist_reaction(&pool, &channel, bounded_id, "guest-two", "👍", false)
        .await
        .unwrap();
    assert_eq!(
        removed["reactions"][0]["authorIds"]
            .as_array()
            .unwrap()
            .len(),
        999
    );
    pool.close().await;
    admin
        .execute(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE {database} WITH (FORCE)"
        )))
        .await
        .unwrap();
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL"]
async fn reactor_lists_name_people_in_reaction_order_for_readers_only(pool: PgPool) {
    let mut users = Vec::new();
    for (token, username, name) in [
        ("alice", "alice", "Alice A"),
        ("bob", "bob", "Bob B"),
        ("carol", "carol", "Carol C"),
        ("outsider", "outsider", "Outsider"),
    ] {
        let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name,avatar_id) VALUES($1,$2,$3,$4) RETURNING id")
            .bind(token).bind(username).bind(name).bind(100 + users.len() as i16).fetch_one(&pool).await.unwrap();
        let hash = Sha256::digest(token.as_bytes()).to_vec();
        sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
            .bind(&hash).bind(user).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,name,user_id,account_session_hash) VALUES($1,$2,$3,$4,$2)")
            .bind(token).bind(hash).bind(name).bind(user).execute(&pool).await.unwrap();
        users.push(user);
    }
    let space: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES('reactor-space','Reactors',$1) RETURNING id")
        .bind(users[0]).fetch_one(&pool).await.unwrap();
    for user in &users[..3] {
        sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
            .bind(space)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
    }
    let channel = "reactor-channel".to_owned();
    let channel_id: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,'general') RETURNING id")
        .bind(&channel).bind(space).fetch_one(&pool).await.unwrap();
    // Carol is a member who has not joined: she may read, and so see who reacted.
    for user in &users[..2] {
        sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) VALUES($1,$2)")
            .bind(channel_id)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
    }
    let message = persist(&pool, &channel, "alice", Uuid::new_v4(), "react to me")
        .await
        .unwrap();
    let message = message["id"].as_str().unwrap();
    // Only a change to someone else's message refreshes its author's counts.
    let react_as = |token, emoji, active| react(&pool, &channel, message, token, emoji, active);
    assert_eq!(react_as("bob", "👍", true).await.unwrap().1, Some(users[0]));
    assert_eq!(react_as("bob", "👍", true).await.unwrap().1, None);
    assert_eq!(react_as("alice", "🎉", true).await.unwrap().1, None);
    let snapshot = persist_reaction(&pool, &channel, message, "alice", "👍", true)
        .await
        .unwrap();

    let list = reactor_list(&pool, &channel, message, Some(users[2]))
        .await
        .unwrap();
    assert_eq!(list["messageId"], message);
    assert_eq!(list["reactionSeq"], snapshot["seq"]);
    let emoji = |value: &Value| -> Vec<Value> {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["emoji"].clone())
            .collect()
    };
    assert_eq!(emoji(&list["reactions"]), emoji(&snapshot["reactions"]));
    assert_eq!(
        emoji(&snapshot["reactions"]),
        vec![json!("👍"), json!("🎉")]
    );
    let history = history_page(&pool, &channel, None, Some(users[2]))
        .await
        .unwrap();
    assert_eq!(history["messages"][0]["reactions"], snapshot["reactions"]);
    let alice = json!({"id":"alice","username":"alice","displayName":"Alice A","avatarId":100});
    let bob = json!({"id":"bob","username":"bob","displayName":"Bob B","avatarId":101});
    let authors = |list: &Value, wanted: &str| -> Value {
        list["reactions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["emoji"] == wanted)
            .map(|r| r["authors"].clone())
            .unwrap_or(Value::Null)
    };
    assert_eq!(
        authors(&list, "👍"),
        json!([bob, alice]),
        "first reactor first"
    );
    assert_eq!(authors(&list, "🎉"), json!([alice]));

    // Removed reactions stay stored but are no longer listed.
    persist_reaction(&pool, &channel, message, "bob", "👍", false)
        .await
        .unwrap();
    let list = reactor_list(&pool, &channel, message, Some(users[1]))
        .await
        .unwrap();
    assert_eq!(authors(&list, "👍"), json!([alice]));
    assert_eq!(emoji(&list["reactions"]), vec![json!("👍"), json!("🎉")]);

    // Once the whole group disappears, adding it again appends it as a new group.
    persist_reaction(&pool, &channel, message, "alice", "👍", false)
        .await
        .unwrap();
    let snapshot = persist_reaction(&pool, &channel, message, "bob", "👍", true)
        .await
        .unwrap();
    assert_eq!(
        emoji(&snapshot["reactions"]),
        vec![json!("🎉"), json!("👍")]
    );

    for reader in [Some(users[3]), None] {
        assert_eq!(
            reactor_list(&pool, &channel, message, reader)
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
    }
    let other = "reactor-other".to_owned();
    sqlx::query("INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,'other')")
        .bind(&other)
        .bind(space)
        .execute(&pool)
        .await
        .unwrap();
    for (channel, message) in [(channel.as_str(), "absent"), (other.as_str(), message)] {
        assert_eq!(
            reactor_list(&pool, channel, message, Some(users[0]))
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
    }
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL"]
async fn custom_emoji_reactions_carry_their_image_and_outlive_removal(pool: PgPool) {
    let mut users = Vec::new();
    for name in ["alice", "bob", "carol"] {
        let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,$1,$1) RETURNING id")
            .bind(name).fetch_one(&pool).await.unwrap();
        let hash = Sha256::digest(name.as_bytes()).to_vec();
        sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
            .bind(&hash).bind(user).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,name,user_id,account_session_hash) VALUES($1,$2,$1,$3,$2)")
            .bind(name).bind(hash).bind(user).execute(&pool).await.unwrap();
        users.push(user);
    }
    // Alice's emoji lives in "home". The conversation is in "work", where
    // Carol isn't a member of home.
    let mut spaces = Vec::new();
    for (space, members) in [("home", &users[..2]), ("work", &users[..])] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,$1,$2) RETURNING id",
        )
        .bind(space)
        .bind(users[0])
        .fetch_one(&pool)
        .await
        .unwrap();
        for user in members {
            sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
                .bind(id)
                .bind(user)
                .execute(&pool)
                .await
                .unwrap();
        }
        spaces.push(id);
    }
    let home_channel = "home-general".to_owned();
    let home_channel_id: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,'general') RETURNING id")
        .bind(&home_channel).bind(spaces[0]).fetch_one(&pool).await.unwrap();
    for user in &users[..2] {
        sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) VALUES($1,$2)")
            .bind(home_channel_id)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
    }
    let channel = "work-general".to_owned();
    let channel_id: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,'general') RETURNING id")
        .bind(&channel).bind(spaces[1]).fetch_one(&pool).await.unwrap();
    for user in &users {
        sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) VALUES($1,$2)")
            .bind(channel_id)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO public.assets(external_id,owner_id,purpose,space_id,kind,content_type,filename,byte_size,uploaded_at)
                 VALUES('PPPPPPPPPPPPPPPPPPPP',$1,'emoji',$2,'image','image/gif','emoji.gif',100,now())")
        .bind(users[0]).bind(spaces[0]).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.space_emojis(external_id,space_id,asset_id,name,created_by) VALUES('parrot000001',$1,'PPPPPPPPPPPPPPPPPPPP','parrot',$2)")
        .bind(spaces[0]).bind(users[0]).execute(&pool).await.unwrap();
    let parrot = "custom:parrot000001";
    let home_message = persist(&pool, &home_channel, "alice", Uuid::new_v4(), "at home")
        .await
        .unwrap();
    let home_message = home_message["id"].as_str().unwrap();
    let message = persist(&pool, &channel, "alice", Uuid::new_v4(), "react to me")
        .await
        .unwrap();
    let message = message["id"].as_str().unwrap();
    let code = |result: Result<Value, ApiError>| result.unwrap_err().code;

    // Sharing is off by default: Bob can start a reaction in home, but not in work.
    let home_snapshot = persist_reaction(&pool, &home_channel, home_message, "bob", parrot, true)
        .await
        .unwrap();
    assert_eq!(home_snapshot["reactions"][0]["authorIds"], json!(["bob"]));
    assert_eq!(
        code(persist_reaction(&pool, &channel, message, "bob", parrot, true).await),
        Some("emoji_unavailable")
    );
    // Carol can't start a reaction with an emoji from a space she isn't in,
    // nor anyone with an emoji that doesn't exist.
    assert_eq!(
        code(persist_reaction(&pool, &channel, message, "carol", parrot, true).await),
        Some("emoji_unavailable")
    );
    assert_eq!(
        code(
            persist_reaction(
                &pool,
                &channel,
                message,
                "alice",
                "custom:missing00001",
                true
            )
            .await
        ),
        Some("emoji_unavailable")
    );
    // Turning sharing on lets members start reactions with it in other spaces too.
    sqlx::query("UPDATE public.spaces SET emoji_sharing=true WHERE id=$1")
        .bind(spaces[0])
        .execute(&pool)
        .await
        .unwrap();
    // Carol still isn't a member of home, so she can't start it.
    assert_eq!(
        code(persist_reaction(&pool, &channel, message, "carol", parrot, true).await),
        Some("emoji_unavailable")
    );
    // Its members can, anywhere; the snapshot carries the name and image.
    let snapshot = persist_reaction(&pool, &channel, message, "bob", parrot, true)
        .await
        .unwrap();
    let custom = json!({"id":"parrot000001","name":"parrot","emojiAsset":"PPPPPPPPPPPPPPPPPPPP"});
    assert_eq!(
        snapshot["reactions"],
        json!([{"emoji":parrot,"authorIds":["bob"],"custom":custom}])
    );
    // Once someone used it, anyone who can react may join in.
    let snapshot = persist_reaction(&pool, &channel, message, "carol", parrot, true)
        .await
        .unwrap();
    assert_eq!(
        snapshot["reactions"][0]["authorIds"],
        json!(["bob", "carol"])
    );
    // Turning sharing back off blocks new outside reactions, while existing
    // outside reactions remain and can still be joined or left.
    sqlx::query("UPDATE public.spaces SET emoji_sharing=false WHERE id=$1")
        .bind(spaces[0])
        .execute(&pool)
        .await
        .unwrap();
    let other_while_off = persist(&pool, &channel, "alice", Uuid::new_v4(), "while off")
        .await
        .unwrap();
    assert_eq!(
        code(
            persist_reaction(
                &pool,
                &channel,
                other_while_off["id"].as_str().unwrap(),
                "bob",
                parrot,
                true
            )
            .await
        ),
        Some("emoji_unavailable")
    );
    let snapshot = persist_reaction(&pool, &channel, message, "alice", parrot, true)
        .await
        .unwrap();
    assert_eq!(
        snapshot["reactions"][0]["authorIds"],
        json!(["alice", "bob", "carol"])
    );
    let snapshot = persist_reaction(&pool, &channel, message, "alice", parrot, false)
        .await
        .unwrap();
    assert_eq!(
        snapshot["reactions"][0]["authorIds"],
        json!(["bob", "carol"])
    );
    // Re-enable sharing so the deleted-emoji assertion below tests deletion itself.
    sqlx::query("UPDATE public.spaces SET emoji_sharing=true WHERE id=$1")
        .bind(spaces[0])
        .execute(&pool)
        .await
        .unwrap();
    let snapshot = persist_reaction(&pool, &channel, message, "alice", "👍", true)
        .await
        .unwrap();
    assert_eq!(
        snapshot["reactions"][1],
        json!({"emoji":"👍","authorIds":["alice"]})
    );
    let history = history_page(&pool, &channel, None, Some(users[2]))
        .await
        .unwrap();
    assert_eq!(history["messages"][0]["reactions"], snapshot["reactions"]);
    let list = reactor_list(&pool, &channel, message, Some(users[2]))
        .await
        .unwrap();
    assert_eq!(list["reactions"][0]["custom"], custom);
    assert!(list["reactions"][1].get("custom").is_none());

    // A removed emoji stays on the reaction and can still be left or joined,
    // but no new reaction can start with it.
    sqlx::query("UPDATE public.space_emojis SET deleted_at=now()")
        .execute(&pool)
        .await
        .unwrap();
    let other = persist(&pool, &channel, "alice", Uuid::new_v4(), "another")
        .await
        .unwrap();
    let other = other["id"].as_str().unwrap();
    assert_eq!(
        code(persist_reaction(&pool, &channel, other, "bob", parrot, true).await),
        Some("emoji_unavailable")
    );
    let snapshot = persist_reaction(&pool, &channel, message, "carol", parrot, false)
        .await
        .unwrap();
    assert_eq!(snapshot["reactions"][0]["authorIds"], json!(["bob"]));
    let snapshot = persist_reaction(&pool, &channel, message, "alice", parrot, true)
        .await
        .unwrap();
    assert_eq!(
        snapshot["reactions"][0]["authorIds"],
        json!(["alice", "bob"])
    );
    assert_eq!(snapshot["reactions"][0]["custom"], custom);

    // Quick reactions are standard emoji only.
    let mut connection = pool.acquire().await.unwrap();
    let quick = crate::accounts::quick_reactions(&mut connection, users[1])
        .await
        .unwrap();
    assert_eq!(quick, ["👍", "❤️", "😂"]);
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL"]
async fn direct_reactions_require_participants_and_preserve_history_sequences(pool: PgPool) {
    let mut users = Vec::new();
    for name in ["alice", "bob", "outsider"] {
        let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,$1,$1) RETURNING id")
            .bind(name).fetch_one(&pool).await.unwrap();
        let hash = Sha256::digest(name.as_bytes()).to_vec();
        sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
            .bind(&hash).bind(user).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,name,user_id,account_session_hash) VALUES($1,$2,$1,$3,$2)")
            .bind(name).bind(hash).bind(user).execute(&pool).await.unwrap();
        users.push(user);
    }
    let channel = "reaction-dm".to_owned();
    let channel_id: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,name,private) VALUES($1,'direct',true) RETURNING id")
        .bind(&channel).fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.direct_conversations(channel_id,low_user_id,high_user_id) VALUES($1,$2,$3)")
        .bind(channel_id).bind(users[0]).bind(users[1]).execute(&pool).await.unwrap();
    let original = persist(
        &pool,
        &channel,
        "alice",
        Uuid::new_v4(),
        "DM reaction target",
    )
    .await
    .unwrap();
    let message = original["id"].as_str().unwrap();
    let added = persist_reaction(&pool, &channel, message, "bob", "🎉", true)
        .await
        .unwrap();
    assert_eq!(added["seq"], "2");
    assert_eq!(
        added["reactions"],
        json!([{"emoji":"🎉","authorIds":["bob"]}])
    );
    assert_eq!(
        persist_reaction(&pool, &channel, message, "bob", "🎉", true)
            .await
            .unwrap(),
        added,
        "no-op returns the same snapshot without another event",
    );
    for active in [true, false] {
        assert_eq!(
            persist_reaction(&pool, &channel, message, "outsider", "🎉", active)
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND,
        );
    }
    let history = history_page(&pool, &channel, None, Some(users[0]))
        .await
        .unwrap();
    assert_eq!(history["channel"]["direct"], true);
    assert_eq!(history["channel"]["name"], "bob");
    assert_eq!(history["cursor"], "2");
    assert_eq!(history["messages"][0]["seq"], "1");
    assert_eq!(history["messages"][0]["reactionSeq"], "2");
    assert_eq!(history["messages"][0]["reactions"], added["reactions"]);
    for reader in [None, Some(users[2])] {
        assert_eq!(
            history_page(&pool, &channel, None, reader)
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
    }
    let removed = persist_reaction(&pool, &channel, message, "bob", "🎉", false)
        .await
        .unwrap();
    assert_eq!(removed["seq"], "3");
    assert_eq!(removed["reactions"], json!([]));
    // The removed reaction stops counting but its record is retained.
    let (head, events, activity, reactions, retained): (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT last_seq,
            (SELECT count(*) FROM public.channel_events WHERE channel_id=c.id),
            (SELECT count(*) FROM public.message_reaction_activity),
            (SELECT count(*) FROM public.message_reactions WHERE deleted_at IS NULL),
            (SELECT count(*) FROM public.message_reactions)
         FROM public.channels c WHERE external_id=$1",
    )
    .bind(&channel)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (head, events, activity, reactions, retained),
        (3, 3, 2, 0, 1)
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM public.channel_joins")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0,
        "DMs do not require space-channel joins"
    );
    sqlx::query("UPDATE public.users SET deleted_at=now() WHERE id=$1")
        .bind(users[0])
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        persist_reaction(&pool, &channel, message, "bob", "🎉", false)
            .await
            .unwrap_err()
            .status,
        StatusCode::NOT_FOUND,
        "even no-ops require two active participants"
    );
    assert_eq!(
        history_page(&pool, &channel, None, Some(users[1]))
            .await
            .unwrap_err()
            .status,
        StatusCode::NOT_FOUND
    );
}

use crate::gateway::testing::{Socket, chat_revoked, chat_socket};
async fn event(socket: &mut Socket) -> Value {
    crate::gateway::testing::chat_event(socket, Duration::from_secs(6)).await
}

async fn typing_command(
    app: &Router,
    channel: &str,
    token: Option<&str>,
    body: Value,
) -> StatusCode {
    let mut request = axum::http::Request::builder()
        .method("POST")
        .uri(format!("/api/chat/channels/{channel}/typing"))
        .header("content-type", "application/json");
    if let Some(token) = token {
        request = request.header("x-caper-chat-token", token);
    }
    app.clone()
        .oneshot(
            request
                .body(axum::body::Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap()
        .status()
}

#[tokio::test]
#[ignore = "requires disposable loopback CHAT_TEST_DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn durable_account_delivery_replay_handoff_and_demo_retirement() {
    let url = std::env::var("CHAT_TEST_DATABASE_URL").expect("disposable test database required");
    let options = PgConnectOptions::from_str(&url).unwrap();
    assert!(matches!(options.get_host(), "127.0.0.1" | "localhost"));
    let mut admin = sqlx::PgConnection::connect_with(&options).await.unwrap();
    let database = format!("chat_test_{}", Uuid::new_v4().simple());
    admin
        .execute(sqlx::AssertSqlSafe(format!("CREATE DATABASE {database}")))
        .await
        .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect_with(options.database(&database))
        .await
        .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    seed(&pool).await.unwrap();
    seed(&pool).await.unwrap();
    let user_external = random_id(12);
    let user: i64 = sqlx::query_scalar("INSERT INTO public.users (external_id, display_name, username, avatar_id) VALUES ($1,'Account Name','chat_test',255) RETURNING id")
        .bind(&user_external).fetch_one(&pool).await.unwrap();
    let account_cookie = "durable-account-cookie";
    let account_hash = Sha256::digest(account_cookie.as_bytes()).to_vec();
    sqlx::query("INSERT INTO public.account_sessions (token_hash,user_id,expires_at) VALUES ($1,$2,now()+interval '1 day')")
        .bind(&account_hash).bind(user).execute(&pool).await.unwrap();
    let space_id: i64 = sqlx::query_scalar("INSERT INTO public.spaces (external_id,name,owner_id) VALUES ($1,'Account space',$2) RETURNING id")
        .bind(random_id(12)).bind(user).fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.space_members (space_id,user_id) VALUES ($1,$2)")
        .bind(space_id)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    let channel = random_id(12);
    sqlx::query("INSERT INTO public.channels (external_id,space_id,name) VALUES ($1,$2,'general')")
        .bind(&channel)
        .bind(space_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) SELECT id,$2 FROM public.channels WHERE external_id=$1")
        .bind(&channel).bind(user).execute(&pool).await.unwrap();
    assert_eq!(channel.len(), 12);
    let seeded_name: String =
        sqlx::query_scalar("SELECT name FROM public.channels WHERE external_id=$1")
            .bind(&channel)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(seeded_name, "general");
    assert_eq!(
        history_page(&pool, &channel, None, Some(user))
            .await
            .unwrap()["channel"]["name"],
        "general"
    );
    let token = "test-account-capability";
    sqlx::query("INSERT INTO public.chat_sessions (external_id, token_hash, name, user_id, account_session_hash) VALUES ($1,$2,'Account Name',$3,$4)").bind(random_id(12)).bind(Sha256::digest(token.as_bytes()).as_slice()).bind(user).bind(&account_hash).execute(&pool).await.unwrap();
    assert_eq!(
        persist(&pool, &channel, "wrong", Uuid::new_v4(), "no")
            .await
            .unwrap_err()
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        persist(&pool, "unknown", token, Uuid::new_v4(), "no")
            .await
            .unwrap_err()
            .status,
        StatusCode::NOT_FOUND
    );
    let id = Uuid::new_v4();
    let (one, retry) = tokio::join!(
        persist(&pool, &channel, token, id, "one"),
        persist(&pool, &channel, token, id, "one")
    );
    let one = one.unwrap();
    assert_eq!(one, retry.unwrap());
    assert_eq!(one["author"]["avatarId"], 255);
    assert_eq!(one["seq"], "1");
    assert_eq!(one["id"].as_str().unwrap().len(), 15);
    assert_eq!(
        persist(&pool, &channel, token, id, "changed")
            .await
            .unwrap_err()
            .status,
        StatusCode::CONFLICT
    );
    // An outbox failure must roll back both the message and sequence.
    pool.execute("ALTER TABLE public.channel_events ADD CONSTRAINT reject_next CHECK (seq < 2)")
        .await
        .unwrap();
    assert!(
        persist(&pool, &channel, token, Uuid::new_v4(), "rollback")
            .await
            .is_err()
    );
    pool.execute("ALTER TABLE public.channel_events DROP CONSTRAINT reject_next")
        .await
        .unwrap();
    assert_eq!(
        history_page(&pool, &channel, None, Some(user))
            .await
            .unwrap()["cursor"],
        "1"
    );
    let (two, three) = tokio::join!(
        persist(&pool, &channel, token, Uuid::new_v4(), "two"),
        persist(&pool, &channel, token, Uuid::new_v4(), "three")
    );
    let mut positions = [
        two.unwrap()["seq"].as_str().unwrap().to_owned(),
        three.unwrap()["seq"].as_str().unwrap().to_owned(),
    ];
    positions.sort();
    assert_eq!(positions, ["2", "3"]);
    // Simulate history/outbox written before avatars existed. Reads and replay
    // must use the saved profile without rewriting those persisted snapshots.
    pool.execute("UPDATE public.messages SET payload = payload #- '{author,avatarId}'")
        .await
        .unwrap();
    pool.execute(
        "UPDATE public.channel_events SET payload = payload #- '{message,author,avatarId}'",
    )
    .await
    .unwrap();
    let history = history_page(&pool, &channel, Some(3), Some(user))
        .await
        .unwrap();
    assert_eq!(history["messages"].as_array().unwrap().len(), 2);
    assert_eq!(history["messages"][0]["seq"], "1");
    assert_eq!(history["messages"][1]["seq"], "2");
    assert_eq!(history["messages"][0]["author"]["avatarId"], 255);
    assert_eq!(history["messages"][1]["author"]["avatarId"], 255);

    let broker_url = std::env::var("CHAT_TEST_VALKEY_URL").expect("disposable broker required");
    let broker = redis::Client::open(broker_url).unwrap();
    let chat = Chat::new(pool.clone(), broker);
    let mut state = AppState::new(
        crate::Config::test(false),
        Arc::new(crate::Cloudflare::new()),
    );
    state.chat = Some(chat.clone());
    let app = crate::app(state);
    assert_eq!(
        typing_command(&app, &channel, None, json!({"typing":true})).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        typing_command(&app, &channel, Some("wrong"), json!({"typing":true})).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        typing_command(
            &app,
            &channel,
            Some(token),
            json!({"typing":true,"text":"never accept drafts"})
        )
        .await,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    // Simulate broker outage: durable send already succeeded; outbox remains pending.
    let down = Chat::new(
        pool.clone(),
        redis::Client::open("redis://127.0.0.1:1").unwrap(),
    );
    assert!(publish_pending(&down).await.is_err());
    let pending: i64 =
        sqlx::query_scalar("SELECT count(*) FROM public.channel_events WHERE published_at IS NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(pending, 3);
    // One slow publisher must not block other replicas. Hold the first row as
    // another worker would, then exercise the real publisher on the remaining
    // rows. A blocking FOR UPDATE or global publisher lock fails this check.
    let mut claimed = pool.begin().await.unwrap();
    sqlx::query("SELECT seq FROM public.channel_events WHERE seq=1 FOR UPDATE")
        .fetch_all(&mut *claimed)
        .await
        .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(3), publish_pending(&chat))
            .await
            .expect("publisher blocked behind another claim")
            .unwrap()
    );
    let published: Vec<i64> = sqlx::query_scalar(
        "SELECT seq FROM public.channel_events WHERE published_at IS NOT NULL ORDER BY seq",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(published, [2, 3]);
    claimed.rollback().await.unwrap();
    assert!(publish_pending(&chat).await.unwrap());
    assert!(!publish_pending(&chat).await.unwrap());
    pool.execute("UPDATE public.channel_events SET published_at = NULL")
        .await
        .unwrap();
    let old = crate::gateway::Gateway::new(chat.clone());
    let replacement = crate::gateway::Gateway::new(chat.clone());
    old.start();
    replacement.start();
    let old_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let new_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let old_address = old_listener.local_addr().unwrap();
    let new_address = new_listener.local_addr().unwrap();
    let old_server =
        tokio::spawn(axum::serve(old_listener, crate::gateway::router(old.clone())).into_future());
    let new_server = tokio::spawn(
        axum::serve(new_listener, crate::gateway::router(replacement.clone())).into_future(),
    );
    let mut socket = chat_socket(old_address, account_cookie, &channel, "0")
        .await
        .unwrap();
    for seq in ["1", "2", "3"] {
        let replayed = event(&mut socket).await;
        assert_eq!(replayed["seq"], seq);
        assert_eq!(replayed["message"]["author"]["avatarId"], 255);
    }
    assert_eq!(
        event(&mut socket).await,
        json!({"type":"ready","cursor":"3"})
    );
    // Real broker fanout reaches both gateways, without persisting presence.
    tokio::time::timeout(Duration::from_secs(5), async {
        for address in [old_address, new_address] {
            while crate::test_http_client()
                .get(format!("http://{address}/readyz"))
                .send()
                .await
                .unwrap()
                .status()
                != StatusCode::NO_CONTENT
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    })
    .await
    .unwrap();
    let mut typing_old = chat_socket(old_address, account_cookie, &channel, "3")
        .await
        .unwrap();
    let mut typing_new = chat_socket(new_address, account_cookie, &channel, "3")
        .await
        .unwrap();
    assert_eq!(event(&mut typing_old).await["cursor"], "3");
    assert_eq!(event(&mut typing_new).await["cursor"], "3");
    assert_eq!(
        typing_command(&app, &channel, Some(token), json!({"typing":true})).await,
        StatusCode::NO_CONTENT
    );
    let started = event(&mut typing_old).await;
    assert_eq!(event(&mut typing_new).await, started);
    assert_eq!(started["type"], "typing.updated");
    assert_eq!(started["typing"], true);
    assert_eq!(started["author"], one["author"]);
    assert!(started.get("seq").is_none());
    assert_eq!(
        typing_command(&app, &channel, Some(token), json!({"typing":false})).await,
        StatusCode::NO_CONTENT
    );
    let stopped = event(&mut typing_new).await;
    assert_eq!(event(&mut typing_old).await, stopped);
    assert_eq!(stopped["typing"], false);
    assert!(
        cursor(stopped["revision"].as_str().unwrap()).unwrap()
            > cursor(started["revision"].as_str().unwrap()).unwrap()
    );
    // A personal typing status rides along on the author.
    sqlx::query(
        "UPDATE public.users SET typing_emojis='{🦆,💯}', typing_verb='yapping' WHERE id=$1",
    )
    .bind(user)
    .execute(&pool)
    .await
    .unwrap();
    for typing in [true, false] {
        assert_eq!(
            typing_command(&app, &channel, Some(token), json!({"typing":typing})).await,
            StatusCode::NO_CONTENT
        );
        let update = event(&mut typing_old).await;
        assert_eq!(event(&mut typing_new).await, update);
        assert_eq!(update["typing"], typing);
        assert_eq!(
            update["author"]["typingStatus"],
            json!({"emojis":["🦆","💯"],"verb":"yapping"})
        );
    }
    assert_eq!(
        typing_command(&app, &channel, Some(token), json!({"typing":true})).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        history_page(&pool, &channel, None, Some(user))
            .await
            .unwrap()["cursor"],
        "3"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM public.channel_events")
            .fetch_one(&pool)
            .await
            .unwrap(),
        3
    );
    typing_old.close(None).await.unwrap();
    typing_new.close(None).await.unwrap();
    // Every chat subscription carries typing, without advancing its cursor.
    for typing in [true, false, true, false] {
        let update = event(&mut socket).await;
        assert_eq!(update["type"], "typing.updated");
        assert_eq!(update["typing"], typing);
    }
    // Mark-published state may be lost after broker delivery. Replay/republication
    // must not duplicate already sent events on an existing socket.
    assert!(publish_pending(&chat).await.unwrap());
    pool.execute("UPDATE public.channel_events SET published_at = NULL")
        .await
        .unwrap();
    assert!(publish_pending(&chat).await.unwrap());
    let fourth = persist(
        &pool,
        &channel,
        token,
        Uuid::new_v4(),
        "four, without publisher wakeup",
    )
    .await
    .unwrap();
    // No publish call: periodic authoritative head repair must deliver the final
    // missed message even without any later message to expose the gap. The
    // gateway reads channel heads every 15 seconds, so allow a full interval
    // plus slack.
    let repaired = crate::gateway::testing::chat_event(&mut socket, Duration::from_secs(20)).await;
    assert_eq!(repaired["message"], fourth);
    assert_eq!(event(&mut socket).await["type"], "ready");
    old.begin_shutdown();
    assert_eq!(event(&mut socket).await["type"], "migrating");
    let mut next = chat_socket(new_address, account_cookie, &channel, "3")
        .await
        .unwrap();
    assert_eq!(event(&mut next).await["seq"], "4");
    assert_eq!(event(&mut next).await["cursor"], "4");
    let fifth = persist(&pool, &channel, token, Uuid::new_v4(), "during overlap")
        .await
        .unwrap();
    publish_pending(&chat).await.unwrap();
    assert_eq!(event(&mut socket).await["message"], fifth);
    assert_eq!(event(&mut next).await["message"], fifth);
    assert!(
        chat_socket(old_address, account_cookie, &channel, "5")
            .await
            .is_err()
    );
    socket.close(None).await.unwrap();
    // Explicitly reject an impossible cursor; never pretend missing history was read.
    let mut invalid = chat_socket(new_address, account_cookie, &channel, "999")
        .await
        .unwrap();
    assert_eq!(event(&mut invalid).await["type"], "resync_required");
    assert_eq!(event(&mut invalid).await["type"], "error");
    next.close(None).await.unwrap();

    let demo_channel: String = sqlx::query_scalar("SELECT c.external_id FROM public.channels c JOIN public.spaces s ON s.id=c.space_id WHERE s.demo")
        .fetch_one(&pool).await.unwrap();
    let demo_space: i64 =
        sqlx::query_scalar("SELECT space_id FROM public.channels WHERE external_id=$1")
            .bind(&demo_channel)
            .fetch_one(&pool)
            .await
            .unwrap();
    sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
        .bind(demo_space)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    // Signed-out sockets are refused outright; the retired demo is refused
    // even to its members.
    assert!(
        tokio_tungstenite::connect_async(format!("ws://{new_address}/api/chat/events"))
            .await
            .is_err()
    );
    let mut demo = chat_socket(new_address, account_cookie, &demo_channel, "0")
        .await
        .unwrap();
    assert_eq!(event(&mut demo).await["status"], 404);
    // The retired one-channel-per-socket protocol is refused before any work,
    // even for a signed-in member of the channel.
    let mut retired = format!("ws://{new_address}/api/chat/events?channelId={channel}&after=0")
        .into_client_request()
        .unwrap();
    retired.headers_mut().insert(
        "cookie",
        format!("caper_session={account_cookie}").parse().unwrap(),
    );
    match tokio_tungstenite::connect_async(retired).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(response)) => {
            assert_eq!(response.status(), StatusCode::GONE)
        }
        other => panic!("retired protocol was not refused: {other:?}"),
    }
    old_server.abort();
    new_server.abort();

    // Renewing an account chat credential must not turn a retry into a second message:
    // the same user and content returns the original message; different content conflicts.
    let other_token = "another-account-chat-token";
    sqlx::query("INSERT INTO public.chat_sessions (external_id, token_hash, name, user_id, account_session_hash) VALUES ($1,$2,'Account Name',$3,$4)")
        .bind(random_id(12)).bind(Sha256::digest(other_token.as_bytes()).as_slice()).bind(user).bind(&account_hash).execute(&pool).await.unwrap();
    let retried = persist(&pool, &channel, other_token, id, "one")
        .await
        .unwrap();
    assert_eq!(retried["seq"], "1");
    assert_eq!(retried["content"]["text"], "one");
    assert_eq!(
        persist(&pool, &channel, other_token, id, "different")
            .await
            .unwrap_err()
            .status,
        StatusCode::CONFLICT
    );
    // A signed-in chat capability cannot outlive logout of its parent session.
    let logout_user: i64 = sqlx::query_scalar("INSERT INTO public.users (external_id, display_name, username) VALUES ($1,'Logout Account','chat_logout') RETURNING id")
        .bind(random_id(12)).fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.account_sessions (token_hash,user_id,expires_at) VALUES ($1,$2,now()+interval '1 day')")
        .bind(b"parent-session".as_slice()).bind(logout_user).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.space_members (space_id,user_id) VALUES ($1,$2)")
        .bind(space_id)
        .bind(logout_user)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) SELECT id,$2 FROM public.channels WHERE external_id=$1")
        .bind(&channel)
        .bind(logout_user)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO public.chat_sessions (external_id, token_hash, name, user_id, account_session_hash) VALUES ($1,$2,'Not authoritative',$3,$4)")
        .bind(random_id(12)).bind(Sha256::digest(b"account-chat").as_slice()).bind(logout_user).bind(b"parent-session".as_slice()).execute(&pool).await.unwrap();
    let account_message = persist(&pool, &channel, "account-chat", Uuid::new_v4(), "signed in")
        .await
        .unwrap();
    assert_eq!(account_message["author"]["name"], "Logout Account");
    assert_eq!(account_message["author"]["isGuest"], false);
    assert_eq!(
        typing_command(&app, &channel, Some("account-chat"), json!({"typing":true})).await,
        StatusCode::NO_CONTENT
    );
    sqlx::query("UPDATE public.account_sessions SET revoked_at = now() WHERE user_id = $1")
        .bind(logout_user)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        persist(
            &pool,
            &channel,
            "account-chat",
            Uuid::new_v4(),
            "after logout"
        )
        .await
        .unwrap_err()
        .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        typing_command(&app, &channel, Some("account-chat"), json!({"typing":true})).await,
        StatusCode::UNAUTHORIZED
    );
    // Boundary: 30 new sends/minute per account; an already committed retry still
    // succeeds at the limit and does not consume another rate-limit slot.
    for index in 5..30 {
        persist(
            &pool,
            &channel,
            token,
            Uuid::new_v4(),
            &format!("rate {index}"),
        )
        .await
        .unwrap();
    }
    assert_eq!(
        persist(&pool, &channel, token, Uuid::new_v4(), "over limit")
            .await
            .unwrap_err()
            .status,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        persist(&pool, &channel, token, id, "one").await.unwrap(),
        one
    );
    // Another chat session of the same account shares that budget.
    assert_eq!(
        persist(&pool, &channel, other_token, Uuid::new_v4(), "over limit")
            .await
            .unwrap_err()
            .status,
        StatusCode::TOO_MANY_REQUESTS
    );
    sqlx::query("UPDATE public.messages SET created_at = created_at - interval '1 minute' WHERE channel_id = (SELECT id FROM public.channels WHERE external_id = $1)")
        .bind(&channel)
        .execute(&pool)
        .await
        .unwrap();
    for index in 0..22 {
        persist(
            &pool,
            &channel,
            other_token,
            Uuid::new_v4(),
            &format!("history {index}"),
        )
        .await
        .unwrap();
    }
    let latest = history_page(&pool, &channel, None, Some(user))
        .await
        .unwrap();
    assert_eq!(latest["messages"].as_array().unwrap().len(), 50);
    assert_eq!(latest["messages"][0]["seq"], "4");
    assert_eq!(latest["cursor"], "53");
    assert_eq!(latest["hasMore"], true);
    let older = history_page(&pool, &channel, Some(4), Some(user))
        .await
        .unwrap();
    assert_eq!(older["messages"].as_array().unwrap().len(), 3);
    assert_eq!(older["hasMore"], false);
    // Existing non-demo channels must be denied, not just unknown identifiers.
    let owner: i64 = sqlx::query_scalar("INSERT INTO public.users (external_id,username,display_name) VALUES($1,'private_owner','Private Owner') RETURNING id")
    .bind(random_id(12)).fetch_one(&pool).await.unwrap();
    let private_space: i64 = sqlx::query_scalar(
        "INSERT INTO public.spaces (external_id,name,owner_id) VALUES ($1,'Private',$2) RETURNING id",
    )
    .bind(random_id(12)).bind(owner)
    .fetch_one(&pool)
    .await
    .unwrap();
    let private_channel = random_id(12);
    sqlx::query("INSERT INTO public.channels (external_id,space_id,name) VALUES ($1,$2,'General')")
        .bind(&private_channel)
        .bind(private_space)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        channel_access(&pool, &private_channel, None)
            .await
            .unwrap_err()
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        typing_command(&app, &private_channel, Some(token), json!({"typing":true})).await,
        StatusCode::NOT_FOUND
    );
    // Existing deployments retain their original row/ID and demo data, but no
    // principal can regain access to it through a membership grant.
    sqlx::query("UPDATE public.channels SET name='General' WHERE external_id=$1")
        .bind(&channel)
        .execute(&pool)
        .await
        .unwrap();
    seed(&pool).await.unwrap();
    let demo_channels: i64 = sqlx::query_scalar("SELECT count(*) FROM public.channels c JOIN public.spaces s ON s.id=c.space_id WHERE s.demo")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(demo_channels, 1);
    for principal in [None, Some(user)] {
        assert_eq!(
            history_page(&pool, &demo_channel, None, principal)
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
    }
    let guest_token = "retired-demo-guest";
    sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,name) VALUES($1,$2,'Retired guest')")
        .bind(random_id(12)).bind(Sha256::digest(guest_token.as_bytes()).as_slice()).execute(&pool).await.unwrap();
    for denied_token in [guest_token, token] {
        assert_eq!(
            persist(&pool, &demo_channel, denied_token, Uuid::new_v4(), "denied")
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            typing_command(
                &app,
                &demo_channel,
                Some(denied_token),
                json!({"typing":true})
            )
            .await,
            StatusCode::NOT_FOUND
        );
    }
    assert_eq!(
        typing_command(&app, &demo_channel, None, json!({"typing":true})).await,
        StatusCode::UNAUTHORIZED
    );
    let guest_session = axum::http::Request::builder()
        .method("POST")
        .uri("/api/chat/session")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(r#"{"name":"Guest"}"#))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(guest_session).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        history_page(&pool, &channel, None, Some(user))
            .await
            .unwrap()["channel"]["name"],
        "general"
    );
    assert_eq!(
        persist(&pool, &channel, token, id, "one").await.unwrap(),
        one
    );
    sqlx::query("UPDATE public.chat_sessions SET expires_at = now() - interval '1 second' WHERE token_hash = $1")
        .bind(Sha256::digest(token.as_bytes()).as_slice()).execute(&pool).await.unwrap();
    assert_eq!(
        typing_command(&app, &channel, Some(token), json!({"typing":true})).await,
        StatusCode::UNAUTHORIZED
    );
    pool.close().await;
    admin
        .execute(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE {database} WITH (FORCE)"
        )))
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires disposable loopback CHAT_TEST_DATABASE_URL and CHAT_TEST_VALKEY_URL"]
async fn account_channels_isolate_sequences_and_gateway_revokes_live_access() {
    let url = std::env::var("CHAT_TEST_DATABASE_URL").expect("disposable test database required");
    let options = PgConnectOptions::from_str(&url).unwrap();
    assert!(matches!(options.get_host(), "127.0.0.1" | "localhost"));
    let mut admin = sqlx::PgConnection::connect_with(&options).await.unwrap();
    let database = format!("chat_auth_test_{}", Uuid::new_v4().simple());
    admin
        .execute(sqlx::AssertSqlSafe(format!("CREATE DATABASE {database}")))
        .await
        .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect_with(options.database(&database))
        .await
        .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    seed(&pool).await.unwrap();

    let owner: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,'owner','Owner') RETURNING id")
        .bind(random_id(12)).fetch_one(&pool).await.unwrap();
    let member_external = random_id(12);
    let member: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,'member','Member') RETURNING id")
        .bind(&member_external).fetch_one(&pool).await.unwrap();
    let outsider: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,'outsider','Outsider') RETURNING id")
        .bind(random_id(12)).fetch_one(&pool).await.unwrap();
    let space = random_id(12);
    let space_id: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,'Account space',$2) RETURNING id")
        .bind(&space).bind(owner).fetch_one(&pool).await.unwrap();
    for user in [owner, member, outsider] {
        sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
            .bind(space_id)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
    }
    let first = random_id(12);
    let second = random_id(12);
    let public = random_id(12);
    let first_id: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name,private) VALUES($1,$2,'first',true) RETURNING id")
        .bind(&first).bind(space_id).fetch_one(&pool).await.unwrap();
    let second_id: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name,private) VALUES($1,$2,'second',true) RETURNING id")
        .bind(&second).bind(space_id).fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,'public')")
        .bind(&public)
        .bind(space_id)
        .execute(&pool)
        .await
        .unwrap();
    for channel in [first_id, second_id] {
        sqlx::query("INSERT INTO public.channel_members(channel_id,user_id) VALUES($1,$2)")
            .bind(channel)
            .bind(member)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) VALUES($1,$2)")
            .bind(channel)
            .bind(member)
            .execute(&pool)
            .await
            .unwrap();
    }

    let cookie = "member-account-cookie";
    let account_hash = Sha256::digest(cookie.as_bytes()).to_vec();
    sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
        .bind(&account_hash).bind(member).execute(&pool).await.unwrap();
    let chat_token = "member-chat-token";
    sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,user_id,name,account_session_hash) VALUES($1,$2,$3,'Member',$4)")
        .bind(random_id(12)).bind(Sha256::digest(chat_token.as_bytes()).as_slice()).bind(member).bind(&account_hash).execute(&pool).await.unwrap();
    let outsider_cookie = "outsider-account-cookie";
    let outsider_hash = Sha256::digest(outsider_cookie.as_bytes()).to_vec();
    sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
        .bind(&outsider_hash).bind(outsider).execute(&pool).await.unwrap();
    let outsider_chat = "outsider-chat-token";
    sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,user_id,name,account_session_hash) VALUES($1,$2,$3,'Outsider',$4)")
        .bind(random_id(12)).bind(Sha256::digest(outsider_chat.as_bytes()).as_slice()).bind(outsider).bind(&outsider_hash).execute(&pool).await.unwrap();
    let guest = "non-demo-guest";
    sqlx::query(
        "INSERT INTO public.chat_sessions(external_id,token_hash,name) VALUES($1,$2,'Guest')",
    )
    .bind(random_id(12))
    .bind(Sha256::digest(guest.as_bytes()).as_slice())
    .execute(&pool)
    .await
    .unwrap();

    let first_message = persist(&pool, &first, chat_token, Uuid::new_v4(), "first channel")
        .await
        .unwrap();
    let second_message = persist(&pool, &second, chat_token, Uuid::new_v4(), "second channel")
        .await
        .unwrap();
    assert_eq!(first_message["seq"], "1");
    assert_eq!(second_message["seq"], "1");
    assert!(
        history_page(&pool, &public, None, Some(member))
            .await
            .is_ok(),
        "public preview can read without joining"
    );
    assert_eq!(
        persist(
            &pool,
            &public,
            chat_token,
            Uuid::new_v4(),
            "preview cannot send"
        )
        .await
        .unwrap_err()
        .status,
        StatusCode::NOT_FOUND
    );
    sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) SELECT id,$2 FROM public.channels WHERE external_id=$1")
        .bind(&public).bind(member).execute(&pool).await.unwrap();
    assert_eq!(
        persist(
            &pool,
            &public,
            chat_token,
            Uuid::new_v4(),
            "explicitly joined"
        )
        .await
        .unwrap()["seq"],
        "1"
    );
    sqlx::query("UPDATE public.channel_joins SET deleted_at=now() WHERE channel_id=(SELECT id FROM public.channels WHERE external_id=$1) AND user_id=$2 AND deleted_at IS NULL")
        .bind(&public).bind(member).execute(&pool).await.unwrap();
    assert!(
        history_page(&pool, &public, None, Some(member))
            .await
            .is_ok(),
        "leaving public retains preview access"
    );
    assert_eq!(
        persist(
            &pool,
            &public,
            chat_token,
            Uuid::new_v4(),
            "left cannot send"
        )
        .await
        .unwrap_err()
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        persist(&pool, &first, outsider_chat, Uuid::new_v4(), "denied")
            .await
            .unwrap_err()
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        persist(&pool, &public, guest, Uuid::new_v4(), "denied")
            .await
            .unwrap_err()
            .status,
        StatusCode::NOT_FOUND
    );
    let history = history_page(&pool, &first, None, Some(member))
        .await
        .unwrap();
    assert_eq!(history["space"], json!({"id":space,"name":"Account space"}));
    assert_eq!(history["channel"], json!({"id":first,"name":"first"}));
    assert_eq!(
        history_page(&pool, &first, None, None)
            .await
            .unwrap_err()
            .status,
        StatusCode::NOT_FOUND
    );

    // A send waiting behind grant removal must authorize against a fresh
    // snapshot after it acquires the space lock, not the pre-wait snapshot.
    let mut removal = pool.begin().await.unwrap();
    let blocker: i32 =
        sqlx::query_scalar("SELECT pg_backend_pid() FROM public.spaces WHERE id=$1 FOR UPDATE")
            .bind(space_id)
            .fetch_one(&mut *removal)
            .await
            .unwrap();
    sqlx::query("UPDATE public.channel_members SET deleted_at=now() WHERE channel_id=$1 AND user_id=$2 AND deleted_at IS NULL")
        .bind(first_id)
        .bind(member)
        .execute(&mut *removal)
        .await
        .unwrap();
    let sending_pool = pool.clone();
    let sending_channel = first.clone();
    let sending = tokio::spawn(async move {
        persist(
            &sending_pool,
            &sending_channel,
            chat_token,
            Uuid::new_v4(),
            "racing removal",
        )
        .await
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let waiting: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE $1 = ANY(pg_blocking_pids(pid)))")
                .bind(blocker).fetch_one(&pool).await.unwrap();
            if waiting { break; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("send should wait behind membership mutation");
    removal.commit().await.unwrap();
    assert_eq!(
        sending.await.unwrap().unwrap_err().status,
        StatusCode::NOT_FOUND
    );
    sqlx::query("INSERT INTO public.channel_members(channel_id,user_id) VALUES($1,$2)")
        .bind(first_id)
        .bind(member)
        .execute(&pool)
        .await
        .unwrap();

    let broker = redis::Client::open(std::env::var("CHAT_TEST_VALKEY_URL").unwrap()).unwrap();
    let chat = Chat::new(pool.clone(), broker);
    let gateway = crate::gateway::Gateway::new(chat);
    gateway.start();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(axum::serve(listener, crate::gateway::router(gateway)).into_future());
    let mut socket = chat_socket(address, cookie, &first, "0").await.unwrap();
    assert_eq!(event(&mut socket).await["message"], first_message);
    assert_eq!(
        event(&mut socket).await,
        json!({"type":"ready","cursor":"1"})
    );

    // Removing the private grant ends an already-established subscription on
    // the next periodic authorization tick, without requiring another event.
    sqlx::query("UPDATE public.channel_members SET deleted_at=now() WHERE channel_id=$1 AND user_id=$2 AND deleted_at IS NULL")
        .bind(first_id)
        .bind(member)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(chat_revoked(&mut socket).await["status"], 404);
    let mut denied = chat_socket(address, cookie, &first, "1").await.unwrap();
    assert_eq!(chat_revoked(&mut denied).await["status"], 404);

    // A privacy conversion similarly invalidates a member without a grant.
    let mut public_socket = chat_socket(address, outsider_cookie, &public, "0")
        .await
        .unwrap();
    assert_eq!(event(&mut public_socket).await["type"], "message.created");
    assert_eq!(event(&mut public_socket).await["cursor"], "1");
    sqlx::query("UPDATE public.channels SET private=true WHERE external_id=$1")
        .bind(&public)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(chat_revoked(&mut public_socket).await["status"], 404);

    server.abort();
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
async fn durable_events_recheck_each_subscriber_and_stop_at_lost_access(pool: PgPool) {
    // Each account's session token is its name.
    let mut accounts = Vec::new();
    for name in ["sender", "keeper", "removed", "signed_out"] {
        let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,$2,$2) RETURNING id")
            .bind(random_id(12)).bind(name).fetch_one(&pool).await.unwrap();
        sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
            .bind(Sha256::digest(name.as_bytes()).as_slice()).bind(user).execute(&pool).await.unwrap();
        accounts.push(user);
    }
    let [sender, keeper, removed, signed_out] = accounts[..] else {
        unreachable!()
    };
    let space: i64 = sqlx::query_scalar(
        "INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,'Recheck',$2) RETURNING id",
    )
    .bind(random_id(12))
    .bind(sender)
    .fetch_one(&pool)
    .await
    .unwrap();
    let channel = random_id(12);
    let channel_id: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name,private) VALUES($1,$2,'private',true) RETURNING id")
        .bind(&channel).bind(space).fetch_one(&pool).await.unwrap();
    for user in &accounts {
        sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
            .bind(space)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO public.channel_members(channel_id,user_id) VALUES($1,$2)")
            .bind(channel_id)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) VALUES($1,$2)")
        .bind(channel_id)
        .bind(sender)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,user_id,name,account_session_hash) VALUES($1,$2,$3,'Sender',$4)")
        .bind(random_id(12)).bind(Sha256::digest(b"sender-chat").as_slice()).bind(sender)
        .bind(Sha256::digest(b"sender").as_slice()).execute(&pool).await.unwrap();
    let revoke_grant = |user: i64| {
        sqlx::query("UPDATE public.channel_members SET deleted_at=now() WHERE channel_id=$1 AND user_id=$2 AND deleted_at IS NULL")
            .bind(channel_id).bind(user).execute(&pool)
    };

    let broker = redis::Client::open(std::env::var("CHAT_TEST_VALKEY_URL").unwrap()).unwrap();
    let chat = Chat::new(pool.clone(), broker);
    let send = async |text: &str| {
        let message = persist(&pool, &channel, "sender-chat", Uuid::new_v4(), text)
            .await
            .unwrap();
        assert!(publish_pending(&chat).await.unwrap());
        message
    };
    let gateway = crate::gateway::Gateway::new(chat.clone());
    gateway.start();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(axum::serve(listener, crate::gateway::router(gateway)).into_future());
    // Five subscribers on one gateway, the keeper on two sockets, so each
    // durable event checks a batch of every outcome at once.
    let mut sockets = Vec::new();
    for name in ["sender", "keeper", "keeper", "removed", "signed_out"] {
        let mut socket = chat_socket(address, name, &channel, "0").await.unwrap();
        assert_eq!(
            event(&mut socket).await,
            json!({"type":"ready","cursor":"0"})
        );
        sockets.push(socket);
    }
    let first = send("everyone can read this").await;
    for socket in &mut sockets {
        assert_eq!(event(socket).await["message"], first);
    }

    // Revoked moments before the next message, long before the ten-second
    // periodic check: that message's own recheck must refuse it.
    revoke_grant(removed).await.unwrap();
    sqlx::query("UPDATE public.account_sessions SET revoked_at=now() WHERE user_id=$1")
        .bind(signed_out)
        .execute(&pool)
        .await
        .unwrap();
    let second = send("only the sender and keeper").await;
    let mut lost = sockets.split_off(3);
    for socket in &mut sockets {
        assert_eq!(event(socket).await["message"], second);
    }
    assert_eq!(chat_revoked(&mut lost[0]).await["status"], 404);
    assert_eq!(chat_revoked(&mut lost[1]).await["status"], 401);

    // With one of the keeper's sockets gone, the other still receives, until
    // the keeper loses access too.
    drop(sockets.remove(2));
    let third = send("after a socket closed").await;
    for socket in &mut sockets {
        assert_eq!(event(socket).await["message"], third);
    }
    revoke_grant(keeper).await.unwrap();
    let fourth = send("only the sender").await;
    assert_eq!(event(&mut sockets[0]).await["message"], fourth);
    assert_eq!(chat_revoked(&mut sockets[1]).await["status"], 404);
    server.abort();
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL"]
async fn mentions_tag_existing_accounts_with_specials_only_in_spaces(pool: PgPool) {
    let mut users = Vec::new();
    for name in ["alice", "bob", "carol", "dave", "gone"] {
        let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1||'-id',$1,$1) RETURNING id")
            .bind(name).fetch_one(&pool).await.unwrap();
        let hash = Sha256::digest(name.as_bytes()).to_vec();
        sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
            .bind(&hash).bind(user).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,name,user_id,account_session_hash) VALUES($1,$2,$1,$3,$2)")
            .bind(name).bind(hash).bind(user).execute(&pool).await.unwrap();
        users.push(user);
    }
    let [alice, bob, carol, dave, gone] = users[..] else {
        unreachable!()
    };
    let space: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES('mention-space','Mentions',$1) RETURNING id")
        .bind(alice).fetch_one(&pool).await.unwrap();
    // Dave is not a member; Gone left the platform after joining.
    for member in [alice, bob, carol, gone] {
        sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
            .bind(space)
            .bind(member)
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::query("UPDATE public.users SET deleted_at=now() WHERE id=$1")
        .bind(gone)
        .execute(&pool)
        .await
        .unwrap();
    let mut channels = Vec::new();
    for (external_id, private) in [("mention-public", false), ("mention-private", true)] {
        let channel: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name,private) VALUES($1,$2,$1,$3) RETURNING id")
            .bind(external_id).bind(space).bind(private).fetch_one(&pool).await.unwrap();
        sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) VALUES($1,$2)")
            .bind(channel)
            .bind(alice)
            .execute(&pool)
            .await
            .unwrap();
        channels.push(channel);
    }
    sqlx::query("INSERT INTO public.channel_members(channel_id,user_id) VALUES($1,$2)")
        .bind(channels[1])
        .bind(bob)
        .execute(&pool)
        .await
        .unwrap();
    let text = "@Bob @carol @dave @gone @nobody @alice @everyone @here bob@carol.com @bob";
    let public = persist(&pool, "mention-public", "alice", Uuid::new_v4(), text)
        .await
        .unwrap();
    assert_eq!(public["content"]["text"], text);
    assert_eq!(
        public["content"]["mentions"],
        json!([
            {"type":"user","id":"bob-id","username":"bob"},
            {"type":"user","id":"carol-id","username":"carol"},
            {"type":"user","id":"dave-id","username":"dave"},
            {"type":"user","id":"alice-id","username":"alice"},
            {"type":"everyone"},
            {"type":"here"},
        ])
    );
    // Carol lacks the private grant and Dave is not in the space: both are still
    // tagged, since notifications (not mentions) decide who may be told.
    let private = persist(&pool, "mention-private", "alice", Uuid::new_v4(), text)
        .await
        .unwrap();
    assert_eq!(
        private["content"]["mentions"],
        public["content"]["mentions"]
    );
    let plain = persist(&pool, "mention-public", "alice", Uuid::new_v4(), "no one")
        .await
        .unwrap();
    assert!(plain["content"].get("mentions").is_none());

    // DMs can point at anyone ("that's @bob") but have no @everyone/@here.
    let dm: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,name,private) VALUES('mention-dm','direct',true) RETURNING id")
        .fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.direct_conversations(channel_id,low_user_id,high_user_id) VALUES($1,$2,$3)")
        .bind(dm).bind(alice.min(dave)).bind(alice.max(dave)).execute(&pool).await.unwrap();
    let direct = persist(&pool, "mention-dm", "dave", Uuid::new_v4(), text)
        .await
        .unwrap();
    assert_eq!(
        direct["content"]["mentions"],
        json!([
            {"type":"user","id":"bob-id","username":"bob"},
            {"type":"user","id":"carol-id","username":"carol"},
            {"type":"user","id":"dave-id","username":"dave"},
            {"type":"user","id":"alice-id","username":"alice"},
        ])
    );

    // `@` suggestions in DMs: people sharing an active space or a DM, never
    // yourself or deleted accounts.
    let people = |user: i64| {
        let pool = pool.clone();
        async move {
            crate::direct::people(&pool, user)
                .await
                .unwrap()
                .into_iter()
                .map(|person| person["username"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(people(alice).await, ["bob", "carol", "dave"]);
    assert_eq!(people(bob).await, ["alice", "carol"]);
    assert_eq!(people(dave).await, ["alice"]);

    // History and the outbox event carry the same resolved content.
    let history = history_page(&pool, "mention-public", None, Some(alice))
        .await
        .unwrap();
    assert_eq!(history["messages"][0]["content"], public["content"]);
    let event: Value = sqlx::query_scalar(
        "SELECT payload FROM public.channel_events WHERE channel_id=$1 AND seq=1",
    )
    .bind(channels[0])
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(event["message"]["content"], public["content"]);
}

#[test]
fn served_messages_use_current_author_profile_when_known() {
    let message = json!({"author":{"id":"a","name":"Old","isGuest":false}});
    let renamed = enrich_author(message.clone(), Some(7), Some("New"));
    assert_eq!(renamed["author"]["name"], "New");
    assert_eq!(renamed["author"]["avatarId"], 7);
    let kept = enrich_author(message, None, None);
    assert_eq!(kept["author"]["name"], "Old");
    assert_eq!(kept["author"]["avatarId"], Value::Null);
    let event = json!({"type":"message.created","message":{"author":{"name":"Old"}}});
    assert_eq!(
        enrich_author(event, None, Some("New"))["message"]["author"]["name"],
        "New"
    );
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL"]
async fn history_shows_current_display_names_but_stores_the_original(pool: PgPool) {
    let mut users = Vec::new();
    for name in ["alice", "bob"] {
        let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1||'-id',$1,$1) RETURNING id")
            .bind(name).fetch_one(&pool).await.unwrap();
        let hash = Sha256::digest(name.as_bytes()).to_vec();
        sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
            .bind(&hash).bind(user).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,name,user_id,account_session_hash) VALUES($1,$2,$1,$3,$2)")
            .bind(name).bind(hash).bind(user).execute(&pool).await.unwrap();
        users.push(user);
    }
    let [alice, bob] = users[..] else {
        unreachable!()
    };
    let space: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES('names-space','Names',$1) RETURNING id")
        .bind(alice).fetch_one(&pool).await.unwrap();
    let channel: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name) VALUES('names-channel',$1,'names') RETURNING id")
        .bind(space).fetch_one(&pool).await.unwrap();
    for user in [alice, bob] {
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
    let retry = Uuid::new_v4();
    let sent = persist(&pool, "names-channel", "alice", retry, "hello")
        .await
        .unwrap();
    assert_eq!(sent["author"]["name"], "alice");
    sqlx::query("UPDATE public.users SET display_name='Alice Renamed' WHERE id=$1")
        .bind(alice)
        .execute(&pool)
        .await
        .unwrap();
    let history = history_page(&pool, "names-channel", None, Some(bob))
        .await
        .unwrap();
    assert_eq!(history["messages"][0]["author"]["name"], "Alice Renamed");
    assert!(history["messages"][0]["author"].get("admin").is_none());
    // Joining the feedback team badges messages sent before it.
    sqlx::query("INSERT INTO public.feedback_team(user_id) VALUES($1)")
        .bind(alice)
        .execute(&pool)
        .await
        .unwrap();
    let history = history_page(&pool, "names-channel", None, Some(bob))
        .await
        .unwrap();
    assert_eq!(history["messages"][0]["author"]["admin"], true);
    // An idempotent retry answers with the same current identity.
    let retried = persist(&pool, "names-channel", "alice", retry, "hello")
        .await
        .unwrap();
    assert_eq!(retried["author"]["name"], "Alice Renamed");
    // The stored message keeps what was shown at send time.
    let stored: Value =
        sqlx::query_scalar("SELECT payload FROM public.messages WHERE channel_id=$1")
            .bind(channel)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stored["author"]["name"], "alice");
    // A deleted account falls back to the stored name.
    sqlx::query("UPDATE public.users SET deleted_at=now() WHERE id=$1")
        .bind(alice)
        .execute(&pool)
        .await
        .unwrap();
    let history = history_page(&pool, "names-channel", None, Some(bob))
        .await
        .unwrap();
    assert_eq!(history["messages"][0]["author"]["name"], "alice");
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL"]
async fn chat_session_identity_and_per_account_limit(pool: PgPool) {
    for name in ["busy", "calm"] {
        let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1||'-id',$1,$1) RETURNING id")
            .bind(name).fetch_one(&pool).await.unwrap();
        sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
            .bind(Sha256::digest(name.as_bytes()).as_slice()).bind(user).execute(&pool).await.unwrap();
    }
    let mut config = crate::Config::test(false);
    config.auth_fixture = false;
    let mut state = AppState::with_database(
        config,
        Arc::new(crate::Cloudflare::new()),
        Some(pool.clone()),
    );
    // Session creation never touches the broker.
    state.chat = Some(Chat::new(
        pool.clone(),
        redis::Client::open("redis://127.0.0.1:1").unwrap(),
    ));
    let app = crate::app(state);
    let create = |account: &'static str, admin: bool| {
        let app = app.clone();
        async move {
            let request = axum::http::Request::builder()
                .method("POST")
                .uri("/api/chat/session")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {account}"))
                .body(axum::body::Body::from(r#"{"name":"Ignored"}"#))
                .unwrap();
            let response = app.oneshot(request).await.unwrap();
            let status = response.status();
            if status == StatusCode::OK {
                let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                    .await
                    .unwrap();
                let body: Value = serde_json::from_slice(&body).unwrap();
                assert_eq!(body["author"]["admin"], admin);
                assert_eq!(body["author"]["name"], account);
            }
            status
        }
    };
    for _ in 0..60 {
        assert_eq!(create("busy", false).await, StatusCode::OK);
    }
    assert_eq!(create("busy", false).await, StatusCode::TOO_MANY_REQUESTS);
    // One account at its limit must not make chat unavailable to everyone.
    assert_eq!(create("calm", false).await, StatusCode::OK);
    sqlx::query("INSERT INTO public.feedback_team(user_id) SELECT id FROM public.users WHERE username='calm'")
        .execute(&pool).await.unwrap();
    assert_eq!(create("calm", true).await, StatusCode::OK);
    sqlx::query("UPDATE public.feedback_team SET deleted_at=now()")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(create("calm", false).await, StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL"]
async fn writes_in_one_channel_do_not_block_other_channels_of_the_space(pool: PgPool) {
    let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES('writer-id','writer','Writer') RETURNING id")
        .fetch_one(&pool).await.unwrap();
    let hash = Sha256::digest(b"writer").to_vec();
    sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
        .bind(&hash).bind(user).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,name,user_id,account_session_hash) VALUES('writer',$1,'writer',$2,$1)")
        .bind(&hash).bind(user).execute(&pool).await.unwrap();
    let space: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES('lock-space','Locks',$1) RETURNING id")
        .bind(user).fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
        .bind(space)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    let mut channels = Vec::new();
    for name in ["busy", "quiet"] {
        let channel: i64 = sqlx::query_scalar(
            "INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,$1) RETURNING id",
        )
        .bind(name)
        .bind(space)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) VALUES($1,$2)")
            .bind(channel)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
        channels.push(channel);
    }
    // Hold the locks an in-flight write in #busy takes.
    let mut in_flight = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM public.spaces WHERE id=$1 FOR SHARE")
        .bind(space)
        .fetch_one(&mut *in_flight)
        .await
        .unwrap();
    sqlx::query("SELECT id FROM public.channels WHERE id=$1 FOR UPDATE")
        .bind(channels[0])
        .fetch_one(&mut *in_flight)
        .await
        .unwrap();
    let sent = tokio::time::timeout(
        Duration::from_secs(3),
        persist(&pool, "quiet", "writer", Uuid::new_v4(), "not queued"),
    )
    .await
    .expect("a send in another channel waited for the space lock");
    assert_eq!(sent.unwrap()["content"]["text"], "not queued");
    // Membership changes still wait for every in-flight write in the space.
    let mut membership = pool.begin().await.unwrap();
    sqlx::query("SET LOCAL lock_timeout = '200ms'")
        .execute(&mut *membership)
        .await
        .unwrap();
    assert!(
        sqlx::query("SELECT id FROM public.spaces WHERE id=$1 FOR UPDATE")
            .bind(space)
            .fetch_one(&mut *membership)
            .await
            .is_err()
    );
    in_flight.rollback().await.unwrap();
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL"]
async fn thread_unread_http_contract(pool: PgPool) {
    let mut users = Vec::new();
    for n in 0..9 {
        let name = format!("reader{n}");
        let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,$1,$1) RETURNING id")
            .bind(&name).fetch_one(&pool).await.unwrap();
        let hash = Sha256::digest(name.as_bytes()).to_vec();
        sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
            .bind(&hash).bind(user).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,name,user_id,account_session_hash) VALUES($1,$2,$1,$3,$2)")
            .bind(&name).bind(hash).bind(user).execute(&pool).await.unwrap();
        users.push(user);
    }
    let space: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES('unread-space','Unread',$1) RETURNING id")
        .bind(users[0]).fetch_one(&pool).await.unwrap();
    let channel: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name) VALUES('unread-channel',$1,'Unread') RETURNING id")
        .bind(space).fetch_one(&pool).await.unwrap();
    for user in &users[..8] {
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
    let root = persist(&pool, "unread-channel", "reader0", Uuid::new_v4(), "root")
        .await
        .unwrap();
    let root = root["id"].as_str().unwrap();
    let mut latest = String::new();
    for n in 1..7 {
        let reply = persist_message(
            &pool,
            "unread-channel",
            &format!("reader{n}"),
            Uuid::new_v4(),
            "reply",
            Some(root),
            false,
        )
        .await
        .unwrap();
        latest = reply["seq"].as_str().unwrap().to_owned();
    }
    // Readers need an account session, not a chat session or channel join.
    sqlx::query("UPDATE public.chat_sessions SET expires_at=now() WHERE user_id=$1")
        .bind(users[7])
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE public.channel_joins SET deleted_at=now() WHERE user_id=$1")
        .bind(users[7])
        .execute(&pool)
        .await
        .unwrap();
    let mut config = crate::Config::test(false);
    config.auth_fixture = false;
    let mut state = AppState::with_database(
        config,
        Arc::new(crate::Cloudflare::new()),
        Some(pool.clone()),
    );
    state.chat = Some(Chat::new(
        pool.clone(),
        redis::Client::open("redis://127.0.0.1:1").unwrap(),
    ));
    let app = crate::app(state);
    let request = |account: &'static str, method: &'static str, path: String, body: Value| {
        let app = app.clone();
        async move {
            let mut request = axum::http::Request::builder()
                .method(method)
                .uri(path)
                .header("content-type", "application/json");
            if !account.is_empty() {
                request = request.header("authorization", format!("Bearer {account}"));
            }
            let response = app
                .oneshot(
                    request
                        .body(axum::body::Body::from(body.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = response.status();
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            (
                status,
                serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null),
            )
        }
    };
    let list = "/api/chat/channels/unread-channel/threads/unread".to_owned();
    let read = format!("/api/chat/channels/unread-channel/messages/{root}/thread/read");
    let expected = json!({"threads":[{"rootId":root,"seq":latest}]});
    // Channel acknowledgements and prefetches must not acknowledge threads.
    sqlx::query("INSERT INTO public.channel_reads(channel_id,user_id,seq) VALUES($1,$2,99999)")
        .bind(channel)
        .bind(users[0])
        .execute(&pool)
        .await
        .unwrap();
    conversation_page(&pool, "unread-channel", None, Some(users[0]), Some(root))
        .await
        .unwrap();
    assert_eq!(
        request("reader0", "GET", list.clone(), Value::Null).await,
        (StatusCode::OK, expected.clone())
    );
    // Sixth replier is eligible even though absent from the capped summary.
    let sixth = request("reader6", "GET", list.clone(), Value::Null).await;
    assert_eq!(sixth.0, StatusCode::OK);
    assert_eq!(sixth.1["threads"][0]["seq"], "6");
    assert_eq!(
        request("reader7", "GET", list.clone(), Value::Null).await.1,
        json!({"threads":[]})
    );
    assert_eq!(
        request("reader7", "PUT", read.clone(), json!({"seq":"99999"}))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        request("reader7", "GET", list.clone(), Value::Null).await.1,
        json!({"threads":[]})
    );
    assert_eq!(
        request("", "GET", list.clone(), Value::Null).await.0,
        StatusCode::UNAUTHORIZED
    );
    for method in ["GET", "PUT"] {
        assert_eq!(
            request(
                "reader8",
                method,
                if method == "GET" {
                    list.clone()
                } else {
                    read.clone()
                },
                json!({"seq":"1"})
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
    }
    // An own reply does not acknowledge any earlier replies by others.
    persist_message(
        &pool,
        "unread-channel",
        "reader0",
        Uuid::new_v4(),
        "own reply",
        Some(root),
        false,
    )
    .await
    .unwrap();
    assert_eq!(
        request("reader0", "GET", list.clone(), Value::Null).await.1,
        expected
    );
    // The clamp is the thread's last reply (8), not the channel head (9).
    persist(
        &pool,
        "unread-channel",
        "reader0",
        Uuid::new_v4(),
        "unrelated",
    )
    .await
    .unwrap();
    assert_eq!(
        request("reader0", "PUT", read.clone(), json!({"seq":"99999"}))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        request("reader0", "PUT", read.clone(), json!({"seq":"1"}))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let saved: i64 = sqlx::query_scalar("SELECT seq FROM public.thread_reads WHERE user_id=$1")
        .bind(users[0])
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(saved, 8);
    assert_eq!(
        request("reader0", "GET", list.clone(), Value::Null).await.1,
        json!({"threads":[]})
    );
    persist_message(
        &pool,
        "unread-channel",
        "reader1",
        Uuid::new_v4(),
        "blocked",
        Some(root),
        false,
    )
    .await
    .unwrap();
    sqlx::query("INSERT INTO public.user_blocks(blocker_id,blocked_id) VALUES($1,$2)")
        .bind(users[0])
        .bind(users[1])
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        request("reader0", "GET", list.clone(), Value::Null).await.1,
        json!({"threads":[]})
    );
    persist_message(
        &pool,
        "unread-channel",
        "reader2",
        Uuid::new_v4(),
        "deleted author",
        Some(root),
        false,
    )
    .await
    .unwrap();
    sqlx::query("UPDATE public.users SET deleted_at=now() WHERE id=$1")
        .bind(users[2])
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        request("reader0", "GET", list.clone(), Value::Null).await.1,
        json!({"threads":[]})
    );
    // A reply deleted before it was read leaves only a tombstone, not news.
    let deleted = persist_message(
        &pool,
        "unread-channel",
        "reader3",
        Uuid::new_v4(),
        "deleted reply",
        Some(root),
        false,
    )
    .await
    .unwrap();
    deletion::persist_delete(
        &pool,
        "unread-channel",
        deleted["id"].as_str().unwrap(),
        "reader3",
    )
    .await
    .unwrap();
    assert_eq!(
        request("reader0", "GET", list.clone(), Value::Null).await.1,
        json!({"threads":[]})
    );
    sqlx::query("UPDATE public.channels SET private=true WHERE id=$1")
        .bind(channel)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        request("reader6", "GET", list, Value::Null).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request("reader6", "PUT", read, json!({"seq":"99"})).await.0,
        StatusCode::NOT_FOUND
    );
    let dm: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,name,private) VALUES('unread-dm','DM',true) RETURNING id")
        .fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.direct_conversations(channel_id,low_user_id,high_user_id) VALUES($1,$2,$3)")
        .bind(dm).bind(users[0]).bind(users[6]).execute(&pool).await.unwrap();
    let dm_list = "/api/chat/channels/unread-dm/threads/unread".to_owned();
    assert_eq!(
        request("reader0", "GET", dm_list.clone(), Value::Null).await,
        (StatusCode::OK, json!({"threads":[]}))
    );
    assert_eq!(
        request("reader7", "GET", dm_list, Value::Null).await.0,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL"]
async fn channel_bits_gate_message_writes(pool: PgPool) {
    use crate::spaces::permissions::{self, withhold_for_test};
    let mut users = Vec::new();
    for name in ["bits-owner", "bits-alice", "bits-bob"] {
        let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name,avatar_id) VALUES($1,$1,$1,1) RETURNING id")
            .bind(name).fetch_one(&pool).await.unwrap();
        let hash = Sha256::digest(name.as_bytes()).to_vec();
        sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
            .bind(&hash).bind(user).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,name,user_id,account_session_hash) VALUES($1,$2,$1,$3,$2)")
            .bind(name).bind(hash).bind(user).execute(&pool).await.unwrap();
        users.push(user);
    }
    let bob = users[2];
    withhold_for_test(&pool, bob, 0).await;
    let space: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES('bits-space','Bits',$1) RETURNING id")
        .bind(users[0]).fetch_one(&pool).await.unwrap();
    let channel: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name) VALUES('bits-channel',$1,'bits') RETURNING id")
        .bind(space).fetch_one(&pool).await.unwrap();
    for user in &users {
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
    let channel = "bits-channel";
    let missing = |result: Result<Value, ApiError>| {
        let error = result.unwrap_err();
        assert_eq!(
            (error.status, error.message),
            (StatusCode::FORBIDDEN, "missing permission")
        );
    };
    let everyone = |message: &Value| {
        message["content"]["mentions"]
            .as_array()
            .is_some_and(|all| all.iter().any(|m| m["type"] == "everyone"))
    };

    // Members hold the @everyone defaults: send, react, pin, @everyone.
    let alice = persist(&pool, channel, "bits-alice", Uuid::new_v4(), "@everyone hi")
        .await
        .unwrap();
    assert!(everyone(&alice));
    let alice = alice["id"].as_str().unwrap();
    let bob_message = persist(&pool, channel, "bits-bob", Uuid::new_v4(), "mine")
        .await
        .unwrap();
    let bob_message = bob_message["id"].as_str().unwrap();
    persist_reaction(&pool, channel, alice, "bits-bob", "🚀", true)
        .await
        .unwrap();

    // Without Mention everyone the message sends; @everyone is plain text.
    withhold_for_test(&pool, bob, permissions::MENTION_EVERYONE).await;
    let plain = persist(
        &pool,
        channel,
        "bits-bob",
        Uuid::new_v4(),
        "@everyone @here hi",
    )
    .await
    .unwrap();
    assert_eq!(plain["content"]["text"], "@everyone @here hi");
    assert!(plain["content"].get("mentions").is_none(), "{plain}");

    // Without Attach files, text still sends but files are refused first.
    withhold_for_test(&pool, bob, permissions::ATTACH_FILES).await;
    let files = ["bits-upload".to_owned()];
    missing(
        send_message(
            &pool,
            channel,
            "bits-bob",
            Uuid::new_v4(),
            "",
            &files,
            None,
            false,
            None,
        )
        .await,
    );
    persist(&pool, channel, "bits-bob", Uuid::new_v4(), "text only")
        .await
        .unwrap();

    // Without Send messages: no messages or thread replies.
    withhold_for_test(&pool, bob, permissions::SEND_MESSAGES).await;
    missing(persist(&pool, channel, "bits-bob", Uuid::new_v4(), "hello").await);
    missing(
        persist_message(
            &pool,
            channel,
            "bits-bob",
            Uuid::new_v4(),
            "reply",
            Some(alice),
            false,
        )
        .await,
    );

    // Adding needs Add reactions; removing your own never does.
    withhold_for_test(&pool, bob, permissions::ADD_REACTIONS).await;
    missing(persist_reaction(&pool, channel, alice, "bits-bob", "👍", true).await);
    persist_reaction(&pool, channel, alice, "bits-bob", "🚀", false)
        .await
        .unwrap();

    withhold_for_test(&pool, bob, permissions::PIN_MESSAGES).await;
    missing(persist_pin(&pool, channel, alice, "bits-bob", true).await);
    persist_pin(&pool, channel, alice, "bits-alice", true)
        .await
        .unwrap();

    // Manage messages: the owner deletes anyone's message, and it keeps its
    // author; a member deletes only their own.
    missing(deletion::persist_delete(&pool, channel, bob_message, "bits-alice").await);
    let deleted = deletion::persist_delete(&pool, channel, bob_message, "bits-owner")
        .await
        .unwrap();
    assert!(deleted["deletedAt"].is_string());
    assert_eq!(deleted["author"]["name"], "bits-bob");
    deletion::persist_delete(&pool, channel, alice, "bits-alice")
        .await
        .unwrap();
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires disposable loopback DATABASE_URL"]
async fn join_messages_allow_reactions_replies_and_threads_but_not_edits(pool: PgPool) {
    let mut users = Vec::new();
    for name in ["join-owner", "join-newcomer"] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO public.users(external_id,username,display_name,avatar_id) VALUES($1,$1,$1,7) RETURNING id",
        )
        .bind(name)
        .fetch_one(&pool)
        .await
        .unwrap();
        let hash = Sha256::digest(name.as_bytes()).to_vec();
        sqlx::query(
            "INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')",
        )
        .bind(&hash)
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO public.chat_sessions(external_id,token_hash,name,user_id,account_session_hash) VALUES($1,$2,$1,$3,$2)",
        )
        .bind(name)
        .bind(hash)
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
        users.push(id);
    }
    let space: i64 = sqlx::query_scalar(
        "INSERT INTO public.spaces(external_id,name,owner_id) VALUES('join-space','Join Space',$1) RETURNING id",
    )
    .bind(users[0])
    .fetch_one(&pool)
    .await
    .unwrap();
    for user in &users {
        sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
            .bind(space)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
    }
    let channel = "join-general";
    let channel_id: i64 = sqlx::query_scalar(
        "INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,'general') RETURNING id",
    )
    .bind(channel)
    .bind(space)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE public.spaces SET join_channel_id=$1 WHERE id=$2")
        .bind(channel_id)
        .bind(space)
        .execute(&pool)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert!(announce_join(&mut tx, space, users[1]).await.unwrap());
    tx.commit().await.unwrap();
    // Reacting, replying and editing all need the member to have joined the channel.
    sqlx::query(
        "INSERT INTO public.channel_joins(channel_id,user_id) SELECT $1,id FROM public.users",
    )
    .bind(channel_id)
    .execute(&pool)
    .await
    .unwrap();

    let join_id: String = sqlx::query_scalar(
        "SELECT external_id FROM public.messages WHERE channel_id=$1 AND payload->'content'->>'event'='joined'",
    )
    .bind(channel_id)
    .fetch_one(&pool)
    .await
    .unwrap();

    // Another member can react, reply inline, and start a thread on the join message.
    let reaction = persist_reaction(&pool, channel, &join_id, "join-owner", "👋", true)
        .await
        .unwrap();
    assert_eq!(reaction["reactions"][0]["emoji"], "👋");

    let inline_reply = send_message(
        &pool,
        channel,
        "join-owner",
        Uuid::new_v4(),
        "Welcome!",
        &[],
        None,
        false,
        Some(&join_id),
    )
    .await
    .unwrap();
    assert_eq!(inline_reply["replyTo"]["id"], join_id);
    assert_eq!(inline_reply["replyTo"]["text"], JOINED_TEXT);

    let thread_reply = send_message(
        &pool,
        channel,
        "join-owner",
        Uuid::new_v4(),
        "Glad you're here",
        &[],
        Some(&join_id),
        false,
        None,
    )
    .await
    .unwrap();
    assert_eq!(thread_reply["threadRootId"], join_id);

    // Join messages still cannot be edited by their author.
    let err = editing::persist_edit(&pool, channel, &join_id, "join-newcomer", "hi", 1)
        .await
        .unwrap_err();
    assert_eq!(err.status, StatusCode::CONFLICT);
}
