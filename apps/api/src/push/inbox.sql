-- section: visible
SELECT * FROM (
WITH my_spaces AS MATERIALIZED (
    SELECT s.id AS space_id, public.space_permissions(s.id, $1) AS space_bits
    FROM public.space_members sm
    JOIN public.spaces s ON s.id = sm.space_id
    WHERE sm.user_id = $1 AND sm.deleted_at IS NULL AND s.deleted_at IS NULL AND NOT s.demo
), space_channels AS MATERIALIZED (
    SELECT c.id, c.space_id, c.last_seq, c.private, ms.space_bits
    FROM my_spaces ms
    JOIN public.channels c ON c.space_id = ms.space_id AND c.deleted_at IS NULL
), my_non_everyone_roles AS (
    SELECT mr.role_id
    FROM public.space_member_roles mr
    JOIN my_spaces ms ON ms.space_id = mr.space_id
    JOIN public.space_roles r ON r.id = mr.role_id AND NOT r.everyone AND r.deleted_at IS NULL
    WHERE mr.user_id = $1 AND mr.deleted_at IS NULL
), everyone_ow AS (
    SELECT o.channel_id, COALESCE(max(o.allow), 0::bigint) AS allow, COALESCE(max(o.deny), 0::bigint) AS deny
    FROM public.channel_overwrites o
    JOIN space_channels sc ON sc.id = o.channel_id
    JOIN public.space_roles r ON r.id = o.role_id AND r.everyone AND r.deleted_at IS NULL
    WHERE o.deleted_at IS NULL
    GROUP BY o.channel_id
), role_ow AS (
    SELECT o.channel_id, COALESCE(bit_or(o.allow), 0::bigint) AS allow, COALESCE(bit_or(o.deny), 0::bigint) AS deny
    FROM public.channel_overwrites o
    JOIN space_channels sc ON sc.id = o.channel_id
    JOIN my_non_everyone_roles mr ON mr.role_id = o.role_id
    WHERE o.deleted_at IS NULL
    GROUP BY o.channel_id
), member_ow AS (
    SELECT o.channel_id, COALESCE(max(o.allow), 0::bigint) AS allow, COALESCE(max(o.deny), 0::bigint) AS deny
    FROM public.channel_overwrites o
    JOIN space_channels sc ON sc.id = o.channel_id
    WHERE o.user_id = $1 AND o.deleted_at IS NULL
    GROUP BY o.channel_id
), private_grants AS (
    SELECT DISTINCT cm.channel_id
    FROM public.channel_members cm
    JOIN space_channels sc ON sc.id = cm.channel_id AND sc.private
    WHERE cm.user_id = $1 AND cm.deleted_at IS NULL
)
SELECT sc.id, sc.space_id, sc.last_seq, COALESCE(cr.seq, 0) AS read_seq,
    EXISTS(SELECT 1 FROM public.channel_joins j
        WHERE j.channel_id = sc.id AND j.user_id = $1 AND j.deleted_at IS NULL) AS joined,
    (COALESCE(co.muted_until > now(), false) OR COALESCE(so.muted_until > now(), false)) AS muted
FROM space_channels sc
LEFT JOIN everyone_ow e ON e.channel_id = sc.id
LEFT JOIN role_ow ro ON ro.channel_id = sc.id
LEFT JOIN member_ow mo ON mo.channel_id = sc.id
LEFT JOIN private_grants pg ON pg.channel_id = sc.id
LEFT JOIN public.channel_reads cr ON cr.channel_id = sc.id AND cr.user_id = $1
LEFT JOIN public.notification_overrides co ON co.channel_id = sc.id AND co.user_id = $1
LEFT JOIN public.notification_overrides so ON so.space_id = sc.space_id AND so.user_id = $1
WHERE (sc.space_bits & 65536::bigint) <> 0
   OR ((((((sc.space_bits & ~(COALESCE(e.deny, 0::bigint) | CASE WHEN sc.private THEN 1::bigint ELSE 0::bigint END))
           | COALESCE(e.allow, 0::bigint))
          & ~COALESCE(ro.deny, 0::bigint))
         | COALESCE(ro.allow, 0::bigint))
        & ~COALESCE(mo.deny, 0::bigint))
       | COALESCE(mo.allow, 0::bigint)
       | CASE WHEN pg.channel_id IS NOT NULL THEN 1::bigint ELSE 0::bigint END) & 1::bigint <> 0
UNION ALL
SELECT c.id, NULL::bigint AS space_id, c.last_seq, COALESCE(dr.seq, 0) AS read_seq,
    true AS joined,
    COALESCE(co.muted_until > now(), false) AS muted
FROM public.direct_conversations d
JOIN public.channels c ON c.id = d.channel_id AND c.deleted_at IS NULL AND c.space_id IS NULL
JOIN public.users peer ON peer.id = CASE WHEN d.low_user_id = $1 THEN d.high_user_id ELSE d.low_user_id END
LEFT JOIN public.direct_reads dr ON dr.channel_id = c.id AND dr.user_id = $1
LEFT JOIN public.notification_overrides co ON co.channel_id = c.id AND co.user_id = $1
WHERE $1 IN (d.low_user_id, d.high_user_id)
  AND d.accepted_at IS NOT NULL AND peer.deleted_at IS NULL
  AND NOT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.deleted_at IS NULL
      AND ((b.blocker_id = $1 AND b.blocked_id = peer.id) OR (b.blocker_id = peer.id AND b.blocked_id = $1)))
UNION ALL
SELECT c.id, NULL::bigint AS space_id, c.last_seq, COALESCE(dr.seq, 0) AS read_seq,
    true AS joined,
    COALESCE(co.muted_until > now(), false) AS muted
FROM public.direct_group_members g
JOIN public.channels c ON c.id = g.channel_id AND c.deleted_at IS NULL AND c.space_id IS NULL
LEFT JOIN public.direct_reads dr ON dr.channel_id = c.id AND dr.user_id = $1
LEFT JOIN public.notification_overrides co ON co.channel_id = c.id AND co.user_id = $1
WHERE g.user_id = $1 AND g.deleted_at IS NULL AND public.direct_group_member(c.id, $1)
) visible_channels

-- section: visible_dms
SELECT c.id, c.space_id, c.last_seq, COALESCE(dr.seq, 0) AS read_seq,
    true AS joined,
    COALESCE(co.muted_until>now(),false) AS muted
FROM public.channels c
LEFT JOIN public.direct_reads dr ON dr.channel_id=c.id AND dr.user_id=$1
LEFT JOIN public.notification_overrides co ON co.channel_id=c.id AND co.user_id=$1
WHERE c.deleted_at IS NULL AND c.space_id IS NULL
  AND c.id IN (
    SELECT d.channel_id FROM public.direct_conversations d WHERE $1 IN(d.low_user_id,d.high_user_id)
    UNION ALL
    SELECT g.channel_id FROM public.direct_group_members g WHERE g.user_id=$1 AND g.deleted_at IS NULL)
  AND (
    EXISTS(SELECT 1 FROM public.direct_conversations d
        JOIN public.users peer ON peer.id=CASE WHEN d.low_user_id=$1 THEN d.high_user_id ELSE d.low_user_id END
        WHERE d.channel_id=c.id AND $1 IN(d.low_user_id,d.high_user_id)
            AND d.accepted_at IS NOT NULL AND peer.deleted_at IS NULL
            AND NOT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.deleted_at IS NULL
                AND ((b.blocker_id=$1 AND b.blocked_id=peer.id) OR (b.blocker_id=peer.id AND b.blocked_id=$1))))
    OR public.direct_group_member(c.id,$1))

-- section: my_threads
SELECT DISTINCT p.channel_id, COALESCE(p.thread_root_id, p.id) AS root_id
FROM public.messages p
WHERE p.user_id=$1 AND p.channel_id IN (SELECT id FROM visible WHERE joined)
UNION
SELECT root.channel_id, ts.thread_root_id AS root_id
FROM public.thread_subscriptions ts
JOIN public.messages root ON root.id=ts.thread_root_id
WHERE ts.user_id=$1 AND ts.state='following' AND root.channel_id IN (SELECT id FROM visible WHERE joined)

-- section: me
SELECT external_id FROM public.users WHERE id=$1

-- section: my_roles
SELECT smr.space_id, sr.external_id
FROM public.space_member_roles smr
JOIN public.space_roles sr ON sr.id=smr.role_id
WHERE smr.user_id=$1 AND smr.deleted_at IS NULL AND sr.deleted_at IS NULL

-- section: message_activity
SELECT 'm:' || m.id AS id,
    CASE WHEN mention.mentioned THEN 'mention' WHEN m.thread_root_id IS NOT NULL THEN 'reply' ELSE 'message' END AS kind,
    m.created_at, m.user_id AS actor_id, m.id AS message_id, v.id AS channel_id, v.space_id,
    NULL::text AS emoji,
    (m.thread_root_id IS NULL OR m.channel_seq>COALESCE(tr.seq,0))
        AND (m.channel_seq>v.read_seq OR (m.thread_root_id IS NOT NULL AND participation.mine)) AS unread
FROM visible v
{messages}
JOIN public.users u ON u.id=m.user_id AND u.deleted_at IS NULL
LEFT JOIN me ON true
LEFT JOIN public.thread_reads tr ON tr.thread_root_id=m.thread_root_id AND tr.user_id=$1
LEFT JOIN public.thread_subscriptions ts ON ts.thread_root_id=m.thread_root_id AND ts.user_id=$1
CROSS JOIN LATERAL (SELECT COALESCE(m.forward_source_id IS NULL AND (
    (m.payload->'content'->'mentions' IS NOT NULL AND (
        m.payload->'content'->'mentions' @> jsonb_build_array(jsonb_build_object('type','user','id',me.external_id))
        OR (v.space_id IS NOT NULL AND EXISTS(
            SELECT 1 FROM my_roles mr
            WHERE mr.space_id=v.space_id
              AND m.payload->'content'->'mentions' @> jsonb_build_array(jsonb_build_object('type','role','id',mr.external_id))
        ))
        OR (v.joined AND (m.thread_root_id IS NULL OR m.broadcast) AND (
            m.payload->'content'->'mentions' @> '[{"type":"everyone"}]'::jsonb
            OR m.payload->'content'->'mentions' @> '[{"type":"here"}]'::jsonb))
    ))
    OR m.payload->'replyTo'->'author'->>'id'=me.external_id),false) AS mentioned) mention
CROSS JOIN LATERAL (SELECT m.thread_root_id IS NOT NULL AND v.joined AND COALESCE(ts.state, 'default') <> 'muted' AND (
    {thread_participation}
) AS mine) participation
WHERE m.user_id<>$1
    -- "Joined the space" messages are never activity.
    AND m.payload->'content'->>'event' IS NULL
    AND NOT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.blocker_id=$1 AND b.blocked_id=m.user_id AND b.deleted_at IS NULL)
    AND (NOT v.muted OR mention.mentioned)
    AND ((v.joined AND (m.thread_root_id IS NULL OR m.broadcast)) OR mention.mentioned
        OR (m.thread_root_id IS NOT NULL AND participation.mine))
    {message_tail}

-- section: mine
-- The account's own messages, found by index on messages.user_id. Starting
-- here instead of from every message in every visible channel keeps the
-- reaction lookup proportional to what the account wrote.
SELECT m.id, m.channel_id FROM public.messages m
WHERE m.user_id=$1 AND m.deleted_at IS NULL

-- section: reaction_activity
SELECT 'r:' || r.id AS id, 'reaction'::text AS kind, r.created_at, r.user_id AS actor_id,
    m.id AS message_id, v.id AS channel_id, v.space_id, r.emoji,
    -- Seen once the conversation's read position passes it, as for messages.
    r.seq IS NULL OR r.seq>v.read_seq AS unread
FROM mine m
JOIN visible v ON v.id=m.channel_id
{reaction_join}
JOIN public.users actor ON actor.id=r.user_id AND actor.deleted_at IS NULL
WHERE NOT v.muted
    AND NOT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.blocker_id=$1 AND b.blocked_id=r.user_id AND b.deleted_at IS NULL)
    {reaction_tail}

-- section: pending_direct
SELECT 'd:' || d.channel_id || ':' || extract(epoch FROM d.created_at)::text AS id,
    'direct.request'::text AS kind, d.created_at, d.requested_by AS actor_id,
    NULL::bigint AS message_id, d.channel_id, NULL::bigint AS space_id, NULL::text AS emoji, true AS unread
FROM public.direct_conversations d
JOIN public.channels c ON c.id=d.channel_id AND c.deleted_at IS NULL
JOIN public.users actor ON actor.id=d.requested_by AND actor.deleted_at IS NULL
WHERE $1 IN(d.low_user_id,d.high_user_id) AND d.requested_by<>$1
    AND d.accepted_at IS NULL AND d.declined_at IS NULL
    AND NOT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.deleted_at IS NULL
        AND ((b.blocker_id=$1 AND b.blocked_id=d.requested_by) OR (b.blocker_id=d.requested_by AND b.blocked_id=$1)))

-- section: pending_invitations
SELECT 's:' || si.space_id || ':' || extract(epoch FROM si.updated_at)::text AS id,
    'space.invitation'::text AS kind, si.updated_at AS created_at, s.owner_id AS actor_id,
    NULL::bigint AS message_id, NULL::bigint AS channel_id, s.id AS space_id, NULL::text AS emoji, true AS unread
FROM public.space_invitations si
JOIN public.spaces s ON s.id=si.space_id AND s.deleted_at IS NULL AND NOT s.demo
JOIN public.users owner ON owner.id=s.owner_id AND owner.deleted_at IS NULL
WHERE si.user_id=$1 AND si.status='pending' AND si.updated_at>now()-interval '7 days'
    AND NOT EXISTS(SELECT 1 FROM public.space_members sm WHERE sm.space_id=s.id AND sm.user_id=$1 AND sm.deleted_at IS NULL)
    AND NOT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.deleted_at IS NULL
        AND ((b.blocker_id=$1 AND b.blocked_id=s.owner_id) OR (b.blocker_id=s.owner_id AND b.blocked_id=$1)))
UNION ALL
SELECT 'c:' || ci.channel_id || ':' || extract(epoch FROM ci.updated_at)::text,
    'channel.invitation', ci.updated_at, s.owner_id, NULL::bigint, c.id, s.id, NULL::text, true
FROM public.channel_invitations ci
JOIN public.channels c ON c.id=ci.channel_id AND c.deleted_at IS NULL AND c.private
JOIN public.spaces s ON s.id=c.space_id AND s.deleted_at IS NULL AND NOT s.demo
JOIN public.users owner ON owner.id=s.owner_id AND owner.deleted_at IS NULL
WHERE ci.user_id=$1 AND ci.status='pending' AND ci.updated_at>now()-interval '7 days'
    AND EXISTS(SELECT 1 FROM public.space_members sm WHERE sm.space_id=s.id AND sm.user_id=$1 AND sm.deleted_at IS NULL)
    AND NOT EXISTS(SELECT 1 FROM public.channel_members cm WHERE cm.channel_id=c.id AND cm.user_id=$1 AND cm.deleted_at IS NULL)
    AND NOT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.deleted_at IS NULL
        AND ((b.blocker_id=$1 AND b.blocked_id=s.owner_id) OR (b.blocker_id=s.owner_id AND b.blocked_id=$1)))
