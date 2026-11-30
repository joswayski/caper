-- A DM call's record is a message with a `call` object; finding the one still
-- open when a call ends stays cheap however long the conversation is.
CREATE INDEX messages_open_calls ON messages (channel_id)
    WHERE payload ? 'call' AND (payload->'call'->>'endedAt') IS NULL;
