-- Group DMs: an account-level conversation for up to ten people, outside any
-- space. Like one-to-one DMs they are private channels without a space; the
-- members are listed here instead of as a canonical pair. Leaving or being
-- removed sets deleted_at, and joining again adds a new row.
CREATE TABLE direct_groups (
    channel_id bigint PRIMARY KEY REFERENCES channels (id),
    created_by bigint NOT NULL REFERENCES users (id),
    -- Removes members. Passes to the longest-standing member when they leave.
    owner_id bigint NOT NULL REFERENCES users (id),
    -- NULL shows the members' names.
    name text CHECK (name IS NULL OR char_length(name) BETWEEN 1 AND 80),
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX direct_groups_created_by ON direct_groups (created_by, created_at);

CREATE TABLE direct_group_members (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    channel_id bigint NOT NULL REFERENCES direct_groups (channel_id),
    user_id bigint NOT NULL REFERENCES users (id),
    added_by bigint REFERENCES users (id),
    created_at timestamptz NOT NULL DEFAULT now(),
    deleted_at timestamptz,
    -- Who removed them; NULL when they left themselves.
    removed_by bigint REFERENCES users (id)
);
CREATE UNIQUE INDEX direct_group_members_active
    ON direct_group_members (channel_id, user_id) WHERE deleted_at IS NULL;
CREATE INDEX direct_group_members_user
    ON direct_group_members (user_id, channel_id) WHERE deleted_at IS NULL;

-- Group members keep read positions in the same table as the pair.
ALTER TABLE direct_reads DROP CONSTRAINT direct_reads_channel_id_fkey;
ALTER TABLE direct_reads ADD CONSTRAINT direct_reads_channel_id_fkey
    FOREIGN KEY (channel_id) REFERENCES channels (id);

-- Whether `account` is a current member of the group DM `channel`.
CREATE FUNCTION direct_group_member(channel bigint, account bigint) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (SELECT 1 FROM public.direct_group_members m
                   JOIN public.users u ON u.id = m.user_id AND u.deleted_at IS NULL
                   WHERE m.channel_id = channel AND m.user_id = account AND m.deleted_at IS NULL)
$$;

-- What `viewer` sees a group called: its name, else the other members' names
-- in the order they joined.
CREATE FUNCTION direct_group_title(channel bigint, viewer bigint) RETURNS text
LANGUAGE sql STABLE AS $$
    SELECT COALESCE(g.name,
        (SELECT string_agg(u.display_name, ', ' ORDER BY m.id) FROM public.direct_group_members m
         JOIN public.users u ON u.id = m.user_id AND u.deleted_at IS NULL
         WHERE m.channel_id = g.channel_id AND m.deleted_at IS NULL AND m.user_id IS DISTINCT FROM viewer),
        'Empty group')
    FROM public.direct_groups g WHERE g.channel_id = channel
$$;
