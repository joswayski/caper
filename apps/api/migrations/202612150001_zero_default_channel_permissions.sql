-- Members of a space whose @everyone role has 0 bits must still have
-- channel overwrites and private-channel grants evaluated, rather than
-- short-circuiting as non-members.
CREATE OR REPLACE FUNCTION channel_permissions(channel bigint, account bigint) RETURNS bigint
LANGUAGE plpgsql STABLE AS $$
BEGIN
    RETURN (SELECT COALESCE((
        SELECT CASE
            WHEN p.bits & 65536 <> 0 THEN p.bits
            WHEN p.bits = 0 AND NOT EXISTS (
                SELECT 1 FROM public.space_members m
                WHERE m.space_id = c.space_id AND m.user_id = account AND m.deleted_at IS NULL
            ) THEN 0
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
        CROSS JOIN LATERAL (SELECT public.space_permissions(c.space_id, account) AS bits OFFSET 0) p
        WHERE c.id = channel), 0));
END
$$;
