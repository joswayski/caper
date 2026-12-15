-- The app-store review account (AUTH_REVIEW_EMAIL) may reach only the Caper
-- team: admins and the team account. The API sets the flag at startup and
-- when that account signs in.
ALTER TABLE users ADD COLUMN review_account boolean NOT NULL DEFAULT false;

-- Whether accounts `a` and `b` may message or call each other directly.
CREATE FUNCTION direct_contact_allowed(a bigint, b bigint) RETURNS boolean
LANGUAGE sql STABLE SET search_path = public AS $$
    SELECT a = b OR NOT EXISTS (
        SELECT 1 FROM users r JOIN users o ON o.id = CASE WHEN r.id = a THEN b ELSE a END
        WHERE r.id IN (a, b) AND r.review_account AND NOT o.team_account
          AND NOT EXISTS (SELECT 1 FROM feedback_team f WHERE f.user_id = o.id AND f.deleted_at IS NULL))
$$;

-- Whether `account` may reach everyone else in DM or group DM `channel`.
CREATE FUNCTION direct_channel_contact_allowed(channel bigint, account bigint) RETURNS boolean
LANGUAGE sql STABLE SET search_path = public AS $$
    SELECT NOT EXISTS (
        SELECT 1 FROM (
            SELECT low_user_id AS member FROM direct_conversations WHERE channel_id = channel
            UNION SELECT high_user_id FROM direct_conversations WHERE channel_id = channel
            UNION SELECT user_id FROM direct_group_members WHERE channel_id = channel AND deleted_at IS NULL
        ) m
        WHERE NOT direct_contact_allowed(account, m.member))
$$;

CREATE OR REPLACE FUNCTION direct_call_member(channel bigint, account bigint) RETURNS boolean
LANGUAGE sql STABLE SET search_path = public AS $$
    SELECT (EXISTS (
        SELECT 1 FROM direct_conversations d
        JOIN users lo ON lo.id = d.low_user_id AND lo.deleted_at IS NULL
        JOIN users hi ON hi.id = d.high_user_id AND hi.deleted_at IS NULL
        WHERE d.channel_id = channel AND d.accepted_at IS NOT NULL
          AND d.low_user_id <> d.high_user_id AND account IN (d.low_user_id, d.high_user_id)
          AND NOT EXISTS (SELECT 1 FROM user_blocks b WHERE b.deleted_at IS NULL
              AND ((b.blocker_id = d.low_user_id AND b.blocked_id = d.high_user_id)
                OR (b.blocker_id = d.high_user_id AND b.blocked_id = d.low_user_id))))
        OR public.direct_group_member(channel, account))
        AND direct_channel_contact_allowed(channel, account)
$$;
