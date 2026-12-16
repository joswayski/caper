-- section: visible
SELECT c.id, c.space_id, c.last_seq, COALESCE(cr.seq, dr.seq, 0) AS read_seq,
    (c.space_id IS NULL OR EXISTS(SELECT 1 FROM public.channel_joins j
        WHERE j.channel_id=c.id AND j.user_id=$1 AND j.deleted_at IS NULL)) AS joined,
    (COALESCE(co.muted_until>now(),false) OR COALESCE(so.muted_until>now(),false)) AS muted
FROM public.channels c
LEFT JOIN public.spaces s ON s.id=c.space_id
LEFT JOIN public.channel_reads cr ON cr.channel_id=c.id AND cr.user_id=$1
LEFT JOIN public.direct_reads dr ON dr.channel_id=c.id AND dr.user_id=$1
LEFT JOIN public.notification_overrides co ON co.channel_id=c.id AND co.user_id=$1
LEFT JOIN public.notification_overrides so ON so.space_id=c.space_id AND so.user_id=$1
WHERE c.deleted_at IS NULL
  -- Every conversation the account could see, found by index, so the
  -- checks below run for these rather than for every channel there is.
  AND c.id IN (
    SELECT d.channel_id FROM public.direct_conversations d WHERE $1 IN(d.low_user_id,d.high_user_id)
    UNION ALL
    SELECT g.channel_id FROM public.direct_group_members g WHERE g.user_id=$1 AND g.deleted_at IS NULL
    UNION ALL
    SELECT sc.id FROM public.space_members sm
    JOIN public.channels sc ON sc.space_id=sm.space_id AND sc.deleted_at IS NULL
    WHERE sm.user_id=$1 AND sm.deleted_at IS NULL)
  AND (
    (c.space_id IS NULL AND EXISTS(SELECT 1 FROM public.direct_conversations d
        JOIN public.users peer ON peer.id=CASE WHEN d.low_user_id=$1 THEN d.high_user_id ELSE d.low_user_id END
        WHERE d.channel_id=c.id AND $1 IN(d.low_user_id,d.high_user_id)
            AND d.accepted_at IS NOT NULL AND peer.deleted_at IS NULL
            AND NOT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.deleted_at IS NULL
                AND ((b.blocker_id=$1 AND b.blocked_id=peer.id) OR (b.blocker_id=peer.id AND b.blocked_id=$1)))))
    OR (c.space_id IS NULL AND public.direct_group_member(c.id,$1))
    OR (s.deleted_at IS NULL AND NOT s.demo
        AND EXISTS(SELECT 1 FROM public.space_members sm WHERE sm.space_id=s.id AND sm.user_id=$1 AND sm.deleted_at IS NULL)
        AND public.can_view_channel(c.id,$1)))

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
FROM public.chat_sessions ps
JOIN public.messages p ON p.session_id=ps.id
WHERE ps.user_id=$1 AND p.channel_id IN (SELECT id FROM visible WHERE joined)
UNION
SELECT root.channel_id, ts.thread_root_id AS root_id
FROM public.thread_subscriptions ts
JOIN public.messages root ON root.id=ts.thread_root_id
WHERE ts.user_id=$1 AND ts.state='following' AND root.channel_id IN (SELECT id FROM visible WHERE joined)

-- section: message_activity
SELECT 'm:' || m.id AS id,
    CASE WHEN mention.mentioned THEN 'mention' WHEN m.thread_root_id IS NOT NULL THEN 'reply' ELSE 'message' END AS kind,
    m.created_at, author.user_id AS actor_id, m.id AS message_id, v.id AS channel_id, v.space_id,
    NULL::text AS emoji,
    (m.thread_root_id IS NULL OR m.channel_seq>COALESCE(tr.seq,0))
        AND (m.channel_seq>v.read_seq OR (m.thread_root_id IS NOT NULL AND participation.mine)) AS unread
FROM visible v
{messages}
JOIN public.chat_sessions author ON author.id=m.session_id
JOIN public.users u ON u.id=author.user_id AND u.deleted_at IS NULL
LEFT JOIN public.thread_reads tr ON tr.thread_root_id=m.thread_root_id AND tr.user_id=$1
LEFT JOIN public.thread_subscriptions ts ON ts.thread_root_id=m.thread_root_id AND ts.user_id=$1
CROSS JOIN LATERAL (SELECT COALESCE(m.forward_source_id IS NULL AND (
    m.payload->'content'->'mentions' @> jsonb_build_array(jsonb_build_object('type','user','id',(SELECT external_id FROM public.users WHERE id=$1)))
    OR (v.space_id IS NOT NULL AND EXISTS(
        SELECT 1 FROM public.space_member_roles smr
        JOIN public.space_roles sr ON sr.id=smr.role_id
        WHERE smr.space_id=v.space_id AND smr.user_id=$1
          AND smr.deleted_at IS NULL AND sr.deleted_at IS NULL
          AND m.payload->'content'->'mentions' @> jsonb_build_array(jsonb_build_object('type','role','id',sr.external_id))
    ))
    OR m.payload->'replyTo'->'author'->>'id'=(SELECT external_id FROM public.users WHERE id=$1)
    OR (v.joined AND (m.thread_root_id IS NULL OR m.broadcast) AND (
        m.payload->'content'->'mentions' @> '[{"type":"everyone"}]'::jsonb
        OR m.payload->'content'->'mentions' @> '[{"type":"here"}]'::jsonb))),false) AS mentioned) mention
CROSS JOIN LATERAL (SELECT m.thread_root_id IS NOT NULL AND v.joined AND COALESCE(ts.state, 'default') <> 'muted' AND (
    ts.state = 'following'
    OR EXISTS(SELECT 1 FROM public.messages p JOIN public.chat_sessions ps ON ps.id=p.session_id
              WHERE p.id=m.thread_root_id AND ps.user_id=$1)
    OR EXISTS(SELECT 1 FROM public.messages p JOIN public.chat_sessions ps ON ps.id=p.session_id
              WHERE p.thread_root_id=m.thread_root_id AND p.thread_root_id IS NOT NULL AND ps.user_id=$1)
) AS mine) participation
WHERE author.user_id<>$1
    -- "Joined the space" messages are never activity.
    AND m.payload->'content'->>'event' IS NULL
    AND NOT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.blocker_id=$1 AND b.blocked_id=author.user_id AND b.deleted_at IS NULL)
    AND (NOT v.muted OR mention.mentioned)
    AND ((v.joined AND (m.thread_root_id IS NULL OR m.broadcast)) OR mention.mentioned
        OR (m.thread_root_id IS NOT NULL AND participation.mine))
    {message_tail}

-- section: mine
-- The account's own messages, found from its sessions by index. Starting
-- here instead of from every message in every visible channel keeps the
-- reaction lookup proportional to what the account wrote.
SELECT m.id, m.channel_id FROM public.chat_sessions author
JOIN public.messages m ON m.session_id=author.id AND m.deleted_at IS NULL
WHERE author.user_id=$1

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
