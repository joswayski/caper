-- Re-enqueue existing messages containing uploaded video attachments so
-- caper-worker extracts adaptive multi-frame keyframes and audio transcripts.

INSERT INTO public.search_jobs (
    message_id,
    channel_id,
    space_id,
    kind,
    generation,
    attempts,
    available_at,
    locked_at,
    finished_at,
    last_error,
    updated_at
)
SELECT DISTINCT
    m.id,
    m.channel_id,
    c.space_id,
    'upsert',
    1,
    0,
    now(),
    NULL::timestamptz,
    NULL::timestamptz,
    NULL::text,
    now()
FROM public.assets a
JOIN public.messages m ON m.id = a.message_id
JOIN public.channels c ON c.id = m.channel_id
WHERE a.kind = 'video'
  AND a.uploaded_at IS NOT NULL
  AND a.deleted_at IS NULL
  AND m.deleted_at IS NULL
ON CONFLICT (message_id) DO UPDATE SET
    channel_id = EXCLUDED.channel_id,
    space_id = EXCLUDED.space_id,
    kind = 'upsert',
    generation = public.search_jobs.generation + 1,
    attempts = 0,
    available_at = now(),
    locked_at = NULL,
    finished_at = NULL,
    last_error = NULL,
    updated_at = now();
