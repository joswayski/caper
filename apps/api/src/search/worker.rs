//! Background search indexing & historical backfill worker.
//!
//! Claims coalesced jobs from `public.search_jobs` via `FOR UPDATE SKIP LOCKED`
//! with generation tracking so concurrent edits/deletes never leave stale rows
//! in Turbopuffer. Embeds message text, voice transcripts, attached images/GIFs,
//! video poster frames, cached link-embed thumbnails, and chunked documents
//! (Markdown, code, CSV, PDFs) using the configured multimodal embedder.

use super::{
    chunker,
    turbopuffer::{SearchRow, TurbopufferClient},
    video,
};
use crate::{
    ai::{Ai, Embedder},
    assets::{self, Assets},
};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{collections::HashSet, sync::Arc, time::Duration};
use tokio::sync::Notify;

const MAX_ATTEMPTS: i16 = 5;
const IDLE_POLL: Duration = Duration::from_secs(5);
const BACKFILL_INTERVAL: Duration = Duration::from_secs(15);
const EMOJI_EMBED_INTERVAL: Duration = Duration::from_secs(15);
const BACKFILL_BATCH: i64 = 100;
const BACKFILL_MAX_PENDING: i64 = 200;
/// Cap downloaded media bytes per attachment so a huge file never stalls the worker.
const MAX_IMAGE_EMBED_BYTES: usize = 8 * 1024 * 1024;
const MAX_DOC_BYTES: usize = 8 * 1024 * 1024;
const MAX_EMBED_THUMB_BYTES: usize = 8 * 1024 * 1024;
const MAX_GIF_FETCH_BYTES: usize = 8 * 1024 * 1024;
const MAX_EMOJI_EMBED_BYTES: usize = 512 * 1024;

#[derive(Clone)]
pub(crate) struct WorkerContext {
    pub pool: PgPool,
    pub assets: Option<Assets>,
    pub ai: Option<Ai>,
    pub embedder: Option<Embedder>,
    pub turbopuffer: TurbopufferClient,
    pub http: reqwest::Client,
    pub wake: Arc<Notify>,
}

/// Spawns both the live `search_jobs` processor and the gentle background
/// historical backfill loop. Safe across multiple `caper-worker` replicas.
pub(crate) fn spawn_worker(ctx: WorkerContext) {
    let processor = ctx.clone();
    tokio::spawn(async move {
        let mut idle = IDLE_POLL;
        const MAX_IDLE: Duration = Duration::from_secs(30);
        loop {
            match process_next(&processor).await {
                Ok(true) => {
                    idle = IDLE_POLL;
                    continue;
                }
                Ok(false) => {}
                Err(err) => {
                    idle = IDLE_POLL;
                    tracing::warn!(
                        event_name = "search_worker_error",
                        error = %err,
                        "search indexing loop will retry"
                    );
                }
            }
            match tokio::time::timeout(idle, processor.wake.notified()).await {
                Ok(()) => idle = IDLE_POLL,
                Err(_) => idle = (idle * 2).min(MAX_IDLE),
            }
        }
    });

    let emoji_ctx = ctx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(8)).await;
        let mut idle = EMOJI_EMBED_INTERVAL;
        const MAX_EMOJI_IDLE: Duration = Duration::from_secs(120);
        loop {
            match embed_pending_emojis(&emoji_ctx).await {
                Ok(n) if n > 0 => {
                    idle = EMOJI_EMBED_INTERVAL;
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
                Ok(_) => {
                    tokio::time::sleep(idle).await;
                    idle = (idle * 2).min(MAX_EMOJI_IDLE);
                }
                Err(err) => {
                    idle = EMOJI_EMBED_INTERVAL;
                    tracing::warn!(
                        event_name = "emoji_embed_error",
                        error = %err,
                        "custom emoji embedding loop failed"
                    );
                    tokio::time::sleep(EMOJI_EMBED_INTERVAL).await;
                }
            }
        }
    });

    tokio::spawn(async move {
        // Let startup settle before beginning historical backfill.
        tokio::time::sleep(Duration::from_secs(5)).await;
        loop {
            match enqueue_backfill_batch(&ctx.pool).await {
                Ok(Enqueued::More(count)) if count > 0 => {
                    ctx.wake.notify_one();
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
                Ok(Enqueued::Done) => {
                    tracing::info!(
                        event_name = "search_backfill_complete",
                        "historical search backfill complete"
                    );
                    break;
                }
                Ok(Enqueued::More(_)) | Ok(Enqueued::Backoff) => {
                    tokio::time::sleep(BACKFILL_INTERVAL).await;
                }
                Err(err) => {
                    tracing::warn!(
                        event_name = "search_backfill_error",
                        error = %err,
                        "search backfill check failed"
                    );
                    tokio::time::sleep(BACKFILL_INTERVAL).await;
                }
            }
        }
    });
}

enum Enqueued {
    More(usize),
    Backoff,
    Done,
}

async fn enqueue_backfill_batch(pool: &PgPool) -> Result<Enqueued, String> {
    let state: Option<(i64, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT last_message_id, completed_at FROM public.search_backfill_state WHERE id = 1",
    )
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("backfill state query failed: {e}"))?;

    let Some((last_id, completed_at)) = state else {
        return Ok(Enqueued::Done);
    };
    if completed_at.is_some() {
        return Ok(Enqueued::Done);
    }

    let pending: i64 =
        sqlx::query_scalar("SELECT count(*) FROM public.search_jobs WHERE finished_at IS NULL")
            .fetch_one(pool)
            .await
            .map_err(|e| format!("pending search_jobs count failed: {e}"))?;
    if pending >= BACKFILL_MAX_PENDING {
        return Ok(Enqueued::Backoff);
    }

    let rows: Vec<(i64, i64, Option<i64>)> = sqlx::query_as(
        "SELECT m.id, m.channel_id, c.space_id
         FROM public.messages m
         JOIN public.channels c ON c.id = m.channel_id
         WHERE m.id > $1 AND m.deleted_at IS NULL
         ORDER BY m.id ASC
         LIMIT $2",
    )
    .bind(last_id)
    .bind(BACKFILL_BATCH)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("backfill select failed: {e}"))?;

    if rows.is_empty() {
        sqlx::query(
            "UPDATE public.search_backfill_state
             SET completed_at = now(), updated_at = now()
             WHERE id = 1 AND completed_at IS NULL",
        )
        .execute(pool)
        .await
        .map_err(|e| format!("backfill complete update failed: {e}"))?;
        return Ok(Enqueued::Done);
    }

    let max_id = rows.last().map(|r| r.0).unwrap_or(last_id);
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| format!("backfill tx begin failed: {e}"))?;
    let mut message_ids = Vec::with_capacity(rows.len());
    let mut channel_ids = Vec::with_capacity(rows.len());
    let mut space_ids = Vec::with_capacity(rows.len());
    for &(message_id, channel_id, space_id) in &rows {
        message_ids.push(message_id);
        channel_ids.push(channel_id);
        space_ids.push(space_id);
    }
    sqlx::query(
        "INSERT INTO public.search_jobs (message_id, channel_id, space_id, kind)
         SELECT m, c, s, 'upsert'
         FROM unnest($1::bigint[], $2::bigint[], $3::bigint[]) AS t(m, c, s)
         ON CONFLICT (message_id) DO NOTHING",
    )
    .bind(&message_ids)
    .bind(&channel_ids)
    .bind(&space_ids)
    .execute(&mut *tx)
    .await
    .map_err(|e| format!("backfill enqueue failed: {e}"))?;
    sqlx::query(
        "UPDATE public.search_backfill_state
         SET last_message_id = GREATEST(last_message_id, $1), updated_at = now()
         WHERE id = 1",
    )
    .bind(max_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| format!("backfill cursor update failed: {e}"))?;
    tx.commit()
        .await
        .map_err(|e| format!("backfill tx commit failed: {e}"))?;

    Ok(Enqueued::More(rows.len()))
}

pub(crate) async fn process_next(ctx: &WorkerContext) -> Result<bool, String> {
    let claimed: Option<(i64, i64, Option<i64>, String, i64, i16)> = sqlx::query_as(
        "WITH due AS (
             SELECT message_id FROM public.search_jobs
             WHERE finished_at IS NULL AND available_at <= now()
               AND (locked_at IS NULL OR locked_at < now() - interval '10 minutes')
             ORDER BY available_at ASC, message_id ASC
             LIMIT 1
             FOR UPDATE SKIP LOCKED
         )
         UPDATE public.search_jobs j
         SET locked_at = now(), attempts = LEAST(j.attempts + 1, 32767), updated_at = now()
         FROM due
         WHERE j.message_id = due.message_id
         RETURNING j.message_id, j.channel_id, j.space_id, j.kind, j.generation, j.attempts",
    )
    .fetch_optional(&ctx.pool)
    .await
    .map_err(|e| format!("claim search_job failed: {e}"))?;

    let Some((message_id, _channel_id, space_id, kind, generation, attempts)) = claimed else {
        return Ok(false);
    };

    let outcome = match kind.as_str() {
        "delete" => run_delete(ctx, message_id, space_id).await,
        _ => run_upsert(ctx, message_id, space_id).await,
    };

    match outcome {
        Ok(()) => {
            // Only mark finished if no newer mutation bumped `generation` while
            // we were indexing; otherwise clear `locked_at` so it runs again immediately.
            sqlx::query(
                "UPDATE public.search_jobs
                 SET finished_at = CASE WHEN generation = $2 THEN now() ELSE NULL END,
                     locked_at = NULL,
                     last_error = NULL,
                     updated_at = now()
                 WHERE message_id = $1",
            )
            .bind(message_id)
            .bind(generation)
            .execute(&ctx.pool)
            .await
            .map_err(|e| format!("finish search_job failed: {e}"))?;
        }
        Err(err) => {
            let trimmed_err: String = err.chars().take(500).collect();
            let give_up = attempts >= MAX_ATTEMPTS;
            if give_up {
                tracing::warn!(
                    event_name = "search_job_failed",
                    message_id,
                    attempts,
                    error = %trimmed_err,
                    "search indexing job gave up"
                );
            }
            let backoff_secs = (15 * i32::from(attempts).max(1)).min(600);
            sqlx::query(
                "UPDATE public.search_jobs
                 SET finished_at = CASE WHEN $3 AND generation = $2 THEN now() ELSE NULL END,
                     locked_at = NULL,
                     available_at = now() + make_interval(secs => $4),
                     last_error = $5,
                     updated_at = now()
                 WHERE message_id = $1",
            )
            .bind(message_id)
            .bind(generation)
            .bind(give_up)
            .bind(backoff_secs)
            .bind(&trimmed_err)
            .execute(&ctx.pool)
            .await
            .map_err(|e| format!("reschedule search_job failed: {e}"))?;
        }
    }

    Ok(true)
}

async fn run_delete(
    ctx: &WorkerContext,
    message_id: i64,
    space_id: Option<i64>,
) -> Result<(), String> {
    let namespace = ctx.turbopuffer.namespace_for_space(space_id);
    ctx.turbopuffer
        .delete_message_docs(&namespace, message_id)
        .await?;
    Ok(())
}

type MessageRow = (
    i64,
    i64,
    Option<i64>,
    Option<i64>,
    Value,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
    Option<i64>,
);

type AssetRow = (
    i64,
    String,
    String,
    String,
    String,
    Option<String>,
    bool,
    Option<String>,
    Option<String>,
);

type ReactionEmojiRow = (
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<Vec<f32>>,
);

type PendingEmojiRow = (i64, String, String, String, i64, String);

async fn embed_pending_emojis(ctx: &WorkerContext) -> Result<usize, String> {
    let (Some(embedder), Some(assets_store)) = (&ctx.embedder, &ctx.assets) else {
        return Ok(0);
    };

    let rows: Vec<PendingEmojiRow> = sqlx::query_as(
        "SELECT e.id, e.external_id, e.asset_id, e.name, a.id, a.content_type
         FROM public.space_emojis e
         JOIN public.assets a ON a.external_id = e.asset_id
         WHERE e.deleted_at IS NULL
           AND e.search_embedded_at IS NULL
           AND a.deleted_at IS NULL
           AND a.purged_at IS NULL
         ORDER BY e.id ASC
         LIMIT 20",
    )
    .fetch_all(&ctx.pool)
    .await
    .map_err(|e| format!("select pending emojis failed: {e}"))?;

    if rows.is_empty() {
        return Ok(0);
    }

    let mut embedded = 0usize;
    for (emoji_pk, external_id, asset_id, name, asset_pk, content_type) in rows {
        let key = assets::original_key(&asset_id);
        let bytes = match assets_store
            .download_object(&key, MAX_EMOJI_EMBED_BYTES)
            .await
        {
            Ok(bytes) => bytes,
            Err(()) => {
                tracing::warn!(
                    event_name = "emoji_embed_download_failed",
                    emoji = %external_id,
                    name = %name,
                    "skipping custom emoji whose asset could not be downloaded"
                );
                continue;
            }
        };

        // Multimodal embedding models (e.g. Gemini Embedding 2) accept PNG/JPEG
        // only, while web-uploaded custom emojis are WebP or GIF. Transcode to
        // lossless PNG (preserving transparency) and embed pure visual pixels so
        // the shortcode name does not pull the vector away from visual queries.
        let Some((embed_bytes, embed_mime)) =
            normalize_emoji_image_for_model(&external_id, bytes, &content_type).await
        else {
            tracing::warn!(
                event_name = "emoji_embed_transcode_failed",
                emoji = %external_id,
                name = %name,
                content_type = %content_type,
                "could not transcode custom emoji to PNG for embedding"
            );
            let _ = sqlx::query(
                "UPDATE public.space_emojis
                 SET search_embedded_at = now()
                 WHERE id = $1 AND search_embedding IS NULL",
            )
            .bind(emoji_pk)
            .execute(&ctx.pool)
            .await;
            continue;
        };

        let (vec_opt, calls) = embedder
            .embed_media(
                &embed_bytes,
                &embed_mime,
                None,
                json!({"emoji": external_id, "kind": "custom_emoji"}),
            )
            .await;
        assets::record_calls(&ctx.pool, Some(asset_pk), "embed_emoji", &calls).await;
        let Some(vec) = vec_opt else {
            if is_transient_ai_failure(&calls) {
                // Transient upstream error: back off until the next tick.
                break;
            }
            tracing::warn!(
                event_name = "emoji_embed_rejected",
                emoji = %external_id,
                name = %name,
                content_type = %content_type,
                embed_mime = %embed_mime,
                "embedding provider permanently rejected custom emoji; continuing queue"
            );
            let _ = sqlx::query(
                "UPDATE public.space_emojis
                 SET search_embedded_at = now()
                 WHERE id = $1 AND search_embedding IS NULL",
            )
            .bind(emoji_pk)
            .execute(&ctx.pool)
            .await;
            continue;
        };

        sqlx::query(
            "UPDATE public.space_emojis
             SET search_embedding = $2, search_embedded_at = now()
             WHERE id = $1",
        )
        .bind(emoji_pk)
        .bind(&vec)
        .execute(&ctx.pool)
        .await
        .map_err(|e| format!("save emoji embedding failed: {e}"))?;

        let reaction_key = format!("custom:{external_id}");
        let _ = sqlx::query(
            "INSERT INTO public.search_jobs (
                 message_id, channel_id, space_id, kind, generation, attempts,
                 available_at, locked_at, finished_at, last_error, updated_at
             )
             SELECT DISTINCT
                 m.id, m.channel_id, c.space_id, 'upsert', 1, 0,
                 now(), NULL::timestamptz, NULL::timestamptz, NULL::text, now()
             FROM public.message_reactions r
             JOIN public.messages m ON m.id = r.message_id
             JOIN public.channels c ON c.id = m.channel_id
             WHERE r.emoji = $1
               AND r.deleted_at IS NULL
               AND m.deleted_at IS NULL
             ON CONFLICT (message_id) DO UPDATE SET
                 channel_id = EXCLUDED.channel_id,
                 space_id = EXCLUDED.space_id,
                 kind = 'upsert',
                 generation = public.search_jobs.generation + 1,
                 attempts = 0,
                 available_at = now(),
                 finished_at = NULL,
                 last_error = NULL,
                 updated_at = now()",
        )
        .bind(&reaction_key)
        .execute(&ctx.pool)
        .await;

        ctx.wake.notify_one();
        embedded += 1;
    }

    Ok(embedded)
}

async fn run_upsert(
    ctx: &WorkerContext,
    message_id: i64,
    fallback_space: Option<i64>,
) -> Result<(), String> {
    let row: Option<MessageRow> = sqlx::query_as(
        "SELECT m.id, m.channel_id, c.space_id, m.user_id, m.payload, m.created_at,
                m.deleted_at, m.thread_root_id
         FROM public.messages m
         JOIN public.channels c ON c.id = m.channel_id
         WHERE m.id = $1",
    )
    .bind(message_id)
    .fetch_optional(&ctx.pool)
    .await
    .map_err(|e| format!("load message for search failed: {e}"))?;

    let Some((
        id,
        channel_id,
        space_id,
        author_user_id,
        payload,
        created_at,
        deleted_at,
        thread_root_id,
    )) = row
    else {
        return run_delete(ctx, message_id, fallback_space).await;
    };

    let namespace = ctx.turbopuffer.namespace_for_space(space_id);
    if deleted_at.is_some() {
        return ctx.turbopuffer.delete_message_docs(&namespace, id).await;
    }

    let asset_rows: Vec<AssetRow> = sqlx::query_as(
        "SELECT id, external_id, kind, content_type, filename, preview_content_type, voice, transcript, transcript_status
         FROM public.assets
         WHERE message_id = $1 AND deleted_at IS NULL AND purged_at IS NULL
         ORDER BY position ASC NULLS LAST, id ASC",
    )
    .bind(id)
    .fetch_all(&ctx.pool)
    .await
    .map_err(|e| format!("load assets for search failed: {e}"))?;

    let reaction_rows: Vec<ReactionEmojiRow> = sqlx::query_as(
        "SELECT r.emoji, e.external_id, e.asset_id, e.name, e.search_embedding
         FROM public.message_reactions r
         LEFT JOIN public.space_emojis e
           ON r.emoji LIKE 'custom:%' AND e.external_id = substr(r.emoji, 8)
         WHERE r.message_id = $1 AND r.deleted_at IS NULL",
    )
    .bind(id)
    .fetch_all(&ctx.pool)
    .await
    .map_err(|e| format!("load reactions for search failed: {e}"))?;

    let author_id = author_user_id.unwrap_or(0);
    let author_type = if author_user_id.is_some() {
        "user"
    } else {
        "guest"
    }
    .to_owned();
    let created_ms = created_at.timestamp_millis();
    let is_pinned = payload.get("pin").is_some_and(Value::is_object);
    let is_thread = thread_root_id.is_some();

    let (mention_user_ids, mention_role_ids, mention_channel_ids) = extract_mentions(&payload);
    let mut has = extract_has_tags(&payload, &asset_rows, is_pinned);
    if !reaction_rows.is_empty() {
        push_dedup(&mut has, "reaction");
    }

    let mut seen_custom_emojis: HashSet<String> = HashSet::new();
    let mut custom_emoji_docs: Vec<(String, String, String, Vec<f32>)> = Vec::new();
    let mut custom_emoji_names: Vec<String> = Vec::new();
    for (emoji_key, emoji_ext, emoji_asset, emoji_name, emoji_vec) in reaction_rows {
        if emoji_key.starts_with("custom:") {
            push_dedup(&mut has, "emoji");
        }
        if let (Some(ext), Some(asset), Some(name)) = (emoji_ext, emoji_asset, emoji_name)
            && seen_custom_emojis.insert(ext.clone())
        {
            custom_emoji_names.push(format!(":{name}:"));
            if let Some(vec) = emoji_vec {
                custom_emoji_docs.push((ext, asset, name, vec));
            }
        }
    }

    let mut combined_text = build_message_text(&payload, &asset_rows);
    if !custom_emoji_names.is_empty() {
        if !combined_text.is_empty() {
            combined_text.push('\n');
        }
        combined_text.push_str(&custom_emoji_names.join(" "));
    }

    let mut rows: Vec<SearchRow> = Vec::new();
    let base_row = SearchRow {
        id: format!("msg:{id}"),
        message_id: id,
        channel_id,
        space_id: space_id.unwrap_or(0),
        author_id,
        author_type: author_type.clone(),
        doc_kind: if has.iter().any(|h| h == "voice")
            && payload
                .pointer("/content/text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .is_empty()
        {
            "transcript".into()
        } else {
            "message".into()
        },
        asset_id: None,
        chunk_index: None,
        created_at: created_ms,
        is_pinned,
        is_thread,
        has: has.clone(),
        mention_user_ids: mention_user_ids.clone(),
        mention_role_ids: mention_role_ids.clone(),
        mention_channel_ids: mention_channel_ids.clone(),
        text: combined_text.clone(),
        vector: None,
    };

    // Embed primary message text only when there is meaningful human text
    // (skip bare media filenames like `IMG_6517.webp` — those still stay in
    // `primary.text` for BM25 keyword search, while images/videos/voice notes
    // get their own dedicated multimodal/transcript vectors).
    let embed_text_input = build_semantic_message_text(&payload, &asset_rows, &custom_emoji_names);
    let mut primary = base_row.clone();
    if !embed_text_input.is_empty()
        && let Some(embedder) = &ctx.embedder
    {
        let (vec, calls) = embedder
            .embed_text(&embed_text_input, false, json!({"messageId": id}))
            .await;
        assets::record_calls(&ctx.pool, None, "embed_message", &calls).await;
        primary.vector = vec;
    }
    rows.push(primary);

    // Index visually embedded custom emoji reactions attached to this message.
    for (emoji_ext, emoji_asset, emoji_name, emoji_vec) in custom_emoji_docs {
        let mut emoji_row = base_row.clone();
        emoji_row.id = format!("emoji:{id}:{emoji_ext}");
        emoji_row.doc_kind = "emoji".into();
        emoji_row.asset_id = Some(emoji_asset);
        emoji_row.text = format!(":{emoji_name}:");
        emoji_row.vector = Some(emoji_vec);
        rows.push(emoji_row);
    }

    // Index each attachment: multimodal image/video embeddings + chunked documents.
    if let Some(assets_store) = &ctx.assets {
        for (
            asset_pk,
            external_id,
            kind,
            content_type,
            filename,
            preview_content_type,
            _voice,
            cached_transcript,
            transcript_status,
        ) in &asset_rows
        {
            match kind.as_str() {
                "image" => {
                    if let Some(embedder) = &ctx.embedder {
                        let mut multi_embedded = false;
                        if content_type == "image/gif"
                            && let Ok(workdir) = video::TempWorkDir::create(external_id).await
                        {
                            let gif_path = workdir.path().join("source.gif");
                            let orig_key = assets::original_key(external_id);
                            if assets_store
                                .download_object_to_file(
                                    &orig_key,
                                    &gif_path,
                                    MAX_GIF_FETCH_BYTES as u64,
                                )
                                .await
                                .is_ok()
                            {
                                let frames = video::extract_animated_gif_frames(&gif_path).await;
                                for (idx, jpeg) in frames.into_iter().enumerate() {
                                    let (vec, calls) = embedder
                                        .embed_media(
                                            &jpeg,
                                            "image/jpeg",
                                            None,
                                            json!({
                                                "messageId": id,
                                                "asset": external_id,
                                                "kind": "gif_frame",
                                                "frame": idx
                                            }),
                                        )
                                        .await;
                                    assets::record_calls(
                                        &ctx.pool,
                                        Some(*asset_pk),
                                        "embed_image",
                                        &calls,
                                    )
                                    .await;
                                    if let Some(vec) = vec {
                                        let mut att_row = base_row.clone();
                                        att_row.id = format!("att:{external_id}:f{idx}");
                                        att_row.doc_kind = "image".into();
                                        att_row.asset_id = Some(external_id.clone());
                                        att_row.text = filename.clone();
                                        att_row.vector = Some(vec);
                                        rows.push(att_row);
                                        multi_embedded = true;
                                    }
                                }
                            }
                        }

                        if !multi_embedded {
                            let (key, mime) = match preview_content_type.as_deref() {
                                Some(pt) => (assets::preview_key(external_id), pt),
                                None => (assets::original_key(external_id), content_type.as_str()),
                            };
                            if let Ok(bytes) = assets_store
                                .download_object(&key, MAX_IMAGE_EMBED_BYTES)
                                .await
                            {
                                let (embed_bytes, embed_mime) = normalize_embed_image_for_model(
                                    external_id,
                                    bytes,
                                    mime.to_owned(),
                                )
                                .await;
                                let (vec, calls) = embedder
                                    .embed_media(
                                        &embed_bytes,
                                        &embed_mime,
                                        None,
                                        json!({"messageId": id, "asset": external_id}),
                                    )
                                    .await;
                                assets::record_calls(&ctx.pool, None, "embed_image", &calls).await;
                                if let Some(vec) = vec {
                                    let mut att_row = base_row.clone();
                                    att_row.id = format!("att:{external_id}");
                                    att_row.doc_kind = "image".into();
                                    att_row.asset_id = Some(external_id.clone());
                                    att_row.text = filename.clone();
                                    att_row.vector = Some(vec);
                                    rows.push(att_row);
                                }
                            }
                        }
                    }
                }
                "video" => {
                    // 1. Always embed the lightweight poster thumbnail first so even
                    //    oversized or unprobed videos are immediately searchable.
                    if let (Some(embedder), Some(pt)) =
                        (&ctx.embedder, preview_content_type.as_deref())
                    {
                        let key = assets::preview_key(external_id);
                        if let Ok(bytes) = assets_store
                            .download_object(&key, MAX_IMAGE_EMBED_BYTES)
                            .await
                        {
                            let (embed_bytes, embed_mime) =
                                normalize_embed_image_for_model(external_id, bytes, pt.to_owned())
                                    .await;
                            let (vec, calls) = embedder
                                .embed_media(
                                    &embed_bytes,
                                    &embed_mime,
                                    None,
                                    json!({"messageId": id, "asset": external_id, "kind": "video_preview"}),
                                )
                                .await;
                            assets::record_calls(&ctx.pool, Some(*asset_pk), "embed_video", &calls)
                                .await;
                            if let Some(vec) = vec {
                                let mut att_row = base_row.clone();
                                att_row.id = format!("att:{external_id}");
                                att_row.doc_kind = "video".into();
                                att_row.asset_id = Some(external_id.clone());
                                att_row.text = filename.clone();
                                att_row.vector = Some(vec);
                                rows.push(att_row);
                            }
                        }
                    }

                    // 2. Stream original video to a temp file for adaptive multi-frame
                    //    keyframe sampling and audio-track transcription.
                    let mut video_transcript = cached_transcript
                        .as_deref()
                        .map(str::trim)
                        .filter(|t| !t.is_empty())
                        .map(str::to_owned);
                    let needs_transcript =
                        ctx.ai.is_some() && transcript_status.as_deref() != Some("ready");

                    if (ctx.embedder.is_some() || needs_transcript)
                        && let Ok(workdir) = video::TempWorkDir::create(external_id).await
                    {
                        let video_path = workdir.path().join("source.media");
                        let orig_key = assets::original_key(external_id);
                        if assets_store
                            .download_object_to_file(
                                &orig_key,
                                &video_path,
                                video::MAX_VIDEO_DOWNLOAD_BYTES,
                            )
                            .await
                            .is_ok()
                            && let Some(probe) = video::probe_video(&video_path).await
                        {
                            if let Some(embedder) = &ctx.embedder {
                                let timestamps =
                                    video::compute_frame_timestamps(probe.duration_secs);
                                for sec in timestamps {
                                    let Some(jpeg) =
                                        video::extract_frame_jpeg(&video_path, sec).await
                                    else {
                                        continue;
                                    };
                                    let (vec, calls) = embedder
                                        .embed_media(
                                            &jpeg,
                                            "image/jpeg",
                                            None,
                                            json!({
                                                "messageId": id,
                                                "asset": external_id,
                                                "kind": "video_frame",
                                                "sec": sec
                                            }),
                                        )
                                        .await;
                                    assets::record_calls(
                                        &ctx.pool,
                                        Some(*asset_pk),
                                        "embed_video_frame",
                                        &calls,
                                    )
                                    .await;
                                    if let Some(vec) = vec {
                                        let mut frame_row = base_row.clone();
                                        frame_row.id = format!("vid:{external_id}:{sec}");
                                        frame_row.doc_kind = "video".into();
                                        frame_row.asset_id = Some(external_id.clone());
                                        frame_row.chunk_index = Some(i64::from(sec));
                                        frame_row.text = filename.clone();
                                        frame_row.vector = Some(vec);
                                        rows.push(frame_row);
                                    }
                                }
                            }

                            if needs_transcript && let Some(ai) = &ctx.ai {
                                if !probe.has_audio {
                                    let _ = sqlx::query(
                                        "UPDATE public.assets
                                         SET transcript = '', transcript_status = 'ready'
                                         WHERE id = $1 AND NOT voice AND transcript_status IS NULL",
                                    )
                                    .bind(*asset_pk)
                                    .execute(&ctx.pool)
                                    .await;
                                } else {
                                    let audio_path = workdir.path().join("audio.mp3");
                                    if let Some(audio_bytes) =
                                        video::extract_audio_mp3(&video_path, &audio_path).await
                                    {
                                        let (text_opt, calls) = ai
                                            .transcribe(
                                                &audio_bytes,
                                                "mp3",
                                                json!({
                                                    "messageId": id,
                                                    "asset": external_id,
                                                    "kind": "video_audio"
                                                }),
                                            )
                                            .await;
                                        assets::record_calls(
                                            &ctx.pool,
                                            Some(*asset_pk),
                                            "transcribe_video",
                                            &calls,
                                        )
                                        .await;
                                        if let Some(text) = text_opt {
                                            let trimmed = text.trim().to_owned();
                                            let _ = sqlx::query(
                                                "UPDATE public.assets
                                                 SET transcript = $2, transcript_status = 'ready'
                                                 WHERE id = $1 AND NOT voice",
                                            )
                                            .bind(*asset_pk)
                                            .bind(&trimmed)
                                            .execute(&ctx.pool)
                                            .await;
                                            if !trimmed.is_empty() {
                                                video_transcript = Some(trimmed);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // 3. Index video audio transcript chunks (BM25 + semantic) when available.
                    if let Some(transcript_text) = video_transcript {
                        let chunks = chunker::chunk_document(&transcript_text);
                        for (chunk_idx, chunk_str) in chunks.into_iter().enumerate() {
                            let vec = if let Some(embedder) = &ctx.embedder {
                                let (v, calls) = embedder
                                    .embed_text(
                                        &chunk_str,
                                        false,
                                        json!({
                                            "messageId": id,
                                            "asset": external_id,
                                            "kind": "video_transcript",
                                            "chunk": chunk_idx
                                        }),
                                    )
                                    .await;
                                assets::record_calls(
                                    &ctx.pool,
                                    Some(*asset_pk),
                                    "embed_video_transcript",
                                    &calls,
                                )
                                .await;
                                v
                            } else {
                                None
                            };
                            let mut tr_row = base_row.clone();
                            tr_row.id = format!("vidtr:{external_id}:{chunk_idx}");
                            tr_row.doc_kind = "transcript".into();
                            tr_row.asset_id = Some(external_id.clone());
                            tr_row.chunk_index = Some(chunk_idx as i64);
                            tr_row.text = chunk_str;
                            tr_row.vector = vec;
                            rows.push(tr_row);
                        }
                    }
                }
                "file" => {
                    let key = assets::original_key(external_id);
                    if let Ok(bytes) = assets_store.download_object(&key, MAX_DOC_BYTES).await {
                        if let Some(doc_text) =
                            chunker::extract_document_text(&bytes, content_type, filename)
                        {
                            let chunks = chunker::chunk_document(&doc_text);
                            for (chunk_idx, chunk_str) in chunks.into_iter().enumerate() {
                                let vec = if let Some(embedder) = &ctx.embedder {
                                    let (v, calls) = embedder
                                        .embed_text(
                                            &format!("{filename}\n{chunk_str}"),
                                            false,
                                            json!({"messageId": id, "asset": external_id, "chunk": chunk_idx}),
                                        )
                                        .await;
                                    assets::record_calls(&ctx.pool, None, "embed_doc", &calls)
                                        .await;
                                    v
                                } else {
                                    None
                                };
                                let mut doc_row = base_row.clone();
                                doc_row.id = format!("doc:{external_id}:{chunk_idx}");
                                doc_row.doc_kind = "document".into();
                                doc_row.asset_id = Some(external_id.clone());
                                doc_row.chunk_index = Some(chunk_idx as i64);
                                doc_row.text = chunk_str;
                                doc_row.vector = vec;
                                rows.push(doc_row);
                            }
                        } else if content_type == "application/pdf" {
                            // Scanned or compressed PDF: embed directly via multimodal model.
                            if let Some(embedder) = &ctx.embedder {
                                let (vec, calls) = embedder
                                    .embed_media(
                                        &bytes,
                                        "application/pdf",
                                        Some(filename),
                                        json!({"messageId": id, "asset": external_id, "kind": "pdf"}),
                                    )
                                    .await;
                                assets::record_calls(&ctx.pool, None, "embed_pdf", &calls).await;
                                if let Some(vec) = vec {
                                    let mut doc_row = base_row.clone();
                                    doc_row.id = format!("doc:{external_id}:0");
                                    doc_row.doc_kind = "document".into();
                                    doc_row.asset_id = Some(external_id.clone());
                                    doc_row.chunk_index = Some(0);
                                    doc_row.text = filename.clone();
                                    doc_row.vector = Some(vec);
                                    rows.push(doc_row);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // Index Klipy GIF by transiently sampling up to 3 evenly-spaced frames
    // (start / middle / end) with ffmpeg so mid-GIF captions and scenes match
    // without persisting any GIF media on disk or R2. Falls back to the still
    // frame if the animated asset cannot be sampled.
    if let Some(embedder) = &ctx.embedder {
        if let Some(gif) = payload.pointer("/content/gif").and_then(Value::as_object) {
            let gif_title = gif.get("title").and_then(Value::as_str);
            let animated_url = gif
                .get("mp4")
                .or_else(|| gif.get("gif"))
                .or_else(|| gif.get("webp"))
                .or_else(|| gif.get("url"))
                .and_then(Value::as_str)
                .filter(|u| u.starts_with("https://"));
            let still_url = gif
                .get("still")
                .or_else(|| gif.get("previewUrl"))
                .or_else(|| gif.get("webp"))
                .or_else(|| gif.get("gif"))
                .or_else(|| gif.get("url"))
                .and_then(Value::as_str)
                .filter(|u| u.starts_with("https://"));

            let mut gif_embedded = false;
            if let Some(url) = animated_url
                && let Ok(workdir) = video::TempWorkDir::create(&format!("gif-{id}")).await
            {
                let media_path = workdir.path().join("source.media");
                if fetch_public_media_to_file(&ctx.http, url, &media_path, MAX_GIF_FETCH_BYTES)
                    .await
                {
                    let frames = video::extract_animated_gif_frames(&media_path).await;
                    for (idx, jpeg) in frames.into_iter().enumerate() {
                        let (vec, calls) = embedder
                            .embed_media(
                                &jpeg,
                                "image/jpeg",
                                None,
                                json!({"messageId": id, "kind": "gif_frame", "frame": idx}),
                            )
                            .await;
                        assets::record_calls(&ctx.pool, None, "embed_gif", &calls).await;
                        if let Some(vec) = vec {
                            let mut gif_row = base_row.clone();
                            gif_row.id = format!("gif:{id}:{idx}");
                            gif_row.doc_kind = "image".into();
                            gif_row.text = gif_title.unwrap_or("GIF").to_owned();
                            gif_row.vector = Some(vec);
                            rows.push(gif_row);
                            gif_embedded = true;
                        }
                    }
                }
            }

            if !gif_embedded
                && let Some(url) = still_url
                && let Some((bytes, mime)) = fetch_public_image(&ctx.http, url).await
            {
                let (embed_bytes, embed_mime) =
                    normalize_embed_image_for_model(url, bytes, mime).await;
                let (vec, calls) = embedder
                    .embed_media(
                        &embed_bytes,
                        &embed_mime,
                        None,
                        json!({"messageId": id, "kind": "gif"}),
                    )
                    .await;
                assets::record_calls(&ctx.pool, None, "embed_gif", &calls).await;
                if let Some(vec) = vec {
                    let mut gif_row = base_row.clone();
                    gif_row.id = format!("gif:{id}");
                    gif_row.doc_kind = "image".into();
                    gif_row.text = gif_title.unwrap_or("GIF").to_owned();
                    gif_row.vector = Some(vec);
                    rows.push(gif_row);
                }
            }
        }

        // Index link-embed images, thumbnails, and video/player posters (Caper v1 blocks[] and legacy).
        if let Some(embeds) = payload.pointer("/content/embeds").and_then(Value::as_array) {
            let mut visual_idx = 0usize;
            for embed in embeds.iter().take(5) {
                let embed_caption = extract_embed_caption(embed);
                for img_url in extract_embed_image_urls(embed) {
                    if visual_idx >= 6 {
                        break;
                    }
                    if let Some((bytes, mime)) = fetch_public_image(&ctx.http, &img_url).await {
                        // Embed pure visual pixels (no unrelated joke caption!) so photos
                        // inside link embeds (e.g. tweets) match visual queries accurately.
                        let (embed_bytes, embed_mime) =
                            normalize_embed_image_for_model(&img_url, bytes, mime).await;
                        let (vec, calls) = embedder
                            .embed_media(
                                &embed_bytes,
                                &embed_mime,
                                None,
                                json!({"messageId": id, "kind": "embed_image", "embedIndex": visual_idx}),
                            )
                            .await;
                        assets::record_calls(&ctx.pool, None, "embed_link_image", &calls).await;
                        if let Some(vec) = vec {
                            let mut emb_row = base_row.clone();
                            emb_row.id = format!("emb:{id}:{visual_idx}");
                            emb_row.doc_kind = "embed_image".into();
                            emb_row.text = embed_caption.clone().unwrap_or_default();
                            emb_row.vector = Some(vec);
                            rows.push(emb_row);
                            visual_idx += 1;
                        }
                    }
                }
            }
        }
    }

    ctx.turbopuffer
        .replace_message_docs(&namespace, id, &rows)
        .await?;

    if let Some(sid) = space_id {
        let _ = sqlx::query(
            "INSERT INTO public.search_space_state (space_id, doc_count, updated_at)
             VALUES ($1, 1, now())
             ON CONFLICT (space_id) DO UPDATE
             SET doc_count = public.search_space_state.doc_count + 1, updated_at = now()",
        )
        .bind(sid)
        .execute(&ctx.pool)
        .await;
    }

    Ok(())
}

async fn fetch_public_image(http: &reqwest::Client, url: &str) -> Option<(Vec<u8>, String)> {
    let mut resp = http
        .get(url)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("image/jpeg")
        .split(';')
        .next()
        .unwrap_or("image/jpeg")
        .trim()
        .to_ascii_lowercase();
    if !content_type.starts_with("image/") {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = resp.chunk().await.ok()? {
        if bytes.len().saturating_add(chunk.len()) > MAX_EMBED_THUMB_BYTES {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    (!bytes.is_empty()).then_some((bytes, content_type))
}

/// Returns true when an embedding failure looks retryable (network/timeout,
/// rate limit, or 5xx) rather than a permanent 4xx rejection for one asset.
fn is_transient_ai_failure(calls: &[crate::ai::Call]) -> bool {
    calls.is_empty()
        || calls
            .iter()
            .any(|c| matches!(c.http_status, None | Some(408 | 425 | 429 | 500..=599)))
}

/// Converts custom emoji assets into a format accepted by multimodal embedding
/// models (`image/png` or `image/jpeg`). WebP, GIF, AVIF, and oversized files
/// are transcoded to lossless PNG via `ffmpeg` (unwrapping animated WebP's
/// first frame when needed) so transparency is preserved cleanly.
async fn normalize_emoji_image_for_model(
    tag: &str,
    bytes: Vec<u8>,
    mime: &str,
) -> Option<(Vec<u8>, String)> {
    let lower = mime.trim().to_ascii_lowercase();
    if matches!(lower.as_str(), "image/png" | "image/jpeg") && bytes.len() <= 2 * 1024 * 1024 {
        return Some((bytes, lower));
    }
    let short_tag: String = tag
        .chars()
        .rev()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(10)
        .collect();
    let input_bytes = if lower == "image/webp" {
        video::unwrap_animated_webp_first_frame(&bytes).unwrap_or(bytes)
    } else {
        bytes
    };
    let workdir = video::TempWorkDir::create(&format!("emoji-{short_tag}"))
        .await
        .ok()?;
    let src = workdir.path().join("source.img");
    tokio::fs::write(&src, &input_bytes).await.ok()?;
    let png = video::extract_emoji_png(&src, lower == "image/gif").await?;
    Some((png, "image/png".to_owned()))
}

/// Converts oversized (> 2 MiB) or non-PNG/JPEG images (WebP, GIF, AVIF, etc.)
/// into a compact 768px JPEG transiently via `ffmpeg` so multimodal embedding
/// APIs (which officially accept only PNG and JPEG) always accept them.
pub(crate) async fn normalize_embed_image_for_model(
    tag: &str,
    bytes: Vec<u8>,
    mime: String,
) -> (Vec<u8>, String) {
    let lower = mime.trim().to_ascii_lowercase();
    let needs_transcode =
        bytes.len() > 2 * 1024 * 1024 || !matches!(lower.as_str(), "image/jpeg" | "image/png");
    if !needs_transcode {
        return (bytes, lower);
    }
    let short_tag: String = tag
        .chars()
        .rev()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(10)
        .collect();
    let input_bytes = if lower == "image/webp" {
        video::unwrap_animated_webp_first_frame(&bytes).unwrap_or_else(|| bytes.clone())
    } else {
        bytes.clone()
    };
    if let Ok(workdir) = video::TempWorkDir::create(&format!("emb-{short_tag}")).await {
        let src = workdir.path().join("source.img");
        if tokio::fs::write(&src, &input_bytes).await.is_ok()
            && let Some(jpeg) = video::extract_frame_jpeg(&src, 0).await
        {
            return (jpeg, "image/jpeg".to_owned());
        }
    }
    (bytes, lower)
}

async fn fetch_public_media_to_file(
    http: &reqwest::Client,
    url: &str,
    dest: &std::path::Path,
    max_bytes: usize,
) -> bool {
    let Ok(mut resp) = http.get(url).timeout(Duration::from_secs(15)).send().await else {
        return false;
    };
    if !resp.status().is_success() {
        return false;
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if !content_type.starts_with("image/") && !content_type.starts_with("video/") {
        return false;
    }
    let Ok(mut file) = tokio::fs::File::create(dest).await else {
        return false;
    };
    let mut written = 0usize;
    while let Ok(Some(chunk)) = resp.chunk().await {
        written = written.saturating_add(chunk.len());
        if written > max_bytes {
            return false;
        }
        if tokio::io::AsyncWriteExt::write_all(&mut file, &chunk)
            .await
            .is_err()
        {
            return false;
        }
    }
    written > 0
}

fn extract_mentions(payload: &Value) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut users = Vec::new();
    let mut roles = Vec::new();
    let mut channels = Vec::new();
    if let Some(entries) = payload
        .pointer("/content/mentions")
        .and_then(Value::as_array)
    {
        for entry in entries {
            let kind = entry.get("type").and_then(Value::as_str).unwrap_or("");
            let id = entry.get("id").and_then(Value::as_str).unwrap_or("");
            if id.is_empty() {
                continue;
            }
            match kind {
                "user" => push_dedup(&mut users, id),
                "role" => push_dedup(&mut roles, id),
                "channel" => push_dedup(&mut channels, id),
                _ => {}
            }
        }
    }
    (users, roles, channels)
}

fn extract_has_tags(payload: &Value, assets: &[AssetRow], is_pinned: bool) -> Vec<String> {
    let mut tags = Vec::new();
    if is_pinned {
        push_dedup(&mut tags, "pin");
    }
    if payload
        .get("reactions")
        .and_then(Value::as_array)
        .is_some_and(|arr| !arr.is_empty())
    {
        push_dedup(&mut tags, "reaction");
    }
    if payload
        .pointer("/content/gif")
        .is_some_and(Value::is_object)
    {
        push_dedup(&mut tags, "gif");
        push_dedup(&mut tags, "image");
    }
    if payload
        .pointer("/content/embeds")
        .and_then(Value::as_array)
        .is_some_and(|arr| !arr.is_empty())
    {
        push_dedup(&mut tags, "embed");
        push_dedup(&mut tags, "link");
    }
    let text = payload
        .pointer("/content/text")
        .and_then(Value::as_str)
        .unwrap_or("");
    if text.contains("http://") || text.contains("https://") {
        push_dedup(&mut tags, "link");
    }
    for (_, _, kind, content_type, _, _, voice, _, _) in assets {
        if *voice {
            push_dedup(&mut tags, "voice");
            push_dedup(&mut tags, "audio");
        } else {
            match kind.as_str() {
                "image" => {
                    push_dedup(&mut tags, "image");
                    if content_type == "image/gif" {
                        push_dedup(&mut tags, "gif");
                    }
                }
                "video" => push_dedup(&mut tags, "video"),
                "audio" => push_dedup(&mut tags, "audio"),
                _ => push_dedup(&mut tags, "file"),
            }
        }
    }
    tags
}

fn build_message_text(payload: &Value, assets: &[AssetRow]) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(text) = payload.pointer("/content/text").and_then(Value::as_str) {
        let t = text.trim();
        if !t.is_empty() {
            parts.push(t.to_owned());
        }
    }
    if let Some(gif_title) = payload
        .pointer("/content/gif/title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        parts.push(gif_title.to_owned());
    }
    if let Some(embeds) = payload.pointer("/content/embeds").and_then(Value::as_array) {
        for embed in embeds {
            extract_embed_text(embed, &mut parts);
        }
    }
    for (_, _, _, _, filename, _, _, transcript, _) in assets {
        let name = filename.trim();
        if !name.is_empty() && name != "Voice message.m4a" {
            parts.push(name.to_owned());
        }
        if let Some(tr) = transcript
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            parts.push(tr.to_owned());
        }
    }
    parts.join("\n")
}

/// Builds the text sent to `embed_text` for the primary `msg:{id}` row.
/// Omits media attachment filenames (like `IMG_6517.webp` or `video.mp4`), which
/// otherwise produce noisy text embeddings that false-match unrelated queries like
/// "breakfast" or "coffee". Filenames remain in `build_message_text` for BM25.
fn build_semantic_message_text(
    payload: &Value,
    assets: &[AssetRow],
    custom_emoji_names: &[String],
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(text) = payload.pointer("/content/text").and_then(Value::as_str) {
        let t = text.trim();
        if !t.is_empty() {
            parts.push(t.to_owned());
        }
    }
    if let Some(gif_title) = payload
        .pointer("/content/gif/title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        parts.push(gif_title.to_owned());
    }
    if let Some(embeds) = payload.pointer("/content/embeds").and_then(Value::as_array) {
        for embed in embeds {
            extract_embed_text(embed, &mut parts);
        }
    }
    for (_, _, kind, _, filename, _, _, transcript, _) in assets {
        if kind == "file" {
            let name = filename.trim();
            if !name.is_empty() && !super::turbopuffer::is_media_filename_only(name) {
                parts.push(name.to_owned());
            }
        }
        if let Some(tr) = transcript
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            parts.push(tr.to_owned());
        }
    }
    if !custom_emoji_names.is_empty() {
        parts.push(custom_emoji_names.join(" "));
    }
    parts.join("\n")
}

fn push_dedup(list: &mut Vec<String>, value: &str) {
    if !list.iter().any(|existing| existing == value) {
        list.push(value.to_owned());
    }
}

fn push_trimmed(parts: &mut Vec<String>, value: Option<&str>) {
    if let Some(v) = value.map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(v.to_owned());
    }
}

/// Extracts searchable text from both Caper v1 `blocks[]` embeds (tweets,
/// YouTube, articles, etc.) and legacy flat embed objects.
fn extract_embed_text(embed: &Value, parts: &mut Vec<String>) {
    for field in ["title", "description", "siteName", "url"] {
        push_trimmed(parts, embed.get(field).and_then(Value::as_str));
    }
    if let Some(site) = embed.get("site").and_then(Value::as_object) {
        push_trimmed(parts, site.get("name").and_then(Value::as_str));
        push_trimmed(parts, site.get("domain").and_then(Value::as_str));
    }
    if let Some(blocks) = embed.get("blocks").and_then(Value::as_array) {
        for block in blocks {
            let kind = block.get("type").and_then(Value::as_str).unwrap_or("");
            match kind {
                "author" => {
                    push_trimmed(parts, block.get("name").and_then(Value::as_str));
                    push_trimmed(parts, block.get("handle").and_then(Value::as_str));
                }
                "title" | "text" | "footer" => {
                    push_trimmed(parts, block.get("text").and_then(Value::as_str));
                }
                "images" => {
                    if let Some(items) = block.get("items").and_then(Value::as_array) {
                        for item in items {
                            push_trimmed(parts, item.get("alt").and_then(Value::as_str));
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

fn extract_embed_caption(embed: &Value) -> Option<String> {
    if let Some(blocks) = embed.get("blocks").and_then(Value::as_array) {
        for target in ["title", "text"] {
            for block in blocks {
                if block.get("type").and_then(Value::as_str) == Some(target)
                    && let Some(t) = block
                        .get("text")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                {
                    return Some(t.chars().take(180).collect());
                }
            }
        }
    }
    embed
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(180).collect())
}

fn extract_embed_image_urls(embed: &Value) -> Vec<String> {
    let mut urls = Vec::new();
    let mut add = |u: Option<&str>| {
        if let Some(url) = u.map(str::trim).filter(|u| u.starts_with("https://")) {
            push_dedup(&mut urls, url);
        }
    };
    if let Some(blocks) = embed.get("blocks").and_then(Value::as_array) {
        for block in blocks {
            match block.get("type").and_then(Value::as_str).unwrap_or("") {
                "images" => {
                    if let Some(items) = block.get("items").and_then(Value::as_array) {
                        for item in items.iter().take(4) {
                            add(item.get("url").and_then(Value::as_str));
                        }
                    }
                }
                "video" | "player" => {
                    add(block.get("poster").and_then(Value::as_str));
                }
                _ => {}
            }
        }
    }
    add(embed.pointer("/image/url").and_then(Value::as_str));
    add(embed.pointer("/thumbnail/url").and_then(Value::as_str));
    urls
}
