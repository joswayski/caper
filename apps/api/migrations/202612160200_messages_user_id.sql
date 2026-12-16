-- Store the authoring account directly on each message instead of joining
-- through chat_sessions on every lookup. Nullable for retired guest demo
-- posts and future non-user authors (such as webhooks or standalone agents).
ALTER TABLE public.messages
    ADD COLUMN user_id bigint REFERENCES public.users (id);

UPDATE public.messages m
SET user_id = s.user_id
FROM public.chat_sessions s
WHERE s.id = m.session_id
  AND s.user_id IS NOT NULL
  AND m.user_id IS NULL;
