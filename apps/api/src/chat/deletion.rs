//! Deleting a sent message. The row, its retained versions, reactions and
//! files are kept; readers get a tombstone in its place, so threads, replies
//! and delivery order stay intact around it.
use super::*;
use editing::locked_channel_permissions;

/// What every reader sees of a deleted message's content.
fn tombstone_content() -> Value {
    json!({"version":1,"type":"text","text":""})
}

pub(super) async fn delete(
    State(state): State<AppState>,
    Path((channel, message)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<axum::response::Response, ApiError> {
    let chat = enabled(&state)?;
    let result = persist_delete(&chat.pool, &channel, &message, sender_token(&headers)?).await?;
    chat.wake.notify_one();
    retract_live(chat, &channel, &message).await;
    Ok(crate::pictures::signed_json(
        with_pictures(&chat.pool, result).await,
        chat.cdn.as_deref(),
    ))
}

/// Running clients close the notification they showed for the message.
/// Best effort, like other account-feed events: a client that misses it
/// keeps its notification until dismissed. Phones are handled by the
/// retraction rows written with the deletion.
async fn retract_live(chat: &Chat, channel: &str, message: &str) {
    let Ok(rows) = sqlx::query_as::<_, (i64, Option<String>)>(
        "SELECT DISTINCT n.user_id,s.external_id FROM public.notifications n
         JOIN public.messages m ON m.id=n.message_id JOIN public.channels c ON c.id=m.channel_id
         LEFT JOIN public.spaces s ON s.id=c.space_id
         WHERE m.external_id=$1 AND m.deleted_at IS NOT NULL",
    )
    .bind(message)
    .fetch_all(&chat.pool)
    .await
    else {
        return;
    };
    let Some((_, space)) = rows.first() else {
        return;
    };
    let mut event = json!({"type":"notification.retracted","messageId":message});
    match space {
        Some(space) => {
            event["spaceId"] = json!(space);
            event["channelId"] = json!(channel);
        }
        None => event["conversationId"] = json!(channel),
    }
    let audience: Vec<i64> = rows.iter().map(|(user, _)| *user).collect();
    chat.publish(PROFILE_TOPIC, &json!({"audience":audience,"event":event}))
        .await;
}

/// Deletes a message: the author's own, or anyone's in a space channel with
/// Manage messages. Repeating it returns the same tombstone, so a retry after
/// a lost response never fails.
pub(super) async fn persist_delete(
    pool: &PgPool,
    channel: &str,
    message: &str,
    token: &str,
) -> Result<Value, ApiError> {
    let mut tx = pool.begin().await.map_err(database_error)?;
    let (_, _, name, user, avatar, _) = authorize_sender(&mut tx, token).await?;
    // When this message has live forwards in other channels, acquire all
    // involved spaces and channels in canonical ascending ID order BEFORE
    // locking the source channel so concurrent deletes across mutually
    // forwarded channels can never deadlock on `channels` / `channel_events`.
    let lock_rows: Vec<(i64, bool)> = sqlx::query_as(
        "WITH target AS (
             SELECT m.id, m.channel_id FROM public.messages m
             JOIN public.channels c ON c.id = m.channel_id
             WHERE c.external_id = $1 AND m.external_id = $2
         )
         SELECT cid, bool_or(is_forward) FROM (
             SELECT channel_id AS cid, false AS is_forward FROM target
             UNION ALL
             SELECT f.channel_id AS cid, true AS is_forward FROM public.messages f
             JOIN target t ON f.forward_source_id = t.id
             WHERE f.deleted_at IS NULL
         ) all_channels
         GROUP BY cid
         ORDER BY cid",
    )
    .bind(channel)
    .bind(message)
    .fetch_all(&mut *tx)
    .await
    .map_err(database_error)?;
    let has_forwards = lock_rows.iter().any(|(_, fwd)| *fwd);
    let lock_channels: Vec<i64> = lock_rows.into_iter().map(|(cid, _)| cid).collect();
    if lock_channels.len() > 1 {
        forwarding::lock_spaces(&mut tx, &lock_channels).await?;
        sqlx::query("SELECT id FROM public.channels WHERE id = ANY($1) ORDER BY id FOR UPDATE")
            .bind(&lock_channels)
            .fetch_all(&mut *tx)
            .await
            .map_err(database_error)?;
    }
    // Unlike edits, a block never stops people removing their own messages.
    let (channel_id, head, _, space_id, bits) =
        locked_channel_permissions(&mut tx, channel, user, true).await?;
    let row = sqlx::query_as::<
        _,
        (
            i64,
            Value,
            Option<i64>,
            bool,
            i64,
            Option<i64>,
            Option<i16>,
            Option<String>,
        ),
    >(
        "SELECT m.id,m.payload,m.user_id,m.deleted_at IS NOT NULL,m.channel_seq,m.thread_root_id,u.avatar_id,u.display_name
         FROM public.messages m
         LEFT JOIN public.users u ON u.id=m.user_id AND u.deleted_at IS NULL
         WHERE m.channel_id=$1 AND m.external_id=$2 FOR UPDATE OF m",
    )
    .bind(channel_id)
    .bind(message)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    let (
        message_id,
        mut payload,
        author,
        deleted,
        message_seq,
        thread_root,
        author_avatar,
        author_name,
    ) = row.ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "message not found"))?;
    let Some(deleter) = user else {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "only the author can delete this message",
        ));
    };
    let own = author == Some(deleter);
    // The author keeps the name their session carries; a moderator's
    // deletion keeps the author's.
    let (avatar, current_name) = if own {
        (avatar, Some(name.as_str()))
    } else if bits.is_none() {
        // DMs and the feedback team's visits: only the author.
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "only the author can delete this message",
        ));
    } else {
        permissions::require(bits, permissions::MANAGE_MESSAGES)?;
        (author_avatar, author_name.as_deref())
    };
    if deleted {
        return Ok(enrich_author(payload, avatar, current_name));
    }
    // Your own deletions, or every deletion in the channel for a moderator's.
    let recent: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM public.messages m WHERE m.channel_id=$1 AND ($3 OR m.user_id=$2) AND m.deleted_at>now()-interval '1 minute'",
    )
    .bind(channel_id)
    .bind(deleter)
    .bind(!own)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    if recent >= 60 {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "deleting too quickly; try again shortly",
        ));
    }
    // The content is retained as a version, exactly as the first edit keeps
    // the original. Edited messages already have their latest one.
    sqlx::query("INSERT INTO public.message_versions(message_id,revision,content,created_at) VALUES($1,1,$2,$3::text::timestamptz) ON CONFLICT DO NOTHING")
        .bind(message_id).bind(&payload["content"]).bind(payload["createdAt"].as_str())
        .execute(&mut *tx).await.map_err(database_error)?;
    let now = Utc::now();
    let seq = head + 1;
    let revision = payload["revision"].as_i64().unwrap_or(1);
    let pinned = payload.get("pin").is_some_and(Value::is_object);
    // Delivered as an edit so every client, including released ones that
    // predate deletion, replaces the content and drops the files.
    payload["content"] = tombstone_content();
    payload["revision"] = json!(revision + 1);
    payload["editedAt"] = json!(now.to_rfc3339());
    payload["editSeq"] = json!(seq.to_string());
    payload["attachmentsSeq"] = json!(seq.to_string());
    payload["deletedAt"] = json!(now.to_rfc3339());
    // A wrapper's deletion revokes the excerpt as well as its note. Advance
    // its independent merge clock along with the deletion edit.
    if payload.get("forward").is_some() {
        payload["forward"] = json!({"message":null,"seq":"0"});
        payload["forwardSeq"] = json!(seq.to_string());
    }
    if let Some(root_id) = thread_root {
        // A deleted reply leaves its thread's count and avatars. Like every
        // reply it carries the parent's new summary, so this one event
        // refreshes the parent too.
        let participants: Vec<Value> = sqlx::query_scalar(
            "SELECT author FROM (
               SELECT DISTINCT ON (payload->'author'->>'id') payload->'author' AS author,
                      min(channel_seq) OVER (PARTITION BY payload->'author'->>'id') AS first_seq
               FROM public.messages WHERE thread_root_id=$1 AND deleted_at IS NULL AND id<>$2
               ORDER BY payload->'author'->>'id',channel_seq DESC) people
             ORDER BY first_seq LIMIT 5",
        )
        .bind(root_id)
        .bind(message_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(database_error)?;
        if participants.is_empty() {
            // Clients reject an empty summary, so the last reply's deletion
            // removes it instead, from the parent and from the earlier
            // tombstones whose stale copies would otherwise bring it back.
            if let Some(reply) = payload.as_object_mut() {
                reply.remove("thread");
            }
            sqlx::query("UPDATE public.messages SET payload=payload-'thread' WHERE (id=$1 OR thread_root_id=$1) AND payload ? 'thread'")
                .bind(root_id).execute(&mut *tx).await.map_err(database_error)?;
        } else {
            let replies: i64 = sqlx::query_scalar("SELECT count(*) FROM public.messages WHERE thread_root_id=$1 AND deleted_at IS NULL AND id<>$2")
                .bind(root_id).bind(message_id).fetch_one(&mut *tx).await.map_err(database_error)?;
            let summary =
                json!({"replyCount":replies,"participants":participants,"seq":seq.to_string()});
            payload["thread"] = summary.clone();
            sqlx::query(
                "UPDATE public.messages SET payload=jsonb_set(payload,'{thread}',$2) WHERE id=$1",
            )
            .bind(root_id)
            .bind(summary)
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;
        }
    }
    sqlx::query("UPDATE public.messages SET payload=$2,deleted_at=$3 WHERE id=$1")
        .bind(message_id)
        .bind(&payload)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    sqlx::query(
        "UPDATE public.assets SET retired_at=now() WHERE message_id=$1 AND retired_at IS NULL",
    )
    .bind(message_id)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    // Phones that already showed it are asked to take it back; ones it has not
    // reached yet drop it, since a deleted message is no longer eligible.
    sqlx::query(
        "INSERT INTO public.notification_retractions(notification_id,device_id)
                 SELECT d.notification_id,d.device_id FROM public.notification_deliveries d
                 JOIN public.notifications n ON n.id=d.notification_id
                 WHERE n.message_id=$1 AND d.delivered_at IS NOT NULL ON CONFLICT DO NOTHING",
    )
    .bind(message_id)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    // Replays and pending outbox rows never hand the deleted content out
    // again. Events about a message are only ever committed after it.
    sqlx::query("UPDATE public.channel_events SET payload=jsonb_set(payload,'{message,content}',$3) WHERE channel_id=$1 AND seq>=$4 AND payload->'message'->>'id'=$2 AND jsonb_typeof(payload->'message'->'content')='object'")
        .bind(channel_id).bind(message).bind(tombstone_content()).bind(message_seq)
        .execute(&mut *tx).await.map_err(database_error)?;
    if payload.get("forward").is_some() {
        sqlx::query("UPDATE public.channel_events SET payload=jsonb_set(payload,'{message,forward}',$3) WHERE channel_id=$1 AND seq>=$4 AND payload->'message'->>'id'=$2 AND jsonb_typeof(payload->'message'->'forward')='object'")
            .bind(channel_id).bind(message).bind(&payload["forward"]).bind(message_seq)
            .execute(&mut *tx).await.map_err(database_error)?;
    }
    if has_forwards {
        sqlx::query("UPDATE public.channel_events e SET payload=jsonb_set(e.payload,'{message,forward}',jsonb_build_object('message',NULL,'seq','0'))
                     FROM public.messages f WHERE f.forward_source_id=$1 AND e.channel_id=f.channel_id AND e.seq>=f.channel_seq
                       AND e.payload->'message'->>'id'=f.external_id AND jsonb_typeof(e.payload->'message'->'forward')='object'")
            .bind(message_id).execute(&mut *tx).await.map_err(database_error)?;
    }
    // Replies keep their quote's author and link, never the deleted text.
    // Combine quote redactions on messages + channel_events + edited event insert.
    let edit_event = json!({"type":"message.edited","schemaVersion":1,"channelId":channel,"seq":seq.to_string(),"message":payload});
    sqlx::query(
        "WITH qm AS (
           UPDATE public.messages SET payload=jsonb_set(payload,'{replyTo}',((payload->'replyTo')-'fullText')||'{\"text\":\"\",\"hasAttachments\":false,\"deleted\":true}')
           WHERE channel_id=$1 AND channel_seq>$3 AND payload->'replyTo'->>'id'=$2
         ), qe AS (
           UPDATE public.channel_events SET payload=jsonb_set(payload,'{message,replyTo}',((payload->'message'->'replyTo')-'fullText')||'{\"text\":\"\",\"hasAttachments\":false,\"deleted\":true}')
           WHERE channel_id=$1 AND seq>$3 AND payload->'message'->'replyTo'->>'id'=$2
         )
         INSERT INTO public.channel_events(channel_id,seq,payload) VALUES($1,$4,$5)",
    )
    .bind(channel_id)
    .bind(message)
    .bind(message_seq)
    .bind(seq)
    .bind(&edit_event)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    if !own && let Some(space_id) = space_id {
        let target_name = current_name.unwrap_or("message");
        crate::spaces::roles::audit_channel(
            &mut tx,
            space_id,
            channel_id,
            deleter,
            "channel.message.delete",
            (channel, target_name),
            json!([{"key":"messageId","old":message,"new":null}]),
        )
        .await?;
    }
    let mut last = seq;
    if pinned {
        // Unpinned in its own event, so pin lists drop it like any unpin.
        last += 1;
        payload["pin"] = Value::Null;
        payload["pinSeq"] = json!(last.to_string());
        let pin_event = json!({"type":"message.pin","schemaVersion":1,"channelId":channel,"seq":last.to_string(),"message":enrich_author(payload.clone(),avatar,current_name)});
        sqlx::query(
            "WITH msg AS (
               UPDATE public.messages SET payload=$2 WHERE id=$1
             ), ev AS (
               INSERT INTO public.channel_events(channel_id,seq,payload) VALUES($3,$4,$5)
             )
             UPDATE public.channels SET last_seq=$4 WHERE id=$3",
        )
        .bind(message_id)
        .bind(&payload)
        .bind(channel_id)
        .bind(last)
        .bind(&pin_event)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    } else {
        sqlx::query("UPDATE public.channels SET last_seq=$2 WHERE id=$1")
            .bind(channel_id)
            .bind(last)
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;
    }
    tx.commit().await.map_err(database_error)?;
    Ok(enrich_author(payload, avatar, current_name))
}

#[cfg(test)]
mod tests;
