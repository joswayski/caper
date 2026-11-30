//! A DM's call record: the message "Name started a call." posted by the call's
//! first working join, which the call's end turns into its duration or a
//! missed call. The record is a text message with a `call` object, so builds
//! that predate it show the text; `message.call` sequences its one change.
use crate::{auth::random_id, chat::Chat};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

/// What builds without call records show.
pub(crate) const TEXT: &str = "started a call.";

/// Posts the record for a call `actor` just started in DM `channel`, first
/// ending any record a lost room left open. The caller holds the channel row
/// lock that serializes the DM's joins.
pub(crate) async fn start(
    tx: &mut Transaction<'_, Postgres>,
    channel: i64,
    actor: i64,
) -> Result<(), sqlx::Error> {
    finish_locked(tx, channel, Utc::now()).await?;
    let Some((author, name, avatar)): Option<(String, String, Option<i16>)> = sqlx::query_as(
        "SELECT external_id,display_name,avatar_id FROM public.users
         WHERE id=$1 AND deleted_at IS NULL AND display_name IS NOT NULL",
    )
    .bind(actor)
    .fetch_optional(&mut **tx)
    .await?
    else {
        return Ok(());
    };
    // Messages belong to a chat session; a record reuses the caller's newest
    // one, or adds one no token can ever open.
    let existing: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM public.chat_sessions WHERE user_id=$1 ORDER BY id DESC LIMIT 1",
    )
    .bind(actor)
    .fetch_optional(&mut **tx)
    .await?;
    let session =
        match existing {
            Some(session) => session,
            None => sqlx::query_scalar(
                "INSERT INTO public.chat_sessions (external_id,token_hash,user_id,name,expires_at)
                 VALUES ($1,$2,$3,$4,now()) RETURNING id",
            )
            .bind(random_id(12))
            .bind(Sha256::digest(random_id(32).as_bytes()).as_slice())
            .bind(actor)
            .bind(&name)
            .fetch_one(&mut **tx)
            .await?,
        };
    let (channel_external, head): (String, i64) =
        sqlx::query_as("SELECT external_id,last_seq FROM public.channels WHERE id=$1 FOR UPDATE")
            .bind(channel)
            .fetch_one(&mut **tx)
            .await?;
    let seq = head + 1;
    let id = random_id(15);
    let client_id = Uuid::new_v4();
    let payload = json!({
        "id": id, "channelId": channel_external, "seq": seq.to_string(),
        "author": {"id": author, "name": name, "isGuest": false, "avatarId": avatar},
        "content": {"version": 1, "type": "text", "text": TEXT},
        "createdAt": Utc::now().to_rfc3339(), "clientMessageId": client_id,
        "call": {"endedAt": null, "answered": false},
    });
    let hash = Sha256::digest(format!("\0call\0{id}").as_bytes()).to_vec();
    sqlx::query(
        "INSERT INTO public.messages (external_id,channel_id,session_id,client_message_id,request_hash,channel_seq,payload)
         VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(&id)
    .bind(channel)
    .bind(session)
    .bind(client_id)
    .bind(hash)
    .bind(seq)
    .bind(&payload)
    .execute(&mut **tx)
    .await?;
    // The caller has seen their own record; everyone else gets it as unread.
    sqlx::query(
        "INSERT INTO public.direct_reads (channel_id,user_id,seq) VALUES ($1,$2,$3)
         ON CONFLICT (channel_id,user_id) DO UPDATE SET seq=GREATEST(direct_reads.seq,EXCLUDED.seq)",
    )
    .bind(channel)
    .bind(actor)
    .bind(seq)
    .execute(&mut **tx)
    .await?;
    let event = json!({"type": "message.created", "schemaVersion": 1, "channelId": channel_external, "seq": seq.to_string(), "message": payload});
    append(tx, channel, seq, &event).await
}

/// `actor` joined a call already in progress: unless they started it (from
/// another device), its record counts as answered. Nothing is published until
/// the call ends.
pub(crate) async fn answered(
    tx: &mut Transaction<'_, Postgres>,
    channel: i64,
    actor: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE public.messages SET payload=jsonb_set(payload,'{call,answered}','true')
         WHERE channel_id=$1 AND deleted_at IS NULL AND payload ? 'call'
           AND payload->'call'->>'endedAt' IS NULL
           AND payload->'author'->>'id' IS DISTINCT FROM (SELECT external_id FROM public.users WHERE id=$2)",
    )
    .bind(channel)
    .bind(actor)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Ends the open record of a DM whose call emptied at `ended`. A record created
/// after `ended` belongs to a newer call and stays open. Not a DM, or no open
/// record: nothing changes.
pub(crate) async fn finish(
    pool: &PgPool,
    chat: Option<&Chat>,
    channel: &str,
    ended: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    let id: Option<i64> = sqlx::query_scalar(
        "SELECT c.id FROM public.channels c WHERE c.external_id=$1 AND c.space_id IS NULL
           AND EXISTS (SELECT 1 FROM public.messages m WHERE m.channel_id=c.id AND m.deleted_at IS NULL
               AND m.payload ? 'call' AND m.payload->'call'->>'endedAt' IS NULL)",
    )
    .bind(channel)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(id) = id else {
        return Ok(());
    };
    let changed = finish_locked(&mut tx, id, ended).await?;
    tx.commit().await?;
    if changed && let Some(chat) = chat {
        chat.wake.notify_one();
    }
    Ok(())
}

/// Ends open records in DMs whose call is no longer live (a process exit ends
/// in-memory calls without a leave). `live` lists the media channels with
/// someone in them; records newer than `cutoff` may belong to a join the
/// caller's snapshot missed and stay open.
pub(crate) async fn reconcile(
    pool: &PgPool,
    chat: Option<&Chat>,
    live: &[String],
    cutoff: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let lost: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT c.external_id FROM public.messages m JOIN public.channels c ON c.id=m.channel_id
         WHERE m.deleted_at IS NULL AND m.payload ? 'call' AND m.payload->'call'->>'endedAt' IS NULL
           AND m.created_at < $1 AND c.external_id <> ALL($2::text[])",
    )
    .bind(cutoff)
    .bind(live)
    .fetch_all(pool)
    .await?;
    for channel in lost {
        finish(pool, chat, &channel, cutoff).await?;
    }
    Ok(())
}

/// With the DM's channel row lock held or taken here: ends its records created
/// by `ended`, one sequenced `message.call` each. True when any ended.
async fn finish_locked(
    tx: &mut Transaction<'_, Postgres>,
    channel: i64,
    ended: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let (channel_external, mut head): (String, i64) =
        sqlx::query_as("SELECT external_id,last_seq FROM public.channels WHERE id=$1 FOR UPDATE")
            .bind(channel)
            .fetch_one(&mut **tx)
            .await?;
    let open: Vec<(i64, String, Value, DateTime<Utc>)> = sqlx::query_as(
        "SELECT id,external_id,payload,created_at FROM public.messages
         WHERE channel_id=$1 AND deleted_at IS NULL AND payload ? 'call'
           AND payload->'call'->>'endedAt' IS NULL AND created_at <= $2
         ORDER BY channel_seq FOR UPDATE",
    )
    .bind(channel)
    .bind(ended)
    .fetch_all(&mut **tx)
    .await?;
    let changed = !open.is_empty();
    for (row, message, mut payload, created) in open {
        payload["call"]["endedAt"] = json!(ended.max(created).to_rfc3339());
        sqlx::query("UPDATE public.messages SET payload=$2 WHERE id=$1")
            .bind(row)
            .bind(&payload)
            .execute(&mut **tx)
            .await?;
        head += 1;
        let event = json!({"type": "message.call", "schemaVersion": 1, "channelId": channel_external, "seq": head.to_string(), "messageId": message, "call": payload["call"]});
        append(tx, channel, head, &event).await?;
    }
    Ok(changed)
}

async fn append(
    tx: &mut Transaction<'_, Postgres>,
    channel: i64,
    seq: i64,
    event: &Value,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO public.channel_events (channel_id,seq,payload) VALUES ($1,$2,$3)")
        .bind(channel)
        .bind(seq)
        .bind(event)
        .execute(&mut **tx)
        .await?;
    sqlx::query("UPDATE public.channels SET last_seq=$2 WHERE id=$1")
        .bind(channel)
        .bind(seq)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
