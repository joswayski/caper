-- Same results as 202612050001_space_roles.sql, computed faster. SQL-language
-- functions that Postgres cannot inline are re-planned on every call, and the
-- planner pulled channel_permissions' lateral subquery up so it evaluated
-- space_permissions once per reference. PL/pgSQL caches each function's plan
-- for the session, and OFFSET 0 keeps the lateral evaluated once per channel.

CREATE OR REPLACE FUNCTION space_permissions(space bigint, account bigint) RETURNS bigint
LANGUAGE plpgsql STABLE AS $$
BEGIN
    RETURN (SELECT CASE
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
    END);
END
$$;

CREATE OR REPLACE FUNCTION channel_permissions(channel bigint, account bigint) RETURNS bigint
LANGUAGE plpgsql STABLE AS $$
BEGIN
    RETURN (SELECT COALESCE((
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
        CROSS JOIN LATERAL (SELECT public.space_permissions(c.space_id, account) AS bits OFFSET 0) p
        WHERE c.id = channel), 0));
END
$$;
