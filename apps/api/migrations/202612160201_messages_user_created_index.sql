-- no-transaction
-- Look up an account's messages by recency (and its authored messages for
-- inbox reactions) directly without fanning out through chat_sessions.
CREATE INDEX CONCURRENTLY IF NOT EXISTS messages_user_created
    ON public.messages (user_id, created_at)
    WHERE user_id IS NOT NULL;
