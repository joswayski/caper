-- no-transaction
-- Covering index for an account's messages per channel, letting inbox `mine`,
-- `my_threads`, and `thread_reads::list` stay index-only without heap fetches.
CREATE INDEX CONCURRENTLY IF NOT EXISTS messages_user_channel_threads
    ON public.messages (user_id, channel_id)
    INCLUDE (id, thread_root_id, deleted_at)
    WHERE user_id IS NOT NULL;
