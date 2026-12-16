-- Custom emoji semantic embeddings + reaction-change search re-indexing.
-- Each space_emojis row is embedded once (~3 KB for 768 f32 dims) so both
-- message search (has:emoji + visual matches) and semantic custom emoji picker
-- search work without re-embedding on every reaction.

ALTER TABLE public.space_emojis
    ADD COLUMN IF NOT EXISTS search_embedding real[],
    ADD COLUMN IF NOT EXISTS search_embedded_at timestamptz;

CREATE INDEX IF NOT EXISTS space_emojis_pending_embed_idx
    ON public.space_emojis (id)
    WHERE deleted_at IS NULL AND search_embedded_at IS NULL;

CREATE OR REPLACE FUNCTION public.enqueue_reaction_search_job() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    target_message bigint;
    target_channel bigint;
    target_space bigint;
BEGIN
    target_message := CASE WHEN TG_OP = 'DELETE' THEN OLD.message_id ELSE NEW.message_id END;
    SELECT m.channel_id, c.space_id
      INTO target_channel, target_space
      FROM public.messages m
      JOIN public.channels c ON c.id = m.channel_id
     WHERE m.id = target_message AND m.deleted_at IS NULL;

    IF target_channel IS NULL THEN
        RETURN COALESCE(NEW, OLD);
    END IF;

    INSERT INTO public.search_jobs (
        message_id, channel_id, space_id, kind, generation, attempts,
        available_at, locked_at, finished_at, last_error, updated_at
    )
    VALUES (
        target_message, target_channel, target_space, 'upsert', 1, 0,
        now(), NULL, NULL, NULL, now()
    )
    ON CONFLICT (message_id) DO UPDATE SET
        channel_id = EXCLUDED.channel_id,
        space_id = EXCLUDED.space_id,
        kind = 'upsert',
        generation = public.search_jobs.generation + 1,
        attempts = 0,
        available_at = now(),
        finished_at = NULL,
        last_error = NULL,
        updated_at = now();

    RETURN COALESCE(NEW, OLD);
END
$$;

DROP TRIGGER IF EXISTS message_reactions_enqueue_search_job ON public.message_reactions;
CREATE TRIGGER message_reactions_enqueue_search_job
AFTER INSERT OR UPDATE OF deleted_at OR DELETE ON public.message_reactions
FOR EACH ROW
EXECUTE FUNCTION public.enqueue_reaction_search_job();

-- Re-enqueue existing messages with reactions so has:reaction, has:emoji, and
-- custom emoji matches are indexed into Turbopuffer.
INSERT INTO public.search_jobs (
    message_id, channel_id, space_id, kind, generation, attempts,
    available_at, locked_at, finished_at, last_error, updated_at
)
SELECT DISTINCT
    m.id, m.channel_id, c.space_id, 'upsert', 1, 0,
    now(), NULL::timestamptz, NULL::timestamptz, NULL::text, now()
FROM public.message_reactions r
JOIN public.messages m ON m.id = r.message_id
JOIN public.channels c ON c.id = m.channel_id
WHERE r.deleted_at IS NULL AND m.deleted_at IS NULL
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
