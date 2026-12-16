-- Re-embed existing custom emojis using pure visual PNG/JPEG inputs (without
-- WebP/GIF rejection or shortcode text-hint dilution). The background worker
-- picks up rows with `search_embedded_at IS NULL` and also re-enqueues any
-- messages reacted with those emojis so Turbopuffer stays in sync.

UPDATE public.space_emojis
SET search_embedding = NULL,
    search_embedded_at = NULL
WHERE deleted_at IS NULL;
