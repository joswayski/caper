//! Participation comes from authorship, never from viewing or summary avatars.
use super::*;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/chat/channels/{channel}/threads/unread", get(list))
        .route(
            "/api/chat/channels/{channel}/messages/{root}/thread/read",
            put(read),
        )
        .route(
            "/api/chat/channels/{channel}/messages/{root}/thread/subscription",
            get(get_subscription).put(set_subscription),
        )
}

async fn user(pool: &PgPool, headers: &HeaderMap) -> Result<i64, ApiError> {
    request_user(pool, headers)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "sign in required"))
}

async fn list(
    State(state): State<AppState>,
    Path(channel): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let pool = &enabled(&state)?.pool;
    let user = user(pool, &headers).await?;
    // The same read access the channel lock checks, without holding the
    // channel against senders for the whole aggregation: a summary needs no
    // cursor consistent with history.
    let channel = crate::spaces::channel_access(pool, &channel, Some(user))
        .await
        .map_err(|error| match error.status {
            StatusCode::NOT_FOUND => ApiError::new(StatusCode::NOT_FOUND, "channel not found"),
            _ => error,
        })?
        .id;
    // Only threads the reader started or replied in count, so start from the
    // reader's own messages in this channel (a root is its own thread) rather
    // than every reply the channel ever had. Each thread then reads its
    // newest unread reply from someone else, newest first, stopping at the
    // read position. Deleted replies are tombstones, not news.
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "WITH roots AS (
           SELECT DISTINCT COALESCE(m.thread_root_id,m.id) AS id
           FROM public.chat_sessions s JOIN public.messages m ON m.session_id=s.id AND m.channel_id=$1
           WHERE s.user_id=$2
           UNION
           SELECT ts.thread_root_id AS id
           FROM public.thread_subscriptions ts
           JOIN public.messages root ON root.id=ts.thread_root_id AND root.channel_id=$1
           WHERE ts.user_id=$2 AND ts.state='following'
         )
         SELECT root.external_id,latest.seq FROM roots
         JOIN public.messages root ON root.id=roots.id
         LEFT JOIN public.thread_subscriptions ts ON ts.thread_root_id=root.id AND ts.user_id=$2
         LEFT JOIN public.thread_reads r ON r.thread_root_id=root.id AND r.user_id=$2
         JOIN LATERAL (
           SELECT reply.channel_seq AS seq
           FROM public.messages reply JOIN public.chat_sessions author ON author.id=reply.session_id
           WHERE reply.thread_root_id=root.id AND reply.channel_seq>COALESCE(r.seq,0)
             AND reply.deleted_at IS NULL AND author.user_id<>$2
             AND EXISTS(SELECT 1 FROM public.users u WHERE u.id=author.user_id AND u.deleted_at IS NULL)
             AND NOT EXISTS(SELECT 1 FROM public.notification_inbox_reads ir WHERE ir.user_id=$2 AND ir.item_id='m:' || reply.id AND ir.revoked_at IS NULL)
             AND NOT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.blocker_id=$2
                            AND b.blocked_id=author.user_id AND b.deleted_at IS NULL)
           ORDER BY reply.channel_seq DESC LIMIT 1
         ) latest ON true
         WHERE root.channel_id=$1 AND root.thread_root_id IS NULL
           AND COALESCE(ts.state, 'default') <> 'muted'
         ORDER BY root.external_id",
    )
    .bind(channel)
    .bind(user)
    .fetch_all(pool)
    .await
    .map_err(database_error)?;
    Ok(Json(json!({"threads":rows.into_iter().map(|(root,seq)|
        json!({"rootId":root,"seq":seq.to_string()})).collect::<Vec<_>>()})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ReadInput {
    seq: String,
    /// Mark unread: set the position to `seq` even when that moves it back.
    #[serde(default)]
    mark_unread: bool,
}

async fn read(
    State(state): State<AppState>,
    Path((channel, root)): Path<(String, String)>,
    headers: HeaderMap,
    Json(input): Json<ReadInput>,
) -> Result<StatusCode, ApiError> {
    let pool = &enabled(&state)?.pool;
    let user = user(pool, &headers).await?;
    let seq = cursor(&input.seq)?;
    let mut tx = pool.begin().await.map_err(database_error)?;
    let (channel_id, _, _) = editing::locked_channel(&mut tx, &channel, Some(user), false).await?;
    let target: Option<(i64, i64, Option<i64>)> = sqlx::query_as(
        "SELECT root.id,LEAST($3,COALESCE((SELECT max(reply.channel_seq)
                FROM public.messages reply WHERE reply.thread_root_id=root.id),0)),
                (SELECT tr.seq FROM public.thread_reads tr WHERE tr.thread_root_id=root.id AND tr.user_id=$4 FOR UPDATE)
         FROM public.messages root WHERE root.channel_id=$1 AND root.external_id=$2
           AND root.thread_root_id IS NULL",
    )
    .bind(channel_id)
    .bind(&root)
    .bind(seq)
    .bind(user)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    let Some((root_id, seq, previous)) = target else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "thread not found"));
    };
    if !input.mark_unread && previous.is_some_and(|p| p >= seq) {
        return Ok(StatusCode::NO_CONTENT);
    }
    // Ordinary reads only ever advance; Mark unread sets the position exactly.
    sqlx::query(
        "INSERT INTO public.thread_reads(thread_root_id,user_id,seq) VALUES($1,$2,$3)
         ON CONFLICT(thread_root_id,user_id) DO UPDATE SET seq=CASE WHEN $4 THEN EXCLUDED.seq
           ELSE GREATEST(thread_reads.seq,EXCLUDED.seq) END",
    )
    .bind(root_id)
    .bind(user)
    .bind(seq)
    .bind(input.mark_unread)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    if input.mark_unread {
        crate::push::inbox::marked_unread(&mut tx, user, channel_id, Some(root_id), seq, 0)
            .await
            .map_err(database_error)?;
    }
    tx.commit().await.map_err(database_error)?;
    crate::push::badge::request(pool, user).await;
    crate::profiles::read_changed(&state, user, None, channel, seq, Some(root));
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SubscriptionInput {
    state: String,
}

async fn get_subscription(
    State(state): State<AppState>,
    Path((channel, root)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let pool = &enabled(&state)?.pool;
    let user = user(pool, &headers).await?;
    let channel_id = crate::spaces::channel_access(pool, &channel, Some(user))
        .await
        .map_err(|error| match error.status {
            StatusCode::NOT_FOUND => ApiError::new(StatusCode::NOT_FOUND, "channel not found"),
            _ => error,
        })?
        .id;
    let row: Option<(Option<String>, bool)> = sqlx::query_as(
        "SELECT ts.state,
                (EXISTS(SELECT 1 FROM public.messages p JOIN public.chat_sessions ps ON ps.id=p.session_id
                        WHERE (p.id=root.id OR p.thread_root_id=root.id) AND ps.user_id=$3)) AS participating
         FROM public.messages root
         LEFT JOIN public.thread_subscriptions ts ON ts.thread_root_id=root.id AND ts.user_id=$3
         WHERE root.channel_id=$1 AND root.external_id=$2 AND root.thread_root_id IS NULL",
    )
    .bind(channel_id)
    .bind(&root)
    .bind(user)
    .fetch_optional(pool)
    .await
    .map_err(database_error)?;
    let Some((saved, participating)) = row else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "thread not found"));
    };
    let effective = saved.unwrap_or_else(|| "default".into());
    Ok(Json(json!({
        "state": effective,
        "participating": participating,
    })))
}

async fn set_subscription(
    State(state): State<AppState>,
    Path((channel, root)): Path<(String, String)>,
    headers: HeaderMap,
    Json(input): Json<SubscriptionInput>,
) -> Result<Json<Value>, ApiError> {
    if !matches!(input.state.as_str(), "following" | "muted" | "default") {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "state must be following, muted, or default",
        ));
    }
    let pool = &enabled(&state)?.pool;
    let user = user(pool, &headers).await?;
    let mut tx = pool.begin().await.map_err(database_error)?;
    let (channel_id, _, _) = editing::locked_channel(&mut tx, &channel, Some(user), false).await?;
    let row: Option<(i64, bool)> = sqlx::query_as(
        "SELECT root.id,
                (EXISTS(SELECT 1 FROM public.messages p JOIN public.chat_sessions ps ON ps.id=p.session_id
                        WHERE (p.id=root.id OR p.thread_root_id=root.id) AND ps.user_id=$3)) AS participating
         FROM public.messages root
         WHERE root.channel_id=$1 AND root.external_id=$2 AND root.thread_root_id IS NULL",
    )
    .bind(channel_id)
    .bind(&root)
    .bind(user)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    let Some((root_id, participating)) = row else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "thread not found"));
    };
    sqlx::query(
        "INSERT INTO public.thread_subscriptions(thread_root_id, user_id, state, updated_at)
         VALUES($1, $2, $3, now())
         ON CONFLICT (thread_root_id, user_id)
         DO UPDATE SET state = EXCLUDED.state, updated_at = now()",
    )
    .bind(root_id)
    .bind(user)
    .bind(&input.state)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    crate::push::badge::request(pool, user).await;
    Ok(Json(json!({
        "state": input.state,
        "participating": participating,
    })))
}
