-- One row per continuous stay in a channel's voice call: how often and how
-- long people talk. Joins and leaves are written as they happen; a periodic
-- reconciler closes rows whose call ended without a leave (process exits).
CREATE TABLE voice_sessions (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- The media participant ID, unique to one join.
    participant_id uuid NOT NULL UNIQUE,
    channel_id bigint NOT NULL REFERENCES channels (id),
    user_id bigint NOT NULL REFERENCES users (id),
    joined_at timestamptz NOT NULL,
    left_at timestamptz,
    CHECK (left_at IS NULL OR left_at >= joined_at)
);
CREATE INDEX voice_sessions_open ON voice_sessions (joined_at) WHERE left_at IS NULL;
CREATE INDEX voice_sessions_left ON voice_sessions (left_at) WHERE left_at IS NOT NULL;
