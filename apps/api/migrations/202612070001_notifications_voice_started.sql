-- no-transaction
-- A DM call checks for a voice.started notification in the last few seconds
-- through this small index instead of scanning every notification.
-- CONCURRENTLY keeps notifications writable while it builds; it must be the
-- only statement in a migration that runs outside a transaction.
CREATE INDEX CONCURRENTLY IF NOT EXISTS notifications_voice_started
    ON notifications (channel_id, created_at)
    WHERE kind = 'voice.started';
