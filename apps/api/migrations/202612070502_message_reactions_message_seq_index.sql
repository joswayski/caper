-- no-transaction
-- Speed up unread reaction activity lookups by message and reaction sequence.
CREATE INDEX CONCURRENTLY IF NOT EXISTS message_reactions_message_seq_idx
    ON public.message_reactions (message_id, seq)
    WHERE deleted_at IS NULL;
