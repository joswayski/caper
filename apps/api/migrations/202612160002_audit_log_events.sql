-- Enrich space_audit_log with a first-class optional channel_id for
-- channel-scoped events and indexes for action, actor, and channel filtering.
ALTER TABLE public.space_audit_log
    ADD COLUMN IF NOT EXISTS channel_id bigint REFERENCES public.channels (id);

UPDATE public.space_audit_log a
SET channel_id = c.id
FROM public.channels c
WHERE a.channel_id IS NULL
  AND a.action LIKE 'channel.%'
  AND c.space_id = a.space_id
  AND c.external_id = a.target_id;

CREATE INDEX IF NOT EXISTS space_audit_log_action
    ON public.space_audit_log (space_id, action, id DESC);

CREATE INDEX IF NOT EXISTS space_audit_log_actor
    ON public.space_audit_log (space_id, actor_id, id DESC);

CREATE INDEX IF NOT EXISTS space_audit_log_channel
    ON public.space_audit_log (space_id, channel_id, id DESC)
    WHERE channel_id IS NOT NULL;
