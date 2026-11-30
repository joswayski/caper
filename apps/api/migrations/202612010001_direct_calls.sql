-- Calls in DMs: a conversation's voice room. Accepted one-to-one DMs without
-- a block either way, and current group DM members, may call; personal notes,
-- pending message requests and visiting feedback staff may not.
CREATE FUNCTION direct_call_member(channel bigint, account bigint) RETURNS boolean
LANGUAGE sql STABLE SET search_path = public AS $$
    SELECT EXISTS (
        SELECT 1 FROM direct_conversations d
        JOIN users lo ON lo.id = d.low_user_id AND lo.deleted_at IS NULL
        JOIN users hi ON hi.id = d.high_user_id AND hi.deleted_at IS NULL
        WHERE d.channel_id = channel AND d.accepted_at IS NOT NULL
          AND d.low_user_id <> d.high_user_id AND account IN (d.low_user_id, d.high_user_id)
          AND NOT EXISTS (SELECT 1 FROM user_blocks b WHERE b.deleted_at IS NULL
              AND ((b.blocker_id = d.low_user_id AND b.blocked_id = d.high_user_id)
                OR (b.blocker_id = d.high_user_id AND b.blocked_id = d.low_user_id))))
        OR public.direct_group_member(channel, account)
$$;

-- A call starting in a DM rings its other members as `voice.started` without
-- a space. Older clients already ignore a voice notification without one.
ALTER TABLE notifications DROP CONSTRAINT notifications_source;
ALTER TABLE notifications ADD CONSTRAINT notifications_source CHECK (
    (message_id IS NOT NULL AND channel_id IS NOT NULL
        AND kind NOT IN ('space.invitation', 'channel.invitation', 'direct.request', 'voice.started'))
    OR (message_id IS NULL AND actor_id IS NOT NULL
        AND ((kind IN ('direct.request', 'voice.started') AND space_id IS NULL AND channel_id IS NOT NULL)
            OR (space_id IS NOT NULL
                AND ((kind = 'space.invitation' AND channel_id IS NULL)
                    OR (kind IN ('channel.invitation', 'voice.started') AND channel_id IS NOT NULL)))))
);

-- Space voice is unchanged. A DM call follows the DM's own settings: blocks,
-- pauses, Nothing and DM mutes silence it; the space-voice toggle does not.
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
          AND (NOT c.private OR s.owner_id=recipient OR EXISTS (
              SELECT 1 FROM channel_members cm WHERE cm.channel_id=c.id AND cm.user_id=recipient AND cm.deleted_at IS NULL))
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
