-- Operational queue and state for Turbopuffer hybrid/multimodal search.
-- Messages and assets remain the source of truth in Postgres and R2; every
-- insert, edit, soft-delete, reaction, pin, transcript, or link-embed update
-- bumps a coalesced row in `search_jobs` so `caper-worker` keeps Turbopuffer
-- in sync without losing rapid mutations.

CREATE TABLE search_jobs (
    message_id bigint PRIMARY KEY REFERENCES messages (id),
    channel_id bigint NOT NULL REFERENCES channels (id),
    space_id bigint REFERENCES spaces (id),
    kind text NOT NULL CHECK (kind IN ('upsert', 'delete')),
    generation bigint NOT NULL DEFAULT 1 CHECK (generation >= 1),
    attempts smallint NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    available_at timestamptz NOT NULL DEFAULT now(),
    locked_at timestamptz,
    finished_at timestamptz,
    last_error text,
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX search_jobs_pending
    ON search_jobs (available_at, message_id)
    WHERE finished_at IS NULL;

-- Tracks which spaces have at least one indexed document so global cross-space
-- search skips empty spaces instead of fanning out to unused namespaces.
CREATE TABLE search_space_state (
    space_id bigint PRIMARY KEY REFERENCES spaces (id),
    doc_count bigint NOT NULL DEFAULT 0 CHECK (doc_count >= 0),
    updated_at timestamptz NOT NULL DEFAULT now()
);

-- Tracks incremental historical backfill of messages that existed before search
-- indexing was enabled. Operational; safe to reset to re-index everything.
CREATE TABLE search_backfill_state (
    id smallint PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    last_message_id bigint NOT NULL DEFAULT 0 CHECK (last_message_id >= 0),
    completed_at timestamptz,
    updated_at timestamptz NOT NULL DEFAULT now()
);

INSERT INTO search_backfill_state (id, last_message_id)
VALUES (1, 0)
ON CONFLICT (id) DO NOTHING;

CREATE OR REPLACE FUNCTION enqueue_message_search_job() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    target_space bigint;
    job_kind text;
BEGIN
    IF TG_OP = 'UPDATE'
       AND OLD.deleted_at IS NOT DISTINCT FROM NEW.deleted_at
       AND OLD.payload IS NOT DISTINCT FROM NEW.payload THEN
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

CREATE TRIGGER messages_enqueue_search_job
AFTER INSERT OR UPDATE OF payload, deleted_at ON public.messages
FOR EACH ROW
EXECUTE FUNCTION enqueue_message_search_job();
