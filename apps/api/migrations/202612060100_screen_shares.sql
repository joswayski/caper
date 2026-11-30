-- Screen shares in channel calls and who watched them: how much people share
-- and watch. Written like voice_sessions: starts and ends as they happen, and
-- a periodic reconciler closes rows a lost write or exited process left open.
-- No foreign key between the two, since their writes may land in any order.
CREATE TABLE screen_shares (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    share_id uuid NOT NULL UNIQUE,
    -- The sharer's media participant (voice_sessions.participant_id).
    participant_id uuid NOT NULL,
    channel_id bigint NOT NULL REFERENCES channels (id),
    user_id bigint NOT NULL REFERENCES users (id),
    -- Whether the share carried the computer's sound.
    audio boolean NOT NULL,
    started_at timestamptz NOT NULL,
    ended_at timestamptz,
    CHECK (ended_at IS NULL OR ended_at >= started_at)
);
CREATE INDEX screen_shares_open ON screen_shares (started_at) WHERE ended_at IS NULL;

-- One row per person opening a share to watch it, until they stop or it ends.
CREATE TABLE screen_share_views (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    view_id uuid NOT NULL UNIQUE,
    share_id uuid NOT NULL,
    channel_id bigint NOT NULL REFERENCES channels (id),
    user_id bigint NOT NULL REFERENCES users (id),
    started_at timestamptz NOT NULL,
    ended_at timestamptz,
    CHECK (ended_at IS NULL OR ended_at >= started_at)
);
CREATE INDEX screen_share_views_open ON screen_share_views (started_at) WHERE ended_at IS NULL;
CREATE INDEX screen_share_views_share ON screen_share_views (share_id);
