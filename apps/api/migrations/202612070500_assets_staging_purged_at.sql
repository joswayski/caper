-- Track when an uploaded asset's temporary staging objects have been removed
-- so PurgeSweep does not rescan and issue R2 DELETEs for every historical asset.
ALTER TABLE public.assets
    ADD COLUMN IF NOT EXISTS staging_purged_at timestamptz;
