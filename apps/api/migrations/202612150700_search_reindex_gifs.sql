-- Re-enqueue existing messages containing uploaded images, link embeds, or
-- KLIPY/animated GIFs so caper-worker re-embeds them with pure visual vectors
-- (unpolluted by unrelated tweet captions or hex filenames) and 3-frame GIF sampling.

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
FROM public.messages m
JOIN public.channels c ON c.id = m.channel_id
WHERE m.deleted_at IS NULL
  AND (
      jsonb_typeof(m.payload -> 'content' -> 'gif') = 'object'
      OR (
          jsonb_typeof(m.payload -> 'content' -> 'embeds') = 'array'
          AND jsonb_array_length(m.payload -> 'content' -> 'embeds') > 0
      )
      OR EXISTS (
          SELECT 1
          FROM public.assets a
          WHERE a.message_id = m.id
            AND a.deleted_at IS NULL
            AND a.kind = 'image'
      )
  )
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
