-- no-transaction
-- Index deleted unattached assets whose post-expiry object sweep is still pending.
CREATE INDEX CONCURRENTLY IF NOT EXISTS assets_purgeable_unattached_idx
    ON public.assets (id)
    WHERE deleted_at IS NOT NULL AND message_id IS NULL AND staging_purged_at IS NULL;
