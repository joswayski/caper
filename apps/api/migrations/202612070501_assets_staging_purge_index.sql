-- no-transaction
-- Index uploaded assets whose temporary staging objects still need cleanup.
CREATE INDEX CONCURRENTLY IF NOT EXISTS assets_staging_purge_idx
    ON public.assets (id)
    WHERE uploaded_at IS NOT NULL AND staging_purged_at IS NULL;
