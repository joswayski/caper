-- The status a person picks in the account menu. "online" follows activity
-- (online or idle), "idle" always shows idle, and "invisible" shows everyone
-- else offline. Do Not Disturb stays `paused_until`.
ALTER TABLE notification_settings ADD COLUMN presence text NOT NULL DEFAULT 'online'
    CHECK (presence IN ('online', 'idle', 'invisible'));
