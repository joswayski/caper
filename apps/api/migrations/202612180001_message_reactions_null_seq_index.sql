-- no-transaction
-- Support the legacy `seq IS NULL` unread reaction lookup in `push/inbox.sql`
-- without scanning every lifetime message an account ever authored.
CREATE INDEX CONCURRENTLY IF NOT EXISTS message_reactions_null_seq
    ON public.message_reactions (message_id)
    WHERE seq IS NULL AND deleted_at IS NULL;
