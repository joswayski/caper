-- Space permissions: one bit per capability (docs/media.md, "Space
-- permissions"). The owner holds every bit below 2^53 (9007199254740991);
-- other members hold the @everyone defaults (33555391: view, send, attach,
-- react, @everyone, pin, connect, speak, stream, create expressions). Other
-- accounts hold nothing. Postgres does not inline these functions (their
-- bodies hold subqueries), so a query calls them once per row.
CREATE FUNCTION space_permissions(space bigint, account bigint) RETURNS bigint
LANGUAGE sql STABLE AS $$
    SELECT CASE
        WHEN EXISTS (SELECT 1 FROM public.spaces s WHERE s.id = space AND s.owner_id = account)
            THEN 9007199254740991
        WHEN NOT EXISTS (SELECT 1 FROM public.space_members m
                         WHERE m.space_id = space AND m.user_id = account AND m.deleted_at IS NULL) THEN 0
        ELSE 33555391
    END
$$;

-- A private channel shows only to its grants and to Administrators (65536);
-- without View channel (1) an account holds nothing in the channel.
CREATE FUNCTION channel_permissions(channel bigint, account bigint) RETURNS bigint
LANGUAGE sql STABLE AS $$
    SELECT COALESCE((
        SELECT CASE
            WHEN p.bits & 1 = 0 THEN 0
            WHEN NOT c.private OR p.bits & 65536 <> 0 OR EXISTS (
                SELECT 1 FROM public.channel_members cm
                WHERE cm.channel_id = c.id AND cm.user_id = account AND cm.deleted_at IS NULL) THEN p.bits
            ELSE 0
        END
        FROM public.channels c
        CROSS JOIN LATERAL (SELECT public.space_permissions(c.space_id, account) AS bits) p
        WHERE c.id = channel), 0)
$$;

CREATE FUNCTION can_view_channel(channel bigint, account bigint) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT public.channel_permissions(channel, account) & 1 <> 0
$$;

-- Voice notifications reach whoever can view the channel.
CREATE OR REPLACE FUNCTION voice_notification_allowed(recipient bigint, actor bigint, channel bigint)
RETURNS boolean LANGUAGE sql STABLE SET search_path = public AS $$
    SELECT EXISTS (
        SELECT 1 FROM channels c JOIN spaces s ON s.id=c.space_id
        JOIN space_members sm ON sm.space_id=s.id AND sm.user_id=recipient AND sm.deleted_at IS NULL
        JOIN users u ON u.id=recipient AND u.deleted_at IS NULL
        JOIN users a ON a.id=actor AND a.deleted_at IS NULL
        LEFT JOIN notification_settings ns ON ns.user_id=recipient
        LEFT JOIN notification_overrides so ON so.user_id=recipient AND so.space_id=s.id
        LEFT JOIN notification_overrides co ON co.user_id=recipient AND co.channel_id=c.id
        WHERE c.id=channel AND c.deleted_at IS NULL AND s.deleted_at IS NULL AND NOT s.demo
          AND recipient<>actor
          AND can_view_channel(c.id, recipient)
          AND NOT EXISTS (SELECT 1 FROM user_blocks b WHERE b.deleted_at IS NULL
              AND ((b.blocker_id=recipient AND b.blocked_id=actor) OR (b.blocker_id=actor AND b.blocked_id=recipient)))
          AND COALESCE(ns.default_level,'all')<>'nothing'
          AND NOT COALESCE(ns.paused_until>now(),false)
          AND NOT COALESCE(so.muted_until>now(),false)
          AND NOT COALESCE(co.muted_until>now(),false)
          AND COALESCE(co.level,so.level,ns.default_level,'all')<>'nothing'
          AND COALESCE(so.voice_started,ns.voice_started,true)
    ) OR EXISTS (
        SELECT 1 FROM channels c
        JOIN users a ON a.id=actor AND a.deleted_at IS NULL
        LEFT JOIN notification_settings ns ON ns.user_id=recipient
        LEFT JOIN notification_overrides co ON co.user_id=recipient AND co.channel_id=c.id
        WHERE c.id=channel AND c.space_id IS NULL AND c.deleted_at IS NULL AND recipient<>actor
          AND direct_call_member(c.id, recipient) AND direct_call_member(c.id, actor)
          AND NOT EXISTS (SELECT 1 FROM user_blocks b WHERE b.deleted_at IS NULL
              AND ((b.blocker_id=recipient AND b.blocked_id=actor) OR (b.blocker_id=actor AND b.blocked_id=recipient)))
          AND COALESCE(ns.default_level,'all')<>'nothing'
          AND NOT COALESCE(ns.paused_until>now(),false)
          AND NOT COALESCE(co.muted_until>now(),false)
          AND COALESCE(co.level,'all')<>'nothing'
    );
$$;
