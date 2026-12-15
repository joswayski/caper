-- The app-review account may also reach the owner's accounts by username,
-- whether or not they are admins.
CREATE OR REPLACE FUNCTION direct_contact_allowed(a bigint, b bigint) RETURNS boolean
LANGUAGE sql STABLE SET search_path = public AS $$
    SELECT a = b OR NOT EXISTS (
        SELECT 1 FROM users r JOIN users o ON o.id = CASE WHEN r.id = a THEN b ELSE a END
        WHERE r.id IN (a, b) AND r.review_account AND NOT o.team_account
          AND o.username IS DISTINCT FROM 'grok' AND o.username IS DISTINCT FROM 'joswayski'
          AND NOT EXISTS (SELECT 1 FROM feedback_team f WHERE f.user_id = o.id AND f.deleted_at IS NULL))
$$;
