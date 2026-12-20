use super::*;
use crate::{Cloudflare, Config, accounts::User};
use sqlx::{
    Connection, Executor,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{str::FromStr, sync::Arc};
use uuid::Uuid;

fn principal(id: i64, external_id: &str, username: &str) -> Principal {
    Principal {
        user: User {
            id,
            external_id: external_id.to_owned(),
            avatar_id: 7,
            avatar_asset: None,
            email: None,
            username: Some(username.to_owned()),
            display_name: Some(username.to_owned()),
            country: None,
        },
        token_hash: Vec::new(),
    }
}

#[tokio::test]
#[ignore = "requires disposable loopback CHAT_TEST_DATABASE_URL"]
async fn official_space_offer_join_messages_and_unread() {
    let url = std::env::var("CHAT_TEST_DATABASE_URL")
        .expect("CHAT_TEST_DATABASE_URL must point at disposable Postgres");
    let options = PgConnectOptions::from_str(&url).unwrap();
    assert!(matches!(options.get_host(), "127.0.0.1" | "localhost"));
    let mut admin = sqlx::PgConnection::connect_with(&options).await.unwrap();
    let database = format!("official_space_test_{}", Uuid::new_v4().simple());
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
    crate::chat::seed(&pool).await.unwrap();

    let mut people = Vec::new();
    for username in ["owner", "regular", "newcomer", "removed", "decliner"] {
        let external = random_id(12);
        let id: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,$2,$2) RETURNING id")
            .bind(&external).bind(username).fetch_one(&pool).await.unwrap();
        people.push(principal(id, &external, username));
    }
    let [owner, regular, newcomer, removed, decliner] = people.as_slice() else {
        unreachable!()
    };
    let mut state = AppState::with_database(
        Config::test(false),
        Arc::new(Cloudflare::new()),
        Some(pool.clone()),
    );
    state.auth = crate::auth::AuthVerifier::new();
    let offer = |who: &Principal| {
        let (state, who) = (state.clone(), who.clone());
        async move {
            official::offer(State(state), Extension(who))
                .await
                .unwrap()
                .0
        }
    };
    let join = |who: &Principal| {
        let (state, who) = (state.clone(), who.clone());
        async move {
            official::join(State(state), Extension(who))
                .await
                .map(|json| json.0)
        }
    };
    let joins_in = |channel: String| {
        let pool = pool.clone();
        async move {
            sqlx::query_as::<_, (String, Value)>(
                "SELECT u.username,m.payload->'content' FROM public.messages m
                 JOIN public.chat_sessions cs ON cs.id=m.session_id JOIN public.users u ON u.id=cs.user_id
                 JOIN public.channels c ON c.id=m.channel_id WHERE c.external_id=$1 AND m.deleted_at IS NULL ORDER BY m.channel_seq",
            )
            .bind(channel)
            .fetch_all(&pool)
            .await
            .unwrap()
        }
    };

    // No official space yet: nothing to offer or join.
    assert_eq!(offer(newcomer).await, json!({"space": null}));
    assert_eq!(
        join(newcomer).await.unwrap_err().status,
        StatusCode::NOT_FOUND
    );

    // A space made through the API posts its join messages in #general.
    let (_, Json(created)) = create_space(
        State(state.clone()),
        Extension(owner.clone()),
        Json(NameInput {
            name: "Caper".into(),
        }),
    )
    .await
    .unwrap();
    let space = created.id.clone();
    let space_id: i64 = sqlx::query_scalar("SELECT id FROM public.spaces WHERE external_id=$1")
        .bind(&space)
        .fetch_one(&pool)
        .await
        .unwrap();
    let detail = get_space(
        State(state.clone()),
        Extension(owner.clone()),
        Path(space.clone()),
    )
    .await
    .unwrap()
    .0;
    let general = detail["channels"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(detail["joinChannelId"], general.as_str());
    assert!(detail["space"].get("official").is_none());
    let (_, Json(welcome)) = create_channel(
        State(state.clone()),
        Extension(owner.clone()),
        Path(space.clone()),
        Json(ChannelInput {
            name: "welcome".into(),
            private: false,
            category: None,
        }),
    )
    .await
    .unwrap();
    let (_, Json(staff)) = create_channel(
        State(state.clone()),
        Extension(owner.clone()),
        Path(space.clone()),
        Json(ChannelInput {
            name: "staff".into(),
            private: true,
            category: None,
        }),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE public.spaces SET official=true WHERE id=$1")
        .bind(space_id)
        .execute(&pool)
        .await
        .unwrap();

    // Only owners pick the join channel, and only a public one.
    let pick = |who: &Principal, channel: Option<&str>| {
        let (state, who, space) = (state.clone(), who.clone(), space.clone());
        let channel_id = channel.map(str::to_owned);
        async move {
            set_join_channel(
                State(state),
                Extension(who),
                Path(space),
                Json(JoinChannelInput { channel_id }),
            )
            .await
            .map(|json| json.0)
        }
    };
    assert_eq!(
        pick(regular, Some(&welcome.id)).await.unwrap_err().status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        pick(owner, Some(&staff.id)).await.unwrap_err().status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        pick(owner, Some(&welcome.id)).await.unwrap(),
        json!({"channelId": welcome.id})
    );

    // The offer goes to onboarded accounts that never belonged to the space.
    let offered = offer(regular).await;
    assert_eq!(offered["space"]["id"], space.as_str());
    assert_eq!(offered["space"]["official"], true);
    assert_eq!(offered["memberCount"], 1);
    assert_eq!(offered["member"], false);
    assert_eq!(offered["offer"], true);
    assert_eq!(offer(owner).await["offer"], false);
    let mut unfinished = newcomer.clone();
    unfinished.user.username = None;
    assert_eq!(offer(&unfinished).await["offer"], false);

    // Joining lands in the join channel and announces the newcomer there,
    // marked so clients show it as an event. It isn't unread for anyone.
    let joined = join(regular).await.unwrap();
    assert_eq!(joined["space"]["official"], true);
    assert_eq!(joined["channelId"], welcome.id.as_str());
    assert_eq!(joined["joined"], true);
    let posted = joins_in(welcome.id.clone()).await;
    assert_eq!(posted.len(), 1);
    assert_eq!(posted[0].0, "regular");
    assert_eq!(
        posted[0].1,
        json!({"version":1,"type":"text","text":"joined the space.","event":"joined"})
    );
    let unread = unread::list(State(state.clone()), Extension(owner.clone()))
        .await
        .unwrap()
        .0;
    assert_eq!(unread["spaces"], json!([]), "{unread}");
    // Nor activity in the inbox, which the app-icon badge counts.
    assert_eq!(
        crate::push::badge::count(&pool, owner.user.id)
            .await
            .unwrap(),
        0
    );
    // An ordinary message from them does count.
    sqlx::query(
        "WITH joined AS (SELECT * FROM public.messages WHERE payload->'content'->>'event'='joined'),
         ordinary AS (INSERT INTO public.messages (external_id,channel_id,session_id,user_id,client_message_id,request_hash,channel_seq,payload)
           SELECT 'x'||external_id,channel_id,session_id,user_id,gen_random_uuid(),request_hash,channel_seq+1,payload #- '{content,event}' FROM joined
           RETURNING channel_id)
         UPDATE public.channels SET last_seq=last_seq+1 WHERE id IN (SELECT channel_id FROM ordinary)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let unread = unread::list(State(state.clone()), Extension(owner.clone()))
        .await
        .unwrap()
        .0;
    assert_eq!(
        unread["spaces"][0]["channels"][0]["id"],
        welcome.id.as_str(),
        "{unread}"
    );
    assert_eq!(unread["spaces"][0]["channels"][0]["unreadCount"], 1);
    assert_eq!(
        crate::push::badge::count(&pool, owner.user.id)
            .await
            .unwrap(),
        1
    );
    sqlx::query(
        "UPDATE public.messages SET deleted_at=now() WHERE payload->'content'->>'event' IS NULL",
    )
    .execute(&pool)
    .await
    .unwrap();
    // They hear about mentions there, not every message or voice start.
    let quiet: (String, bool) = sqlx::query_as(
        "SELECT level,voice_started FROM public.notification_overrides WHERE user_id=$1 AND space_id=$2",
    )
    .bind(regular.user.id)
    .bind(space_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(quiet, ("mentions".to_owned(), false));
    // Every list of spaces carries the badge.
    let listed = list_spaces(State(state.clone()), Extension(regular.clone()))
        .await
        .unwrap()
        .0;
    assert_eq!(listed["spaces"][0]["official"], true);
    // Joining answered the offer; joining again changes nothing.
    assert_eq!(offer(regular).await["offer"], false);
    assert_eq!(offer(regular).await["member"], true);
    let again = join(regular).await.unwrap();
    assert_eq!(again["joined"], false);
    assert_eq!(joins_in(welcome.id.clone()).await.len(), 1);

    // Leaving answers it too, and rejoining the same day doesn't announce again.
    remove_space_member(
        State(state.clone()),
        Extension(regular.clone()),
        Path((space.clone(), regular.user.external_id.clone())),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE public.users SET official_space_answered_at=NULL WHERE id=$1")
        .bind(regular.user.id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(offer(regular).await["offer"], false);
    assert_eq!(join(regular).await.unwrap()["joined"], true);
    assert_eq!(joins_in(welcome.id.clone()).await.len(), 1);

    // "Not now" holds on every device.
    official::dismiss(State(state.clone()), Extension(decliner.clone()))
        .await
        .unwrap();
    assert_eq!(offer(decliner).await["offer"], false);

    // An owner removal keeps them out, as it does for invite links.
    join(removed).await.unwrap();
    remove_space_member(
        State(state.clone()),
        Extension(owner.clone()),
        Path((space.clone(), removed.user.external_id.clone())),
    )
    .await
    .unwrap();
    assert_eq!(
        join(removed).await.unwrap_err().status,
        StatusCode::FORBIDDEN
    );

    // Joining through an invite link announces them too, wherever it lands.
    let (_, Json(link)) = invite_links::create_link(
        State(state.clone()),
        Extension(owner.clone()),
        Path(space.clone()),
        Json(serde_json::from_value(json!({"channelId": general})).unwrap()),
    )
    .await
    .unwrap();
    let code = serde_json::to_value(link).unwrap()["code"]
        .as_str()
        .unwrap()
        .to_owned();

    // The app-review account isn't offered the space and can't join it by
    // the offer, a link or an invitation.
    let external = random_id(12);
    let id: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name,review_account) VALUES($1,'reviewer','Reviewer',true) RETURNING id")
        .bind(&external).fetch_one(&pool).await.unwrap();
    let reviewer = principal(id, &external, "reviewer");
    sqlx::query(
        "INSERT INTO public.space_invitations(space_id,user_id,status) VALUES($1,$2,'pending')",
    )
    .bind(space_id)
    .bind(id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(offer(&reviewer).await["offer"], false);
    let refusals = [
        join(&reviewer).await.unwrap_err(),
        invite_links::accept(
            State(state.clone()),
            Extension(reviewer.clone()),
            Path(code.clone()),
        )
        .await
        .unwrap_err(),
        accept_invitation(
            State(state.clone()),
            Extension(reviewer.clone()),
            Path(space.clone()),
        )
        .await
        .err()
        .unwrap(),
    ];
    for refused in refusals {
        assert_eq!(
            (refused.status, refused.code),
            (StatusCode::FORBIDDEN, Some("space_review_account"))
        );
    }
    let member: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM public.space_members WHERE space_id=$1 AND user_id=$2)",
    )
    .bind(space_id)
    .bind(id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!member);

    let linked = invite_links::accept(
        State(state.clone()),
        Extension(decliner.clone()),
        Path(code),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(linked["channelId"], general.as_str());
    assert_eq!(linked["space"]["official"], true);
    let posted = joins_in(welcome.id.clone()).await;
    assert_eq!(posted.last().unwrap().0, "decliner");

    // With join messages off, newcomers join quietly.
    assert_eq!(pick(owner, None).await.unwrap(), json!({"channelId": null}));
    let detail = get_space(
        State(state.clone()),
        Extension(owner.clone()),
        Path(space.clone()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(detail["joinChannelId"], Value::Null);
    assert_eq!(detail["space"]["official"], true);
    let quiet = join(newcomer).await.unwrap();
    assert_eq!(quiet["joined"], true);
    assert_eq!(quiet["channelId"], general.as_str());
    let all: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM public.messages WHERE payload->'content'->>'event'='joined'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(all, 3);
}
