-- no-transaction
-- Senders check for the author's earlier pending message in the same
-- conversation, by scheduled time, so concurrent senders and retries keep
-- their order.
CREATE INDEX CONCURRENTLY IF NOT EXISTS scheduled_messages_author_channel_due_idx
    ON public.scheduled_messages (user_id, channel_id, send_at, id)
    WHERE status = 'pending';
