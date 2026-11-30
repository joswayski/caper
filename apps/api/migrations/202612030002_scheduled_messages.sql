-- The IANA time zone an account's devices report, such as "America/New_York".
-- NULL until a device reports one. Shown to the people scheduling a message
-- for this account, so they can pick a time that suits them.
ALTER TABLE users ADD COLUMN time_zone text;

-- Messages written now and sent later. The API's scheduler claims a due row
-- (FOR UPDATE SKIP LOCKED) and sends it through the normal send path in the
-- same transaction that marks it sent, with its own client message ID, so a
-- crash can neither lose it nor send it twice. Rows are kept: sending,
-- failing and cancelling only change the status.
CREATE TABLE scheduled_messages (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    external_id text NOT NULL UNIQUE,
    user_id bigint NOT NULL REFERENCES users (id),
    -- The chat session it was scheduled from writes the message.
    session_id bigint NOT NULL REFERENCES chat_sessions (id),
    channel_id bigint NOT NULL REFERENCES channels (id),
    client_message_id uuid NOT NULL UNIQUE,
    text text NOT NULL,
    attachment_ids text[] NOT NULL DEFAULT '{}',
    spoiler_ids text[] NOT NULL DEFAULT '{}',
    suppress_embeds boolean NOT NULL DEFAULT false,
    send_at timestamptz NOT NULL,
    -- The zone the time was picked in: the author's or a recipient's.
    time_zone text NOT NULL,
    status text NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'sent', 'failed', 'canceled')),
    -- A send the server could not finish yet (busy or rate limited) waits
    -- until then; NULL sends at send_at.
    retry_at timestamptz,
    attempts smallint NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    -- Why a failed one was not sent, as shown to its author.
    failure text,
    message_id bigint REFERENCES messages (id),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX scheduled_messages_due ON scheduled_messages (COALESCE(retry_at, send_at))
    WHERE status = 'pending';
CREATE INDEX scheduled_messages_author ON scheduled_messages (user_id, send_at)
    WHERE status IN ('pending', 'failed');
