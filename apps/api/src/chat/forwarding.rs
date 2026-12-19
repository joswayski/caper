//! Live, read-only sharing of a message and its replies. Destination access is
//! sufficient to read this conversation, never the source channel's history.
use super::*;
use crate::spaces::channel_access;
use sqlx::{Postgres, Transaction};

/// Forwards of one original, in total and by any one account. Projection
/// rewrites every forward whenever the original changes.
pub(crate) const MAX_FORWARDS: i64 = 100;
pub(crate) const MAX_FORWARDS_PER_ACCOUNT: i64 = 10;

#[cfg(test)]
mod tests;

/// Where a forwarded original was posted, as a snapshot's `origin`: a public
/// channel by name, but never a private channel's or a DM's name, since
/// everyone reading the forward sees it. `$c` is the source channel's alias.
macro_rules! origin_sql {
    ($c:ident) => {
        concat!(
            "CASE WHEN ",
            stringify!($c),
            ".space_id IS NULL THEN jsonb_build_object('kind','direct') WHEN ",
            stringify!($c),
            ".private THEN jsonb_build_object('kind','private') ELSE jsonb_build_object('kind','channel','name',",
            stringify!($c),
            ".name) END"
        )
    };
}

/// A forward's view of its original, or a tombstone once the original is gone.
fn snapshot(
    original: Option<Value>,
    head: i64,
    avatar: Option<i16>,
    name: Option<&str>,
    origin: Value,
) -> Value {
    match original {
        Some(original) => json!({
            "message": shared_message(enrich_author(original, avatar, name)),
            "seq": head.to_string(),
            "origin": origin,
        }),
        None => json!({"message":null,"seq":"0"}),
    }
}

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/chat/forward-destinations", get(destinations))
        .route("/api/chat/channels/{channel}/forwards", post(send_forward))
        .route(
            "/api/chat/channels/{channel}/forwards/{message}/thread",
            get(thread),
        )
}

fn not_found() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "message not found")
}

async fn destinations(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let chat = enabled(&state)?;
    let user = request_user(&chat.pool, &headers)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "sign in required"))?;
    // Most recent conversation first (the share pickers keep this order;
    // forward pickers sort by name), then by name.
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT destination FROM (
         SELECT jsonb_build_object('id',c.external_id,'name',c.name,'spaceId',s.external_id,'spaceName',s.name,'direct',false) destination,
           (SELECT max(m.created_at) FROM public.messages m WHERE m.channel_id=c.id) latest, c.name
         FROM public.channels c JOIN public.spaces s ON s.id=c.space_id
         WHERE c.deleted_at IS NULL AND s.deleted_at IS NULL AND NOT s.demo
           AND EXISTS(SELECT 1 FROM public.space_members sm WHERE sm.space_id=s.id AND sm.user_id=$1 AND sm.deleted_at IS NULL)
           AND EXISTS(SELECT 1 FROM public.channel_joins cj WHERE cj.channel_id=c.id AND cj.user_id=$1 AND cj.deleted_at IS NULL)
           AND (public.channel_permissions(c.id,$1) & ($2 | 1::bigint)) = ($2 | 1::bigint)
         UNION ALL
         SELECT jsonb_build_object('id',c.external_id,'name',u.display_name,'spaceName','Direct messages','direct',true),
           (SELECT max(m.created_at) FROM public.messages m WHERE m.channel_id=c.id), u.display_name
         FROM public.direct_conversations d JOIN public.channels c ON c.id=d.channel_id
         JOIN public.users u ON u.id=CASE WHEN d.low_user_id=$1 THEN d.high_user_id ELSE d.low_user_id END
         WHERE $1 IN(d.low_user_id,d.high_user_id) AND c.deleted_at IS NULL AND u.deleted_at IS NULL
           AND (d.accepted_at IS NOT NULL OR d.requested_by=$1 OR d.declined_at IS NULL)
           AND NOT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.deleted_at IS NULL
             AND ((b.blocker_id=$1 AND b.blocked_id=u.id) OR (b.blocker_id=u.id AND b.blocked_id=$1)))
         UNION ALL
         SELECT jsonb_build_object('id',c.external_id,'name',gt.title,'spaceName','Direct messages','direct',true,'group',true),
           (SELECT max(m.created_at) FROM public.messages m WHERE m.channel_id=c.id), gt.title
         FROM public.direct_groups g JOIN public.channels c ON c.id=g.channel_id
         CROSS JOIN LATERAL (SELECT public.direct_group_title(c.id,$1) AS title) gt
         WHERE c.deleted_at IS NULL AND public.direct_group_member(c.id,$1)
         ) destinations ORDER BY latest DESC NULLS LAST, name",
    )
    .bind(user)
    .bind(permissions::SEND_MESSAGES)
    .fetch_all(&chat.pool)
    .await
    .map_err(database_error)?;
    Ok(Json(json!({"destinations":rows})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ForwardInput {
    pub(crate) source_channel_id: String,
    pub(crate) source_message_id: String,
    pub(crate) client_message_id: Uuid,
    #[serde(default)]
    pub(crate) text: String,
}

async fn send_forward(
    State(state): State<AppState>,
    Path(channel): Path<String>,
    headers: HeaderMap,
    Json(input): Json<ForwardInput>,
) -> Result<axum::response::Response, ApiError> {
    let chat = enabled(&state)?;
    let payload = persist_forward(
        &chat.pool,
        Some(chat),
        &channel,
        sender_token(&headers)?,
        input,
    )
    .await?;
    chat.wake.notify_one();
    Ok(crate::pictures::signed_json(
        assets::sign_attachments(
            crate::chat::with_pictures(&chat.pool, payload).await,
            chat.cdn.as_deref(),
        ),
        chat.cdn.as_deref(),
    ))
}

// Match membership mutations' space -> channel order. Opposite-direction
// forwards lock the spaces and channels canonically rather than source first.
pub(super) async fn lock_spaces(
    tx: &mut Transaction<'_, Postgres>,
    channels: &[i64],
) -> Result<(), ApiError> {
    sqlx::query("SELECT id FROM public.spaces WHERE id IN(SELECT space_id FROM public.channels WHERE id=ANY($1)) ORDER BY id FOR SHARE")
        .bind(channels).fetch_all(&mut **tx).await.map_err(database_error)?;
    Ok(())
}

async fn persist_forward(
    pool: &PgPool,
    chat: Option<&Chat>,
    channel: &str,
    token: &str,
    input: ForwardInput,
) -> Result<Value, ApiError> {
    let mut tx = pool.begin().await.map_err(database_error)?;
    let sender = authorize_sender(&mut tx, token).await?;
    let (payload, written, read_by) = forward_as(&mut tx, sender, channel, input, true).await?;
    tx.commit().await.map_err(database_error)?;
    after_send(pool, chat, written, read_by).await;
    Ok(payload)
}

/// Writes a forward of `input`'s message into `channel` as `sender` inside
/// `tx`, like `send_as`: the caller commits, then calls `after_send` with the
/// returned flags. Scheduled forwards are sent through here too.
pub(crate) async fn forward_as(
    tx: &mut Transaction<'_, Postgres>,
    sender: Sender,
    channel: &str,
    input: ForwardInput,
    rate_limited: bool,
) -> Result<(Value, bool, Option<i64>), ApiError> {
    let content = if input.text.is_empty() {
        json!({"version":1,"type":"text","text":""})
    } else {
        prepare_text(&input.text)?
    };
    let (session, author_id, name, user, avatar_id, _) = sender;
    // Include the canonical original in the lock set when re-forwarding. This
    // closes the create/update race even if the sender cannot browse its space.
    let source: (i64, i64) = sqlx::query_as("SELECT original.id,original.channel_id FROM public.messages selected JOIN public.channels c ON c.id=selected.channel_id JOIN public.messages original ON original.id=COALESCE(selected.forward_source_id,selected.id) WHERE c.external_id=$1 AND selected.external_id=$2")
        .bind(&input.source_channel_id).bind(&input.source_message_id).fetch_optional(&mut **tx).await.map_err(database_error)?.ok_or_else(not_found)?;
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM public.channels WHERE external_id=ANY($1) OR id=$2 ORDER BY id",
    )
    .bind([channel, input.source_channel_id.as_str()])
    .bind(source.1)
    .fetch_all(&mut **tx)
    .await
    .map_err(database_error)?;
    lock_spaces(tx, &ids).await?;
    sqlx::query("SELECT id FROM public.channels WHERE id=ANY($1) ORDER BY id FOR UPDATE")
        .bind(&ids)
        .fetch_all(&mut **tx)
        .await
        .map_err(database_error)?;
    // Use the locked connection: borrowing another pool connection here can
    // exhaust the pool when concurrent forwards each hold a transaction.
    channel_access(&mut **tx, &input.source_channel_id, user).await?;
    // Destination participation and channel bits in one statement so
    // `channel_permissions` is evaluated once under the locks.
    let (destination_id, head, destination_space_id, bits): (i64, i64, Option<i64>, Option<i64>) =
        sqlx::query_as(
            "SELECT c.id,c.last_seq,c.space_id,NULLIF(p.bits,0)
             FROM public.channels c LEFT JOIN public.spaces s ON s.id=c.space_id
             CROSS JOIN LATERAL (SELECT CASE WHEN c.space_id IS NULL OR $2::bigint IS NULL THEN NULL ELSE public.channel_permissions(c.id,$2) END AS bits OFFSET 0) p
             WHERE c.external_id=$1 AND c.deleted_at IS NULL AND $2::bigint IS NOT NULL
               AND ((s.deleted_at IS NULL AND NOT s.demo
                     AND EXISTS(SELECT 1 FROM public.space_members sm WHERE sm.space_id=s.id AND sm.user_id=$2 AND sm.deleted_at IS NULL)
                     AND p.bits&1<>0
                     AND EXISTS(SELECT 1 FROM public.channel_joins cj WHERE cj.channel_id=c.id AND cj.user_id=$2 AND cj.deleted_at IS NULL))
                    OR (c.space_id IS NULL AND EXISTS(SELECT 1 FROM public.direct_conversations d
                        JOIN public.users lo ON lo.id=d.low_user_id JOIN public.users hi ON hi.id=d.high_user_id
                        WHERE d.channel_id=c.id AND $2 IN (d.low_user_id,d.high_user_id) AND lo.deleted_at IS NULL AND hi.deleted_at IS NULL))
                    OR (c.space_id IS NULL AND public.direct_group_member(c.id,$2))
                    OR ((s.id IS NULL OR (s.deleted_at IS NULL AND NOT s.demo)) AND public.feedback_access(c.id,$2)))",
        )
        .bind(channel)
        .bind(user)
        .fetch_optional(&mut **tx)
        .await
        .map_err(database_error)?
        .ok_or_else(crate::spaces::not_found)?;
    permissions::require(bits, permissions::SEND_MESSAGES)?;
    // Forwards are sends: blocks and message requests gate them the same way.
    if let (None, Some(user)) = (destination_space_id, user) {
        crate::direct::authorize_send(tx, destination_id, user).await?;
    }
    // Reading a forward is also permission to forward its original again.
    // No client-provided source payload or source-access bypass is accepted.
    let source = source.0;
    let forward = source_snapshot(tx, source, &input.source_message_id)
        .await?
        .ok_or_else(not_found)?;
    let shown = &forward["message"]["content"];
    if shown["attachments"]
        .as_array()
        .is_some_and(|files| !files.is_empty())
        || shown.get("gif").is_some()
    {
        permissions::require(bits, permissions::ATTACH_FILES)?;
    }
    let hash = Sha256::digest(
        serde_json::to_vec(&json!({"source":source,"text":input.text}))
            .map_err(|_| unavailable())?,
    )
    .to_vec();
    let existing: Option<(i64, Option<i64>, Vec<u8>, Value)> = sqlx::query_as(
        "SELECT m.session_id, m.user_id, m.request_hash, m.payload
         FROM public.messages m
         WHERE m.channel_id = $1 AND m.client_message_id = $2",
    )
    .bind(destination_id)
    .bind(input.client_message_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(database_error)?;
    if let Some((sender, sender_user, original, mut payload)) = existing {
        let same_sender = match (user, sender_user) {
            (Some(current), Some(previous)) => current == previous,
            (None, None) => sender == session,
            _ => false,
        };
        if !same_sender || original != hash {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "retry key already used for a different forward",
            ));
        }
        payload["forward"] = if payload["deletedAt"].is_string() {
            json!({"message":null,"seq":"0"})
        } else {
            forward
        };
        return Ok((
            enrich_author(payload, avatar_id, user.map(|_| name.as_str())),
            false,
            None,
        ));
    }
    // Scheduled forwards skip the send budgets and don't count toward them,
    // like scheduled sends.
    if rate_limited {
        let (global, personal): (i64, i64) = sqlx::query_as("SELECT count(*),count(*) FILTER(WHERE m.session_id=$2 OR m.user_id=$3) FROM public.messages m WHERE m.channel_id=$1 AND m.created_at>now()-interval '1 minute' AND NOT m.scheduled")
            .bind(destination_id).bind(session).bind(user).fetch_one(&mut **tx).await.map_err(database_error)?;
        if global >= 120 || personal >= 30 {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "sending too quickly; try again shortly",
            ));
        }
    }
    // Each reaction, edit or reply on an original rewrites every forward of it,
    // so bound that fan-out per original and per forwarding account.
    let (forwards, yours): (i64, i64) = sqlx::query_as("SELECT count(*),count(*) FILTER(WHERE m.session_id=$2 OR m.user_id=$3) FROM public.messages m WHERE m.forward_source_id=$1 AND m.deleted_at IS NULL")
        .bind(source).bind(session).bind(user).fetch_one(&mut **tx).await.map_err(database_error)?;
    if forwards >= MAX_FORWARDS || yours >= MAX_FORWARDS_PER_ACCOUNT {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "this message can't be forwarded again",
        ));
    }
    // Mentions in the note are highlighted and open profile cards like any
    // message's. The forward notifies as a message; its note's mentions don't.
    let mut found = mentions::parse(
        content["text"].as_str().unwrap_or(&input.text),
        destination_space_id.is_some(),
    );
    without_everyone(&mut found, bits);
    // A note can't report anything, so its @feedback stays plain text.
    found.retain(|mention| *mention != Mention::Feedback);
    let content = with_mentions(tx, content, &found, destination_space_id, user).await?;
    let seq = head + 1;
    let payload = json!({"id":random_id(15),"channelId":channel,"seq":seq.to_string(),"author":{"id":author_id,"name":name,"isGuest":false,"avatarId":avatar_id},"content":content,"createdAt":Utc::now().to_rfc3339(),"clientMessageId":input.client_message_id,"forward":forward,"forwardSeq":seq.to_string()});
    let message_id: i64 = sqlx::query_scalar("INSERT INTO public.messages(external_id,channel_id,session_id,user_id,client_message_id,request_hash,channel_seq,payload,forward_source_id,scheduled) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) RETURNING id")
        .bind(payload["id"].as_str()).bind(destination_id).bind(session).bind(user).bind(input.client_message_id).bind(hash).bind(seq).bind(&payload).bind(source).bind(!rate_limited).fetch_one(&mut **tx).await.map_err(database_error)?;
    // A forward is a new message in the destination, so it notifies like one.
    if user.is_some() {
        crate::push::enqueue(tx, message_id)
            .await
            .map_err(database_error)?;
    }
    sqlx::query("INSERT INTO public.channel_events(channel_id,seq,payload) VALUES($1,$2,$3)")
        .bind(destination_id).bind(seq).bind(json!({"type":"message.created","schemaVersion":1,"channelId":channel,"seq":seq.to_string(),"message":payload})).execute(&mut **tx).await.map_err(database_error)?;
    sqlx::query("UPDATE public.channels SET last_seq=$2 WHERE id=$1")
        .bind(destination_id)
        .bind(seq)
        .execute(&mut **tx)
        .await
        .map_err(database_error)?;
    if destination_space_id.is_none() {
        sqlx::query("INSERT INTO public.direct_reads(channel_id,user_id,seq) SELECT $1,$2,$3 WHERE EXISTS(SELECT 1 FROM public.direct_conversations d WHERE d.channel_id=$1 AND $2 IN (d.low_user_id,d.high_user_id)) OR public.direct_group_member($1,$2) ON CONFLICT(channel_id,user_id) DO UPDATE SET seq=GREATEST(direct_reads.seq,EXCLUDED.seq)")
            .bind(destination_id).bind(user).bind(seq).execute(&mut **tx).await.map_err(database_error)?;
    }
    // The DM author's read position moved, as with `send_as`.
    Ok((
        payload,
        true,
        user.filter(|_| destination_space_id.is_none()),
    ))
}

// The projection shares content and conversation participants, but never pins,
// parent/sibling access, or another forwarded wrapper.
fn shared_message(mut message: Value) -> Value {
    if let Some(object) = message.as_object_mut() {
        if object.remove("threadRootId").is_some() {
            object.remove("thread");
        }
        for key in [
            "broadcast",
            "pin",
            "pinSeq",
            "forward",
            "forwardSeq",
            "replyTo",
        ] {
            object.remove(key);
        }
    }
    message
}

/// An original's payload, channel head, author avatar and name, and origin.
type SnapshotRow = (Value, i64, Option<i16>, Option<String>, Value);

async fn source_snapshot(
    tx: &mut Transaction<'_, Postgres>,
    source: i64,
    selected: &str,
) -> Result<Option<Value>, ApiError> {
    // The selected wrapper is the grant, not just a way to find the original.
    // Recheck under channel locks: deletion may have won while we waited.
    let row: Option<SnapshotRow> = sqlx::query_as(concat!("SELECT m.payload,c.last_seq,u.avatar_id,u.display_name,", origin_sql!(c), " FROM public.messages m JOIN public.messages selected ON selected.external_id=$2 AND selected.deleted_at IS NULL JOIN public.channels c ON c.id=m.channel_id LEFT JOIN public.spaces s ON s.id=c.space_id LEFT JOIN public.users u ON u.id=m.user_id AND u.deleted_at IS NULL WHERE m.id=$1 AND m.deleted_at IS NULL AND c.deleted_at IS NULL AND (c.space_id IS NULL OR s.deleted_at IS NULL)"))
        .bind(source).bind(selected).fetch_optional(&mut **tx).await.map_err(database_error)?;
    Ok(row.map(|(message, head, avatar, name, origin)| {
        snapshot(Some(message), head, avatar, name.as_deref(), origin)
    }))
}

/// One forward and its source: forward id, source payload (absent when the
/// source's conversation is gone), source channel head, author avatar and
/// name, and where the source was posted.
type ForwardSourceRow = (
    String,
    Option<Value>,
    i64,
    Option<i16>,
    Option<String>,
    Value,
);

pub(super) async fn hydrate(
    tx: &mut Transaction<'_, Postgres>,
    messages: &mut [Value],
) -> Result<(), ApiError> {
    let ids: Vec<&str> = messages
        .iter()
        .filter(|message| message.get("forward").is_some())
        .filter_map(|message| message["id"].as_str())
        .collect();
    if ids.is_empty() {
        return Ok(());
    }
    // Hydrate the whole page in one round trip, including repeated sources.
    // Keep unavailable sources in the result so cached content is cleared.
    let rows: Vec<ForwardSourceRow> = sqlx::query_as(concat!(
        "SELECT f.external_id,
                CASE WHEN f.deleted_at IS NULL AND m.deleted_at IS NULL AND c.deleted_at IS NULL AND (c.space_id IS NULL OR s.deleted_at IS NULL) THEN m.payload END,
                c.last_seq,u.avatar_id,u.display_name,",
        origin_sql!(c),
        " FROM public.messages f JOIN public.messages m ON m.id=f.forward_source_id
         JOIN public.channels c ON c.id=m.channel_id LEFT JOIN public.spaces s ON s.id=c.space_id
         LEFT JOIN public.users u ON u.id=m.user_id AND u.deleted_at IS NULL
         WHERE f.external_id=ANY($1)"
    ))
    .bind(ids)
    .fetch_all(&mut **tx)
    .await
    .map_err(database_error)?;
    let snapshots: std::collections::HashMap<_, _> = rows
        .into_iter()
        .map(|(id, payload, head, avatar, name, origin)| {
            (id, snapshot(payload, head, avatar, name.as_deref(), origin))
        })
        .collect();
    for message in messages {
        if let Some(snapshot) = message["id"].as_str().and_then(|id| snapshots.get(id)) {
            message["forward"] = snapshot.clone();
        }
    }
    Ok(())
}

async fn thread(
    State(state): State<AppState>,
    Path((channel, message)): Path<(String, String)>,
    Query(query): Query<HistoryQuery>,
    headers: HeaderMap,
) -> Result<axum::response::Response, ApiError> {
    let chat = enabled(&state)?;
    let user = request_user(&chat.pool, &headers).await?;
    let before = query.before.as_deref().map(cursor).transpose()?;
    let mut tx = chat.pool.begin().await.map_err(database_error)?;
    let id: i64 = sqlx::query_scalar("SELECT id FROM public.channels WHERE external_id=$1")
        .bind(&channel)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?
        .ok_or_else(not_found)?;
    lock_spaces(&mut tx, &[id]).await?;
    sqlx::query("SELECT id FROM public.channels WHERE id=$1 FOR SHARE")
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .map_err(database_error)?;
    channel_access(&mut *tx, &channel, user).await?;
    let source: i64 = sqlx::query_scalar("SELECT forward_source_id FROM public.messages WHERE channel_id=$1 AND external_id=$2 AND forward_source_id IS NOT NULL AND deleted_at IS NULL")
        .bind(id).bind(&message).fetch_optional(&mut *tx).await.map_err(database_error)?.ok_or_else(not_found)?;
    // One repeatable snapshot for the root, replies, and their source cursor.
    // The destination grant authorizes only direct children of this original.
    let rows: Vec<(Value, Option<i16>, i64, Option<String>)> = sqlx::query_as("SELECT m.payload,u.avatar_id,c.last_seq,u.display_name FROM public.messages root JOIN public.channels c ON c.id=root.channel_id LEFT JOIN public.spaces s ON s.id=c.space_id JOIN public.messages m ON m.channel_id=root.channel_id AND (m.id=root.id OR m.thread_root_id=root.id) LEFT JOIN public.users u ON u.id=m.user_id AND u.deleted_at IS NULL WHERE root.id=$1 AND root.deleted_at IS NULL AND c.deleted_at IS NULL AND (c.space_id IS NULL OR s.deleted_at IS NULL) AND (m.id=root.id OR $2::bigint IS NULL OR m.channel_seq<$2) ORDER BY (m.id=root.id) DESC,m.channel_seq DESC LIMIT $3")
        .bind(source).bind(before).bind(PAGE+2).fetch_all(&mut *tx).await.map_err(database_error)?;
    let mut root = Value::Null;
    let mut source = Value::Null;
    let mut replies = Vec::new();
    let mut head = "0".to_owned();
    for (payload, avatar, cursor, name) in rows {
        head = cursor.to_string();
        let original = enrich_author(payload, avatar, name.as_deref());
        // The first row is always the selected original, not a guessed root.
        if root.is_null() {
            // Destination access shares only the excerpt. Navigation metadata,
            // including a reply's real parent, requires source access as well.
            match channel_access(
                &mut *tx,
                original["channelId"].as_str().ok_or_else(unavailable)?,
                user,
            )
            .await
            {
                Ok(access) => {
                    let space: Option<String> =
                        sqlx::query_scalar("SELECT external_id FROM public.spaces WHERE id=$1")
                            .bind(access.space_id)
                            .fetch_optional(&mut *tx)
                            .await
                            .map_err(database_error)?;
                    source = json!({"spaceId":space,"message":original});
                }
                Err(error) if error.status == StatusCode::NOT_FOUND => {}
                Err(error) => return Err(error),
            }
            root = shared_message(original);
        } else {
            replies.push(shared_message(original));
        }
    }
    let more = replies.len() > PAGE as usize;
    replies.truncate(PAGE as usize);
    replies.reverse();
    hydrate(&mut tx, &mut replies).await?;
    // Release the locks before reading assets on another pooled connection.
    drop(tx);
    // The root, replies and source excerpt leave like history does: current
    // pictures, deleted files marked, and fresh attachment URLs.
    let mut messages = replies;
    messages.push(root);
    let excerpt = source.get_mut("message").map(Value::take);
    let has_excerpt = excerpt.is_some();
    messages.extend(excerpt);
    deliver(&chat.pool, chat.cdn.as_deref(), &mut messages).await?;
    if has_excerpt {
        source["message"] = messages.pop().unwrap_or_default();
    }
    let root = messages.pop().unwrap_or_default();
    Ok(crate::pictures::signed_json(
        json!({"root":root,"messages":messages,"cursor":head,"hasMore":more,"source":source}),
        chat.cdn.as_deref(),
    ))
}

/// Extracts source message IDs whose forwarded copies may need projection from
/// already-claimed outbox payloads.
pub(super) fn event_targets<'a>(payloads: impl IntoIterator<Item = &'a Value>) -> Vec<String> {
    let mut targets = Vec::new();
    for payload in payloads {
        match payload["type"].as_str() {
            Some("message.created") => {
                // Newly created messages cannot have pre-existing forwards,
                // but a thread reply updates a forwarded parent's thread count.
                if let Some(id) = payload["message"]["threadRootId"].as_str() {
                    targets.push(id.to_owned());
                }
            }
            Some("message.edited") => {
                if let Some(id) = payload["message"]["id"].as_str() {
                    targets.push(id.to_owned());
                }
                if let Some(id) = payload["message"]["threadRootId"].as_str() {
                    targets.push(id.to_owned());
                }
            }
            Some("message.reactions") | Some("message.attachments") => {
                if let Some(id) = payload["messageId"].as_str() {
                    targets.push(id.to_owned());
                }
            }
            _ => {}
        }
    }
    targets
}

/// Read-only check for whether any message in `targets` (or its thread root)
/// currently has a live forward in a non-deleted destination channel.
pub(super) async fn has_live_forwards<'e>(
    executor: impl sqlx::PgExecutor<'e>,
    targets: &[String],
) -> Result<bool, ApiError> {
    if targets.is_empty() {
        return Ok(false);
    }
    sqlx::query_scalar(
        "WITH expanded(external_id) AS (
           SELECT unnest($1::text[])
           UNION
           SELECT root.external_id FROM public.messages m
           JOIN public.messages root ON root.id=m.thread_root_id
           WHERE m.external_id=ANY($1)
         )
         SELECT EXISTS(
           SELECT 1
           FROM public.messages f
           JOIN public.messages source ON source.id=f.forward_source_id
           JOIN expanded e ON e.external_id=source.external_id
           JOIN public.channels c ON c.id=f.channel_id
           WHERE f.deleted_at IS NULL AND c.deleted_at IS NULL
         )",
    )
    .bind(targets)
    .fetch_one(executor)
    .await
    .map_err(database_error)
}

#[cfg(test)]
pub(super) async fn project_events(
    tx: &mut Transaction<'_, Postgres>,
    events: &[super::PendingEvent],
) -> Result<bool, ApiError> {
    project_sources(tx, &event_targets(events.iter().map(|e| &e.2))).await
}

/// Projects current snapshots (including embeds, transcripts, and deleted-channel
/// tombstones) for `targets` into every destination channel that forwarded them.
pub(crate) async fn project_sources(
    tx: &mut Transaction<'_, Postgres>,
    targets: &[String],
) -> Result<bool, ApiError> {
    if targets.is_empty() {
        return Ok(false);
    }
    // Reactions/edits on an original reply also invalidate its parent's view.
    // Expand parent thread roots and find destination channels in one query.
    let pairs: Vec<(i64, String)> = sqlx::query_as(
        "WITH expanded(external_id) AS (
           SELECT unnest($1::text[])
           UNION
           SELECT root.external_id FROM public.messages m
           JOIN public.messages root ON root.id=m.thread_root_id
           WHERE m.external_id=ANY($1)
         )
         SELECT DISTINCT f.channel_id, source.external_id
         FROM public.messages f
         JOIN public.messages source ON source.id=f.forward_source_id
         JOIN expanded e ON e.external_id=source.external_id
         JOIN public.channels c ON c.id=f.channel_id
         WHERE f.deleted_at IS NULL AND c.deleted_at IS NULL
         ORDER BY f.channel_id, source.external_id",
    )
    .bind(targets)
    .fetch_all(&mut **tx)
    .await
    .map_err(database_error)?;
    // Most messages were never forwarded: skip the locks and snapshot read.
    if pairs.is_empty() {
        return Ok(false);
    }
    let mut destinations = Vec::new();
    let mut matched_targets = std::collections::HashSet::new();
    for (channel_id, source_id) in pairs {
        if destinations.last() != Some(&channel_id) {
            destinations.push(channel_id);
        }
        matched_targets.insert(source_id);
    }
    let targets: Vec<String> = matched_targets.into_iter().collect();
    lock_spaces(tx, &destinations).await?;
    sqlx::query("SELECT id FROM public.channels WHERE id=ANY($1) ORDER BY id FOR UPDATE")
        .bind(&destinations)
        .fetch_all(&mut **tx)
        .await
        .map_err(database_error)?;
    // Read source snapshots with the wrappers, not once per forward while
    // holding destination locks. Repeated sources share one statement snapshot.
    type ProjectionRow = (
        i64,
        i64,
        String,
        Value,
        Option<Value>,
        i64,
        Option<i16>,
        Option<String>,
        Value,
    );
    let forwards: Vec<ProjectionRow> = sqlx::query_as(concat!(
        "WITH matched AS (
             SELECT id, thread_root_id FROM public.messages WHERE external_id=ANY($1)
         ), target_ids AS (
             SELECT id FROM matched
             UNION
             SELECT thread_root_id FROM matched WHERE thread_root_id IS NOT NULL
         )
         SELECT f.id,f.channel_id,c.external_id,f.payload,
                CASE WHEN source.deleted_at IS NULL AND sc.deleted_at IS NULL AND (sc.space_id IS NULL OR ss.deleted_at IS NULL) THEN source.payload END,
                sc.last_seq,u.avatar_id,u.display_name,",
        origin_sql!(sc),
        " FROM public.messages f
         JOIN target_ids t ON f.forward_source_id=t.id
         JOIN public.messages source ON source.id=f.forward_source_id
         JOIN public.channels c ON c.id=f.channel_id LEFT JOIN public.spaces s ON s.id=c.space_id
         JOIN public.channels sc ON sc.id=source.channel_id LEFT JOIN public.spaces ss ON ss.id=sc.space_id
         LEFT JOIN public.users u ON u.id=source.user_id AND u.deleted_at IS NULL
         WHERE f.channel_id=ANY($2)
           AND f.deleted_at IS NULL AND c.deleted_at IS NULL AND (c.space_id IS NULL OR s.deleted_at IS NULL)
         ORDER BY f.channel_id,f.id"))
        .bind(targets).bind(&destinations).fetch_all(&mut **tx).await.map_err(database_error)?;
    // Rewrite only forwards whose snapshot changed, in three statements for
    // the whole batch rather than three per forward while holding the locks.
    let mut changed = Vec::new();
    for (id, channel, external, mut payload, source, head, avatar, name, origin) in forwards {
        let snapshot = snapshot(source, head, avatar, name.as_deref(), origin);
        if payload["forward"] != snapshot {
            payload["forward"] = snapshot;
            changed.push((id, channel, external, payload));
        }
    }
    if changed.is_empty() {
        return Ok(true);
    }
    let mut runs = std::collections::BTreeMap::<i64, i64>::new();
    for (_, channel, _, _) in &changed {
        *runs.entry(*channel).or_default() += 1;
    }
    let (channels, counts): (Vec<i64>, Vec<i64>) = runs.into_iter().unzip();
    let heads: Vec<(i64, i64)> = sqlx::query_as(
        "UPDATE public.channels c SET last_seq=c.last_seq+n.count FROM unnest($1::bigint[],$2::bigint[]) n(id,count)
         WHERE c.id=n.id RETURNING c.id,c.last_seq",
    )
    .bind(&channels)
    .bind(&counts)
    .fetch_all(&mut **tx)
    .await
    .map_err(database_error)?;
    // Each channel's revisions continue from its previous head, in forward order.
    let mut next: std::collections::HashMap<i64, i64> = heads.into_iter().collect();
    for (channel, count) in channels.iter().zip(&counts) {
        *next.get_mut(channel).ok_or_else(unavailable)? -= count - 1;
    }
    let (mut ids, mut payloads) = (Vec::new(), Vec::new());
    let (mut event_channels, mut seqs, mut events) = (Vec::new(), Vec::new(), Vec::new());
    for (id, channel, external, mut payload) in changed {
        let head = next.get_mut(&channel).ok_or_else(unavailable)?;
        let seq = *head;
        *head += 1;
        payload["forwardSeq"] = json!(seq.to_string());
        events.push(json!({"type":"message.forward","schemaVersion":1,"channelId":external,"seq":seq.to_string(),"message":&payload}));
        event_channels.push(channel);
        seqs.push(seq);
        ids.push(id);
        payloads.push(payload);
    }
    sqlx::query("UPDATE public.messages m SET payload=u.payload FROM unnest($1::bigint[],$2::jsonb[]) u(id,payload) WHERE m.id=u.id")
        .bind(&ids).bind(&payloads).execute(&mut **tx).await.map_err(database_error)?;
    sqlx::query("INSERT INTO public.channel_events(channel_id,seq,payload) SELECT * FROM unnest($1::bigint[],$2::bigint[],$3::jsonb[])")
        .bind(&event_channels).bind(&seqs).bind(&events).execute(&mut **tx).await.map_err(database_error)?;
    Ok(true)
}
