-- The app-review account (users.review_account) can only read spaces it does
-- not own: it keeps View channels where it has it and loses every other bit,
-- including any a role or channel overwrite grants. Its own spaces are
-- unchanged. Bodies otherwise match 202612070100_permission_function_speed.sql
-- and 202612150001_zero_default_channel_permissions.sql.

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
             & CASE WHEN EXISTS (SELECT 1 FROM public.users u WHERE u.id = account AND u.review_account)
                    THEN 1 ELSE -1 END
    END);
END
$$;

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
                 -- Owners and administrators returned above, and the reviewer
                 -- is only ever one in its own spaces, so here overwrites must
                 -- not give it more than View.
                 & CASE WHEN EXISTS (SELECT 1 FROM public.users u WHERE u.id = account AND u.review_account)
                        THEN 1 ELSE -1 END
        END
        FROM public.channels c
        CROSS JOIN LATERAL (SELECT public.space_permissions(c.space_id, account) AS bits OFFSET 0) p
        WHERE c.id = channel), 0));
END
$$;
