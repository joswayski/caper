-- no-transaction
-- Resolve search from:/mentions: display-name filters via index instead of
-- scanning public.users.
CREATE INDEX CONCURRENTLY IF NOT EXISTS users_lower_display_name
    ON public.users (lower(display_name))
    WHERE deleted_at IS NULL AND display_name IS NOT NULL;
