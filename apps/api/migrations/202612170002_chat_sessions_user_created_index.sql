-- no-transaction
-- Support per-account rate-limit checks in `POST /api/chat/session`
-- (`WHERE user_id = $1 AND created_at > now() - interval '1 minute'`).
CREATE INDEX CONCURRENTLY IF NOT EXISTS chat_sessions_user_created
    ON public.chat_sessions (user_id, created_at)
    WHERE user_id IS NOT NULL;
