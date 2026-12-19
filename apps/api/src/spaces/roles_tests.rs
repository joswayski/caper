use super::roles::{
    audit_log, create_role, delete_role, order_roles, put_overwrite, set_member_roles, update_role,
};
use super::*;
use crate::{Cloudflare, Config, accounts::User};
use axum::extract::Query;
use sqlx::{
    Connection, Executor,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{str::FromStr, sync::Arc};
use uuid::Uuid;

fn principal(id: i64, external_id: &str, name: &str) -> Principal {
    Principal {
        user: User {
            id,
            external_id: external_id.into(),
            avatar_id: 0,
            avatar_asset: None,
            email: None,
            username: Some(name.into()),
            display_name: Some(name.into()),
            country: None,
        },
        token_hash: vec![],
    }
}

fn from<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

#[tokio::test]
#[ignore = "requires disposable loopback CHAT_TEST_DATABASE_URL"]
async fn roles_hierarchy_overwrites_and_audit() {
    let options =
        PgConnectOptions::from_str(&std::env::var("CHAT_TEST_DATABASE_URL").unwrap()).unwrap();
    assert!(matches!(options.get_host(), "localhost" | "127.0.0.1"));
    let mut admin = sqlx::PgConnection::connect_with(&options).await.unwrap();
    let database = format!("space_roles_test_{}", Uuid::new_v4().simple());
    admin
        .execute(sqlx::AssertSqlSafe(format!("CREATE DATABASE {database}")))
        .await
        .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .connect_with(options.database(&database))
        .await
        .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    let state = AppState::with_database(
        Config::test(true),
        Arc::new(Cloudflare::new()),
        Some(pool.clone()),
    );
    let mut people = Vec::new();
    for name in ["owner", "lead", "moderator", "member"] {
        let external = random_id(12);
        let id: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,$2,$2) RETURNING id")
            .bind(&external).bind(name).fetch_one(&pool).await.unwrap();
        people.push(principal(id, &external, name));
    }
    let [owner, lead, moderator, member] = &people[..] else {
        unreachable!()
    };
    let (_, Json(space)) = create_space(
        State(state.clone()),
        Extension(owner.clone()),
        Json(from(json!({"name":"Team"}))),
    )
    .await
    .unwrap();
    let space = space.id;
    let space_id: i64 = sqlx::query_scalar("SELECT id FROM public.spaces WHERE external_id=$1")
        .bind(&space)
        .fetch_one(&pool)
        .await
        .unwrap();
    for person in [lead, moderator, member] {
        sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
            .bind(space_id)
            .bind(person.user.id)
            .execute(&pool)
            .await
            .unwrap();
    }
    let detail = |who: &Principal| {
        get_space(
            State(state.clone()),
            Extension(who.clone()),
            Path(space.clone()),
        )
    };
    let channel_bits = |seen: &Value, name: &str| -> Option<i64> {
        seen["channels"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .map(|c| c["permissions"].as_str().unwrap().parse().unwrap())
    };
    let new_role = |who: &Principal, body: Value| {
        create_role(
            State(state.clone()),
            Extension(who.clone()),
            Path(space.clone()),
            Json(from(body)),
        )
    };
    let assign = |who: &Principal, target: &Principal, roles: Vec<&str>| {
        set_member_roles(
            State(state.clone()),
            Extension(who.clone()),
            Path((space.clone(), target.user.external_id.clone())),
            Json(from(json!({ "roleIds": roles }))),
        )
    };

    // The space starts with @everyone holding the default bits.
    let Json(seen) = detail(member).await.unwrap();
    assert_eq!(
        seen["roles"],
        json!([{"id":space,"name":"@everyone","color":null,"position":0,
                "permissions":permissions::EVERYONE_DEFAULT.to_string(),"everyone":true}])
    );
    assert_eq!(
        channel_bits(&seen, "general"),
        Some(permissions::EVERYONE_DEFAULT)
    );

    // Only Manage roles creates roles; templates fill the bits.
    let refused = new_role(member, json!({"template":"moderator"}))
        .await
        .unwrap_err();
    assert_eq!(refused.status, StatusCode::NOT_FOUND);
    let (_, Json(moderators)) = new_role(owner, json!({"template":"moderator"}))
        .await
        .unwrap();
    let moderators = serde_json::to_value(moderators).unwrap();
    assert_eq!(moderators["name"], "Moderator");
    assert_eq!(moderators["permissions"], "23068768");
    let lead_bits = permissions::MANAGE_ROLES | permissions::VIEW_SETTINGS;
    let (_, Json(leads)) = new_role(
        owner,
        json!({"name":"Lead","color":0x4E7835,"permissions":lead_bits.to_string()}),
    )
    .await
    .unwrap();
    let leads = serde_json::to_value(leads).unwrap();
    let (moderators, leads) = (
        moderators["id"].as_str().unwrap().to_owned(),
        leads["id"].as_str().unwrap().to_owned(),
    );
    // New roles start just above @everyone; put Lead on top.
    let _ = order_roles(
        State(state.clone()),
        Extension(owner.clone()),
        Path(space.clone()),
        Json(from(json!({"roles":[leads, moderators]}))),
    )
    .await
    .unwrap();
    let _ = assign(owner, lead, vec![&leads]).await.unwrap();
    let _ = assign(owner, moderator, vec![&moderators]).await.unwrap();

    let Json(seen) = detail(lead).await.unwrap();
    assert_eq!(
        seen["space"]["permissions"],
        (permissions::EVERYONE_DEFAULT | lead_bits).to_string()
    );
    let names: Vec<&str> = seen["roles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Lead", "Moderator", "@everyone"]);
    let member_roles = |seen: &Value, who: &Principal| {
        seen["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == who.user.external_id.as_str())
            .unwrap()["roleIds"]
            .clone()
    };
    assert_eq!(member_roles(&seen, moderator), json!([moderators]));
    assert_eq!(member_roles(&seen, owner), json!([]));

    // The hierarchy: a Lead edits roles below it, never its own, and grants
    // only bits it holds.
    let edit = |who: &Principal, role: &str, body: Value| {
        update_role(
            State(state.clone()),
            Extension(who.clone()),
            Path((space.clone(), role.to_owned())),
            Json(from(body)),
        )
    };
    let hierarchy = |error: ApiError| {
        assert_eq!(
            (error.status, error.message),
            (StatusCode::FORBIDDEN, "role hierarchy")
        )
    };
    hierarchy(
        edit(lead, &leads, json!({"name":"Boss"}))
            .await
            .unwrap_err(),
    );
    hierarchy(
        edit(lead, &moderators, json!({"permissions":"8388608"}))
            .await
            .unwrap_err(),
    );
    let Json(renamed) = edit(lead, &moderators, json!({"name":"Mods","color":null}))
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(renamed).unwrap()["permissions"],
        "23068768"
    );
    hierarchy(assign(lead, owner, vec![&moderators]).await.unwrap_err());
    // Removing a role at your own rank leaves it in place.
    let Json(kept) = assign(lead, lead, vec![]).await.unwrap();
    assert_eq!(kept["roleIds"], json!([leads]));
    // Moderators remove members, but not anyone ranked at or above them.
    hierarchy(
        remove_space_member(
            State(state.clone()),
            Extension(moderator.clone()),
            Path((space.clone(), lead.user.external_id.clone())),
        )
        .await
        .unwrap_err(),
    );

    // Overwrites: a read-only channel for everyone but moderators.
    let (_, Json(news)) = create_channel(
        State(state.clone()),
        Extension(owner.clone()),
        Path(space.clone()),
        Json(from(json!({"name":"news","private":false}))),
    )
    .await
    .unwrap();
    let overwrite = |who: &Principal, kind: &str, id: &str, allow: i64, deny: i64| {
        put_overwrite(
            State(state.clone()),
            Extension(who.clone()),
            Path((
                space.clone(),
                news.id.clone(),
                kind.to_owned(),
                id.to_owned(),
            )),
            Json(from(
                json!({"allow":allow.to_string(),"deny":deny.to_string()}),
            )),
        )
    };
    let _ = overwrite(owner, "role", &space, 0, 2).await.unwrap();
    let _ = overwrite(owner, "role", &moderators, 2, 0).await.unwrap();
    let Json(seen) = detail(member).await.unwrap();
    let bits = channel_bits(&seen, "news").unwrap();
    // Without Send messages, Attach files and Mention everyone go too.
    assert_eq!(bits & 0b10110, 0);
    assert_eq!(bits & 0b1001, 0b1001);
    let Json(seen) = detail(moderator).await.unwrap();
    assert_eq!(channel_bits(&seen, "news").unwrap() & 0b10110, 0b10110);
    // A Lead can't allow a bit it doesn't hold (Manage messages).
    hierarchy(overwrite(lead, "role", &space, 64, 2).await.unwrap_err());

    // Hiding the channel from @everyone hides it everywhere it's listed,
    // except from a member allowed back in and from the owner.
    let _ = overwrite(owner, "role", &space, 0, 3).await.unwrap();
    let Json(seen) = detail(member).await.unwrap();
    assert_eq!(channel_bits(&seen, "news"), None);
    let visible: bool = sqlx::query_scalar(
        "SELECT public.can_view_channel(c.id,$2) FROM public.channels c WHERE c.external_id=$1",
    )
    .bind(&news.id)
    .bind(member.user.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!visible);
    let _ = overwrite(owner, "member", &member.user.external_id, 1, 0)
        .await
        .unwrap();
    let Json(seen) = detail(member).await.unwrap();
    assert_eq!(channel_bits(&seen, "news").map(|bits| bits & 3), Some(1));
    let Json(seen) = detail(owner).await.unwrap();
    assert!(channel_bits(&seen, "news").is_some());

    // The audit log lists changes, newest first, to those allowed to read it.
    // Non-administrators do not see channel entries for channels they cannot view.
    let log = |who: &Principal| {
        audit_log(
            State(state.clone()),
            Extension(who.clone()),
            Path(space.clone()),
            Query(from(json!({}))),
        )
    };
    assert_eq!(log(member).await.unwrap_err().status, StatusCode::NOT_FOUND);
    let Json(owner_entries) = log(owner).await.unwrap();
    let owner_actions: Vec<&str> = owner_entries["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    assert_eq!(
        owner_actions,
        [
            "channel.overwrite",
            "channel.overwrite",
            "channel.overwrite",
            "channel.overwrite",
            "channel.create",
            "role.update",
            "member.roles",
            "member.roles",
            "role.order",
            "role.create",
            "role.create",
        ]
    );
    assert_eq!(owner_entries["entries"][5]["actor"]["username"], "lead");
    assert_eq!(
        owner_entries["entries"][5]["changes"],
        json!([{"key":"name","old":"Moderator","new":"Mods"}])
    );
    let Json(mod_entries) = log(moderator).await.unwrap();
    let mod_actions: Vec<&str> = mod_entries["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    assert_eq!(
        mod_actions,
        [
            "role.update",
            "member.roles",
            "member.roles",
            "role.order",
            "role.create",
            "role.create",
        ]
    );
    // A non-administrator with Manage roles cannot target hidden channels or
    // apply member overwrites to someone ranked at or above them.
    assert_eq!(
        overwrite(lead, "member", &lead.user.external_id, 1, 0)
            .await
            .unwrap_err()
            .status,
        StatusCode::NOT_FOUND
    );
    let _ = overwrite(owner, "member", &lead.user.external_id, 1, 0)
        .await
        .unwrap();
    hierarchy(
        overwrite(lead, "member", &owner.user.external_id, 0, 2)
            .await
            .unwrap_err(),
    );

    // Deleting a role removes it from members and its overwrites.
    delete_role(
        State(state.clone()),
        Extension(lead.clone()),
        Path((space.clone(), moderators.clone())),
    )
    .await
    .unwrap();
    let Json(seen) = detail(owner).await.unwrap();
    assert_eq!(member_roles(&seen, moderator), json!([]));
    assert_eq!(seen["roles"].as_array().unwrap().len(), 2);
    let Json(seen) = detail(moderator).await.unwrap();
    assert_eq!(channel_bits(&seen, "news"), None);

    // The app-review account only reads spaces it doesn't own, even where an
    // overwrite allows it to post; in its own space it holds everything.
    let _ = overwrite(owner, "member", &member.user.external_id, 3, 0)
        .await
        .unwrap();
    sqlx::query("UPDATE public.users SET review_account=true WHERE id=$1")
        .bind(member.user.id)
        .execute(&pool)
        .await
        .unwrap();
    let Json(seen) = detail(member).await.unwrap();
    assert_eq!(seen["space"]["permissions"], "1");
    assert_eq!(channel_bits(&seen, "general"), Some(1));
    assert_eq!(channel_bits(&seen, "news"), Some(1));
    let held: Vec<i64> = sqlx::query_scalar(
        "SELECT public.channel_permissions(c.id,$2) FROM public.channels c
         WHERE c.space_id=$1 AND c.name IN ('general','news') ORDER BY c.name",
    )
    .bind(space_id)
    .bind(member.user.id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(held, [1, 1]);
    let (_, Json(own)) = create_space(
        State(state.clone()),
        Extension(member.clone()),
        Json(from(json!({"name":"Review"}))),
    )
    .await
    .unwrap();
    let Json(seen) = get_space(
        State(state.clone()),
        Extension(member.clone()),
        Path(own.id),
    )
    .await
    .unwrap();
    assert_eq!(seen["space"]["permissions"], permissions::ALL.to_string());
    assert_eq!(channel_bits(&seen, "general"), Some(permissions::ALL));

    pool.close().await;
    admin
        .execute(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE {database} WITH (FORCE)"
        )))
        .await
        .unwrap();
}
