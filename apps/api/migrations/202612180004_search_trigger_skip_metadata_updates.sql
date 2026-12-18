-- Skip search re-indexing when an UPDATE only changes non-indexed metadata
-- (thread summary, redacted reply quote, sequence counters, or reactions,
-- which `message_reactions_enqueue_search_job` already enqueues directly).
CREATE OR REPLACE FUNCTION public.enqueue_message_search_job() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    target_space bigint;
    job_kind text;
BEGIN
    IF TG_OP = 'UPDATE'
       AND OLD.deleted_at IS NOT DISTINCT FROM NEW.deleted_at
       AND (OLD.payload - 'thread' - 'replyTo' - 'reactionSeq' - 'pinSeq' - 'forwardSeq' - 'reactions')
           IS NOT DISTINCT FROM
           (NEW.payload - 'thread' - 'replyTo' - 'reactionSeq' - 'pinSeq' - 'forwardSeq' - 'reactions') THEN
        RETURN NEW;
    END IF;

    SELECT c.space_id INTO target_space FROM public.channels c WHERE c.id = NEW.channel_id;
    job_kind := CASE WHEN NEW.deleted_at IS NULL THEN 'upsert' ELSE 'delete' END;

    INSERT INTO public.search_jobs (message_id, channel_id, space_id, kind, generation, attempts, available_at, locked_at, finished_at, last_error, updated_at)
    VALUES (NEW.id, NEW.channel_id, target_space, job_kind, 1, 0, now(), NULL, NULL, NULL, now())
    ON CONFLICT (message_id) DO UPDATE SET
        channel_id = EXCLUDED.channel_id,
        space_id = EXCLUDED.space_id,
        kind = EXCLUDED.kind,
        generation = public.search_jobs.generation + 1,
        attempts = 0,
        available_at = now(),
        finished_at = NULL,
        last_error = NULL,
        updated_at = now();

    RETURN NEW;
END
$$;
