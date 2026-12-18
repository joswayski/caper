-- no-transaction
-- Support outbox pruning (`WHERE published_at IS NOT NULL AND published_at < ... ORDER BY published_at ASC`)
-- without scanning the full channel_events table.
CREATE INDEX CONCURRENTLY IF NOT EXISTS channel_events_published_at
    ON public.channel_events (published_at)
    WHERE published_at IS NOT NULL;
