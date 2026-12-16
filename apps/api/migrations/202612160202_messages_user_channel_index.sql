-- no-transaction
-- Look up an account's messages within a specific channel (thread
-- participation and unread thread checks) without scanning other channels.
CREATE INDEX CONCURRENTLY IF NOT EXISTS messages_user_channel
    ON public.messages (user_id, channel_id)
    WHERE user_id IS NOT NULL;
