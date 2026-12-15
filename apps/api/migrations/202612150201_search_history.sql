-- Recent per-account search queries for instant recall across web and native clients.
-- Soft-deleted via deleted_at rather than hard-deleted.

CREATE TABLE IF NOT EXISTS public.search_history (
  id BIGSERIAL PRIMARY KEY,
  user_id BIGINT NOT NULL REFERENCES public.users(id),
  space_id BIGINT REFERENCES public.spaces(id),
  scope TEXT NOT NULL CHECK (scope IN ('space', 'all', 'direct')),
  query_text TEXT NOT NULL DEFAULT '',
  filters JSONB NOT NULL DEFAULT '{}'::jsonb,
  sort TEXT NOT NULL DEFAULT 'relevant',
  last_used_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  deleted_at TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS search_history_user_recent_idx
  ON public.search_history (user_id, last_used_at DESC, id DESC)
  WHERE deleted_at IS NULL;

CREATE INDEX IF NOT EXISTS search_history_user_space_recent_idx
  ON public.search_history (user_id, space_id, last_used_at DESC, id DESC)
  WHERE deleted_at IS NULL;
