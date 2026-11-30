-- no-transaction
-- Find one account's chat sessions (its newest, its authored messages)
-- without walking every session. CONCURRENTLY keeps sign-ins writable while
-- it builds; it must be the only statement in a migration that runs outside a
-- transaction.
CREATE INDEX CONCURRENTLY IF NOT EXISTS chat_sessions_user ON chat_sessions
    (user_id, id)
    WHERE user_id IS NOT NULL;
