-- The official Caper space: every client shows it with an Official badge and
-- offers it once to each account. Set with SQL by the migration role (see
-- docs/media.md); the API never changes it. At most one at a time.
ALTER TABLE spaces ADD COLUMN official boolean NOT NULL DEFAULT false;
CREATE UNIQUE INDEX spaces_one_official ON spaces (official) WHERE official;

-- The public channel where "joined the space" messages are posted; NULL turns
-- them off. New spaces start with #general, as do existing ones.
ALTER TABLE spaces ADD COLUMN join_channel_id bigint REFERENCES channels (id);
UPDATE spaces s SET join_channel_id = (
    SELECT c.id FROM channels c
    WHERE c.space_id = s.id AND NOT c.private AND c.deleted_at IS NULL
    ORDER BY (c.name = 'general') DESC, c.id LIMIT 1)
WHERE s.deleted_at IS NULL AND NOT s.demo;

-- When the account answered the official space offer, by joining it or with
-- "Not now". Unanswered accounts that never belonged to it see the offer.
ALTER TABLE users ADD COLUMN official_space_answered_at timestamptz;
