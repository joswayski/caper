-- no-transaction
-- Support O(1) index-only thread participation lookups in inbox, thread reads,
-- and notification expansion (`WHERE thread_root_id = $1 AND user_id = $2`).
CREATE INDEX CONCURRENTLY IF NOT EXISTS messages_thread_user
    ON public.messages (thread_root_id, user_id)
    WHERE thread_root_id IS NOT NULL AND user_id IS NOT NULL;
