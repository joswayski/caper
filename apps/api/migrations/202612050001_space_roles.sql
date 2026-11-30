-- Space roles, channel permission overwrites and the space audit log
-- (docs/media.md, "Space permissions"). Additive: removals set deleted_at, and
-- spaces without an @everyone row (such as ones created by an older API during
-- a rollout) resolve with the @everyone default.

CREATE TABLE space_roles (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- The @everyone role shares its space's external id, as in Discord.
    external_id text NOT NULL,
    space_id bigint NOT NULL REFERENCES spaces (id),
    name text NOT NULL,
    color integer CHECK (color IS NULL OR color BETWEEN 0 AND 16777215),
    -- @everyone is 0; higher outranks lower.
    position integer NOT NULL CHECK (position >= 0),
    permissions bigint NOT NULL DEFAULT 0,
    everyone boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT now(),
    deleted_at timestamptz,
    CHECK (everyone = (position = 0))
);
CREATE UNIQUE INDEX space_roles_external ON space_roles (external_id) WHERE NOT everyone;
CREATE UNIQUE INDEX space_roles_one_everyone ON space_roles (space_id) WHERE everyone AND deleted_at IS NULL;
CREATE INDEX space_roles_space ON space_roles (space_id, position) WHERE deleted_at IS NULL;

CREATE TABLE space_member_roles (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    space_id bigint NOT NULL REFERENCES spaces (id),
    user_id bigint NOT NULL REFERENCES users (id),
    role_id bigint NOT NULL REFERENCES space_roles (id),
    granted_by bigint REFERENCES users (id),
    created_at timestamptz NOT NULL DEFAULT now(),
    deleted_at timestamptz
);
CREATE UNIQUE INDEX space_member_roles_live ON space_member_roles (space_id, user_id, role_id) WHERE deleted_at IS NULL;
CREATE INDEX space_member_roles_role ON space_member_roles (role_id) WHERE deleted_at IS NULL;

CREATE TABLE channel_overwrites (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    channel_id bigint NOT NULL REFERENCES channels (id),
    role_id bigint REFERENCES space_roles (id),
    user_id bigint REFERENCES users (id),
    allow bigint NOT NULL DEFAULT 0,
    deny bigint NOT NULL DEFAULT 0,
    updated_at timestamptz NOT NULL DEFAULT now(),
    deleted_at timestamptz,
    CHECK ((role_id IS NULL) <> (user_id IS NULL)),
    CHECK (allow & deny = 0)
);
CREATE UNIQUE INDEX channel_overwrites_role ON channel_overwrites (channel_id, role_id)
    WHERE role_id IS NOT NULL AND deleted_at IS NULL;
CREATE UNIQUE INDEX channel_overwrites_member ON channel_overwrites (channel_id, user_id)
    WHERE user_id IS NOT NULL AND deleted_at IS NULL;

-- Kept forever, like the rest of a space's history.
CREATE TABLE space_audit_log (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    space_id bigint NOT NULL REFERENCES spaces (id),
    actor_id bigint NOT NULL REFERENCES users (id),
    action text NOT NULL,
    target_id text,
    target_name text,
    changes jsonb NOT NULL DEFAULT '[]',
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX space_audit_log_space ON space_audit_log (space_id, id DESC);

INSERT INTO space_roles (external_id, space_id, name, position, permissions, everyone)
SELECT external_id, id, '@everyone', 0, 33555391, true FROM spaces WHERE NOT demo;

-- A member's rank: their highest role's position; the owner outranks everyone.
CREATE FUNCTION space_rank(space bigint, account bigint) RETURNS integer
LANGUAGE sql STABLE AS $$
    SELECT CASE
        WHEN EXISTS (SELECT 1 FROM public.spaces s WHERE s.id = space AND s.owner_id = account)
            THEN 2147483647
        ELSE COALESCE((
            SELECT max(r.position) FROM public.space_member_roles mr
            JOIN public.space_roles r ON r.id = mr.role_id AND r.deleted_at IS NULL
            WHERE mr.space_id = space AND mr.user_id = account AND mr.deleted_at IS NULL), 0)
    END
$$;

-- The owner holds every bit below 2^53; other members hold @everyone's bits
-- ORed with their roles' bits, and Administrator (65536) means every bit.
CREATE OR REPLACE FUNCTION space_permissions(space bigint, account bigint) RETURNS bigint
LANGUAGE sql STABLE AS $$
    SELECT CASE
        WHEN EXISTS (SELECT 1 FROM public.spaces s WHERE s.id = space AND s.owner_id = account)
            THEN 9007199254740991
        WHEN NOT EXISTS (SELECT 1 FROM public.space_members m
                         WHERE m.space_id = space AND m.user_id = account AND m.deleted_at IS NULL) THEN 0
        ELSE (SELECT CASE WHEN b.bits & 65536 <> 0 THEN 9007199254740991 ELSE b.bits END
              FROM (SELECT COALESCE((SELECT r.permissions FROM public.space_roles r
                                      WHERE r.space_id = space AND r.everyone AND r.deleted_at IS NULL), 33555391)
                         | COALESCE((SELECT bit_or(r.permissions) FROM public.space_member_roles mr
                                      JOIN public.space_roles r ON r.id = mr.role_id AND r.deleted_at IS NULL
                                      WHERE mr.space_id = space AND mr.user_id = account
                                        AND mr.deleted_at IS NULL), 0) AS bits) b)
    END
$$;

-- Discord's channel resolution: @everyone's overwrite (a private channel adds a
-- View channel deny), then the union of the member's role overwrites, then the
-- member's own overwrite (a private-channel grant adds a View channel allow).
-- Administrators skip overwrites. Without View channel nothing is held, and
-- without Send messages neither Attach files (4) nor Mention everyone (16).
CREATE OR REPLACE FUNCTION channel_permissions(channel bigint, account bigint) RETURNS bigint
LANGUAGE sql STABLE AS $$
    SELECT COALESCE((
        SELECT CASE
            WHEN p.bits & 65536 <> 0 THEN p.bits
            WHEN p.bits = 0 THEN 0
            ELSE (SELECT CASE
                    WHEN f.bits & 1 = 0 THEN 0
                    WHEN f.bits & 2 = 0 THEN f.bits & ~20::bigint
                    ELSE f.bits
                  END
                  FROM (SELECT (((((p.bits & ~(e.deny | CASE WHEN c.private THEN 1 ELSE 0 END)) | e.allow)
                                 & ~ro.deny) | ro.allow) & ~mo.deny) | mo.allow
                               | CASE WHEN c.private AND EXISTS (
                                     SELECT 1 FROM public.channel_members cm
                                     WHERE cm.channel_id = c.id AND cm.user_id = account AND cm.deleted_at IS NULL)
                                 THEN 1 ELSE 0 END AS bits
                        FROM (SELECT COALESCE(max(o.allow), 0) AS allow, COALESCE(max(o.deny), 0) AS deny
                              FROM public.channel_overwrites o
                              JOIN public.space_roles r ON r.id = o.role_id AND r.everyone AND r.deleted_at IS NULL
                              WHERE o.channel_id = c.id AND o.deleted_at IS NULL) e,
                             (SELECT COALESCE(bit_or(o.allow), 0) AS allow, COALESCE(bit_or(o.deny), 0) AS deny
                              FROM public.channel_overwrites o
                              JOIN public.space_member_roles mr ON mr.role_id = o.role_id
                                  AND mr.user_id = account AND mr.deleted_at IS NULL
                              JOIN public.space_roles r ON r.id = o.role_id AND NOT r.everyone AND r.deleted_at IS NULL
                              WHERE o.channel_id = c.id AND o.deleted_at IS NULL) ro,
                             (SELECT COALESCE(max(o.allow), 0) AS allow, COALESCE(max(o.deny), 0) AS deny
                              FROM public.channel_overwrites o
                              WHERE o.channel_id = c.id AND o.user_id = account AND o.deleted_at IS NULL) mo) f)
        END
        FROM public.channels c
        CROSS JOIN LATERAL (SELECT public.space_permissions(c.space_id, account) AS bits) p
        WHERE c.id = channel), 0)
$$;
