//! Unread navigation is independent of OS notification permission and mutes.
use super::*;
use std::collections::BTreeMap;

pub(super) async fn list(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    // Use message sequences, not channel heads: reactions, edits and pins
    // advance the stream but must not invent unread messages. Unjoined
    // channels and non-broadcast thread replies count only direct @mentions.
    // Only channels whose stream moved past the read position are checked.
    // Count messages, not stream events; the two sets below are disjoint.
    // `mentionCount` is the subset that @mentions or replies to the reader.
    let pool = pool(&state)?;
    let unread_fut = async {
        sqlx::query_as::<_, (String, String, i64, i64, i64, i64)>(
            "WITH visible AS (
              SELECT s.id AS space_id,s.external_id AS space,c.id,c.external_id AS channel,COALESCE(r.seq,0) AS read_seq,
                     EXISTS(SELECT 1 FROM public.channel_joins cj
                            WHERE cj.channel_id=c.id AND cj.user_id=$1 AND cj.deleted_at IS NULL) AS joined
              FROM public.space_members sm JOIN public.spaces s ON s.id=sm.space_id
              JOIN public.channels c ON c.space_id=s.id
              LEFT JOIN public.channel_reads r ON r.channel_id=c.id AND r.user_id=$1
              WHERE sm.user_id=$1 AND sm.deleted_at IS NULL AND s.deleted_at IS NULL AND NOT s.demo
                AND c.deleted_at IS NULL AND c.last_seq>COALESCE(r.seq,0)
                AND public.can_view_channel(c.id,$1)
            ), my_roles AS MATERIALIZED (
              SELECT smr.space_id, sr.external_id
              FROM public.space_member_roles smr
              JOIN public.space_roles sr ON sr.id=smr.role_id
              WHERE smr.user_id=$1 AND smr.deleted_at IS NULL AND sr.deleted_at IS NULL
            ), mentioned_ids AS (
              -- Separate branches let PostgreSQL use the messages_mentions GIN index
              -- for both user and role mentions instead of a full scan on OR EXISTS.
              SELECT m.id FROM public.messages m
              WHERE m.forward_source_id IS NULL AND m.deleted_at IS NULL
                AND m.payload->'content'->'mentions' @> jsonb_build_array(jsonb_build_object('type','user','id',$2::text))
              UNION
              SELECT m.id FROM my_roles mr
              JOIN public.messages m
                ON m.payload->'content'->'mentions' @> jsonb_build_array(jsonb_build_object('type','role','id',mr.external_id))
              WHERE m.forward_source_id IS NULL AND m.deleted_at IS NULL
            ), mentioned AS (
              -- Few messages mention any one person: find them once through
              -- messages_mentions instead of walking each unread history. OFFSET 0
              -- keeps the planner from pushing the per-channel join into this scan.
              SELECT v.id,max(m.channel_seq) AS seq,count(*) AS unread_count
              FROM (SELECT m.id,m.channel_id,m.channel_seq,m.user_id,m.thread_root_id,m.broadcast,m.payload
                    FROM mentioned_ids mid
                    JOIN public.messages m ON m.id=mid.id
                    OFFSET 0) m
              JOIN visible v ON v.id=m.channel_id AND m.channel_seq>v.read_seq
              JOIN public.users author ON author.id=m.user_id AND author.deleted_at IS NULL
              WHERE m.user_id<>$1 AND NOT (v.joined AND (m.thread_root_id IS NULL OR m.broadcast))
                AND (
                  m.payload->'content'->'mentions' @> jsonb_build_array(jsonb_build_object('type','user','id',$2::text))
                  OR EXISTS(SELECT 1 FROM my_roles mr
                            WHERE mr.space_id=v.space_id
                              AND m.payload->'content'->'mentions' @> jsonb_build_array(jsonb_build_object('type','role','id',mr.external_id)))
                )
                AND NOT EXISTS(SELECT 1 FROM public.notification_inbox_reads ir WHERE ir.user_id=$1 AND ir.item_id='m:' || m.id AND ir.revoked_at IS NULL)
                AND NOT EXISTS(SELECT 1 FROM public.user_blocks b
                     WHERE b.blocker_id=$1 AND b.blocked_id=m.user_id AND b.deleted_at IS NULL)
              GROUP BY v.id
            )
            SELECT v.space,v.channel,GREATEST(latest.seq,mention.seq),v.read_seq,
                   COALESCE(latest.unread_count,0)+COALESCE(mention.unread_count,0),
                   COALESCE(latest.mention_count,0)+COALESCE(mention.unread_count,0)
            FROM visible v
            LEFT JOIN LATERAL (
              -- Mentions and replies to the reader drive the rail's count badge.
              SELECT max(m.channel_seq) AS seq,count(*) AS unread_count,
                     count(*) FILTER (WHERE m.forward_source_id IS NULL AND (
                       (m.payload->'content'->'mentions' IS NOT NULL AND (
                         m.payload->'content'->'mentions' @> jsonb_build_array(jsonb_build_object('type','user','id',$2::text))
                         OR EXISTS(SELECT 1 FROM my_roles mr
                                   WHERE mr.space_id=v.space_id
                                     AND m.payload->'content'->'mentions' @> jsonb_build_array(jsonb_build_object('type','role','id',mr.external_id)))
                         OR m.payload->'content'->'mentions' @> jsonb_build_array(jsonb_build_object('type','everyone'))
                         OR m.payload->'content'->'mentions' @> jsonb_build_array(jsonb_build_object('type','here'))
                       ))
                       OR m.payload->'replyTo'->'author'->>'id'=$2::text)) AS mention_count
              FROM public.messages m
              JOIN public.users author ON author.id=m.user_id AND author.deleted_at IS NULL
              WHERE v.joined AND m.channel_id=v.id AND m.channel_seq>v.read_seq AND m.deleted_at IS NULL
                AND (m.thread_root_id IS NULL OR m.broadcast) AND m.user_id<>$1
                -- Join messages never count as unread.
                AND m.payload->'content'->>'event' IS NULL
                AND NOT EXISTS(SELECT 1 FROM public.notification_inbox_reads ir WHERE ir.user_id=$1 AND ir.item_id='m:' || m.id AND ir.revoked_at IS NULL)
                AND NOT EXISTS(SELECT 1 FROM public.user_blocks b
                     WHERE b.blocker_id=$1 AND b.blocked_id=m.user_id AND b.deleted_at IS NULL)
            ) latest ON true
            LEFT JOIN mentioned mention ON mention.id=v.id
            WHERE latest.seq IS NOT NULL OR mention.seq IS NOT NULL
            ORDER BY v.space,v.channel",
        )
        .bind(principal.user.id)
        .bind(&principal.user.external_id)
        .fetch_all(pool)
        .await
        .map_err(database_error)
    };
    let badge_fut = async {
        crate::push::badge::count(pool, principal.user.id)
            .await
            .map_err(database_error)
    };
    let (rows, feedback_waiting, badge_count) = tokio::try_join!(
        unread_fut,
        crate::feedback::waiting_count(pool, principal.user.id),
        badge_fut,
    )?;
    let mut spaces: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for (space, channel, seq, read_seq, unread_count, mention_count) in rows {
        spaces
            .entry(space)
            .or_default()
            .push(json!({"id":channel,"lastSeq":seq.to_string(),"readSeq":read_seq.to_string(),"unreadCount":unread_count,"mentionCount":mention_count}));
    }
    crate::push::badge::seen(pool, &principal.token_hash, badge_count).await;
    Ok(Json(
        json!({"spaces":spaces.into_iter().map(|(id,channels)|json!({"id":id,"channels":channels})).collect::<Vec<_>>(),
            "feedbackWaiting": feedback_waiting, "badgeCount": badge_count}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct ReadInput {
    seq: String,
    /// Mark unread: set the position to `seq` even when that moves it back.
    #[serde(default)]
    mark_unread: bool,
}

pub(super) async fn read(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, channel)): Path<(String, String)>,
    Json(input): Json<ReadInput>,
) -> Result<StatusCode, ApiError> {
    let seq = crate::chat::cursor(&input.seq)?;
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    // The channel and the reader's current position, locked so a concurrent
    // read or mark unread applies after this one rather than between.
    let target: Option<(i64, i64, Option<i64>)> = sqlx::query_as(
        "SELECT c.id,LEAST($4,c.last_seq),
                (SELECT r.seq FROM public.channel_reads r WHERE r.channel_id=c.id AND r.user_id=$3 FOR UPDATE)
         FROM public.channels c JOIN public.spaces s ON s.id=c.space_id
         WHERE s.external_id=$1 AND c.external_id=$2 AND s.deleted_at IS NULL AND NOT s.demo AND c.deleted_at IS NULL
           AND EXISTS(SELECT 1 FROM public.space_members sm WHERE sm.space_id=s.id AND sm.user_id=$3 AND sm.deleted_at IS NULL)
           AND public.can_view_channel(c.id,$3)",
    )
    .bind(&space)
    .bind(&channel)
    .bind(principal.user.id)
    .bind(seq)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    let (channel_id, seq, previous) = target.ok_or_else(not_found)?;
    if !input.mark_unread && previous.is_some_and(|p| p >= seq) {
        return Ok(StatusCode::NO_CONTENT);
    }
    // Ordinary reads only ever advance; Mark unread sets the position exactly.
    sqlx::query(
        "INSERT INTO public.channel_reads(channel_id,user_id,seq) VALUES($1,$2,$3)
         ON CONFLICT(channel_id,user_id) DO UPDATE SET seq=CASE WHEN $4 THEN EXCLUDED.seq
           ELSE GREATEST(channel_reads.seq,EXCLUDED.seq) END",
    )
    .bind(channel_id)
    .bind(principal.user.id)
    .bind(seq)
    .bind(input.mark_unread)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    if input.mark_unread {
        crate::push::inbox::marked_unread(
            &mut tx,
            principal.user.id,
            channel_id,
            None,
            seq,
            previous.unwrap_or(0),
        )
        .await
        .map_err(database_error)?;
    }
    tx.commit().await.map_err(database_error)?;
    crate::push::badge::request(pool(&state)?, state.chat.as_ref(), principal.user.id).await;
    crate::profiles::read_changed(&state, principal.user.id, Some(space), channel, seq, None);
    Ok(StatusCode::NO_CONTENT)
}

/// Bulk "Mark space read": advances `channel_reads` to `last_seq` for every
/// readable channel in `space` in one transaction + one badge sync.
pub(super) async fn read_space(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let space_id: Option<i64> = sqlx::query_scalar(
        "SELECT s.id FROM public.spaces s
         WHERE s.external_id=$1 AND s.deleted_at IS NULL AND NOT s.demo
           AND EXISTS(SELECT 1 FROM public.space_members sm
                      WHERE sm.space_id=s.id AND sm.user_id=$2 AND sm.deleted_at IS NULL)",
    )
    .bind(&space)
    .bind(principal.user.id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    let space_id = space_id.ok_or_else(not_found)?;
    let targets: Vec<(i64, String, i64)> = sqlx::query_as(
        "SELECT c.id, c.external_id, c.last_seq
         FROM public.channels c
         LEFT JOIN public.channel_reads r ON r.channel_id=c.id AND r.user_id=$2
         WHERE c.space_id=$1 AND c.deleted_at IS NULL
           AND c.last_seq > COALESCE(r.seq, 0)
           AND public.can_view_channel(c.id, $2)
         ORDER BY c.id",
    )
    .bind(space_id)
    .bind(principal.user.id)
    .fetch_all(&mut *tx)
    .await
    .map_err(database_error)?;
    if !targets.is_empty() {
        let ids: Vec<i64> = targets.iter().map(|(id, _, _)| *id).collect();
        let seqs: Vec<i64> = targets.iter().map(|(_, _, seq)| *seq).collect();
        sqlx::query(
            "INSERT INTO public.channel_reads(channel_id, user_id, seq)
             SELECT u.channel_id, $2, u.seq FROM unnest($1::bigint[], $3::bigint[]) AS u(channel_id, seq)
             ON CONFLICT (channel_id, user_id)
             DO UPDATE SET seq = GREATEST(channel_reads.seq, EXCLUDED.seq)",
        )
        .bind(&ids)
        .bind(principal.user.id)
        .bind(&seqs)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }
    let thread_targets: Vec<(i64, String, String, i64)> = sqlx::query_as(
        "WITH readable AS (
           SELECT c.id, c.external_id
           FROM public.channels c
           WHERE c.space_id=$1 AND c.deleted_at IS NULL AND public.can_view_channel(c.id, $2)
         ), roots AS (
           SELECT DISTINCT COALESCE(m.thread_root_id, m.id) AS id
           FROM public.messages m
           JOIN readable rc ON rc.id=m.channel_id
           WHERE m.user_id=$2
           UNION
           SELECT ts.thread_root_id AS id
           FROM public.thread_subscriptions ts
           JOIN public.messages root ON root.id=ts.thread_root_id
           JOIN readable rc ON rc.id=root.channel_id
           WHERE ts.user_id=$2 AND ts.state='following'
         )
         SELECT root.id, rc.external_id, root.external_id, latest.seq
         FROM roots
         JOIN public.messages root ON root.id=roots.id AND root.thread_root_id IS NULL
         JOIN readable rc ON rc.id=root.channel_id
         LEFT JOIN public.thread_reads tr ON tr.thread_root_id=root.id AND tr.user_id=$2
         JOIN LATERAL (
           SELECT max(reply.channel_seq) AS seq
           FROM public.messages reply
           WHERE reply.thread_root_id=root.id
         ) latest ON latest.seq > COALESCE(tr.seq, 0)",
    )
    .bind(space_id)
    .bind(principal.user.id)
    .fetch_all(&mut *tx)
    .await
    .map_err(database_error)?;
    if !thread_targets.is_empty() {
        let root_ids: Vec<i64> = thread_targets.iter().map(|(id, _, _, _)| *id).collect();
        let root_seqs: Vec<i64> = thread_targets.iter().map(|(_, _, _, seq)| *seq).collect();
        sqlx::query(
            "INSERT INTO public.thread_reads(thread_root_id, user_id, seq)
             SELECT u.root_id, $2, u.seq FROM unnest($1::bigint[], $3::bigint[]) AS u(root_id, seq)
             ON CONFLICT (thread_root_id, user_id)
             DO UPDATE SET seq = GREATEST(thread_reads.seq, EXCLUDED.seq)",
        )
        .bind(&root_ids)
        .bind(principal.user.id)
        .bind(&root_seqs)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }
    tx.commit().await.map_err(database_error)?;
    if !targets.is_empty() || !thread_targets.is_empty() {
        crate::push::badge::request(pool(&state)?, state.chat.as_ref(), principal.user.id).await;
        for (_, channel, seq) in &targets {
            crate::profiles::read_changed(
                &state,
                principal.user.id,
                Some(space.clone()),
                channel.clone(),
                *seq,
                None,
            );
        }
        for (_, channel, root, seq) in &thread_targets {
            crate::profiles::read_changed(
                &state,
                principal.user.id,
                Some(space.clone()),
                channel.clone(),
                *seq,
                Some(root.clone()),
            );
        }
    }
    Ok(Json(json!({
        "channels": targets.into_iter().map(|(_, id, seq)| {
            json!({ "id": id, "seq": seq.to_string() })
        }).collect::<Vec<_>>()
    })))
}
