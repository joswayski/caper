-- Channel categories: owner-named groups, with an optional emoji, that a space's
-- sidebar lists its channels under. Channels outside any category list first.
-- Removed categories keep their row (deleted_at); reads ignore a channel's
-- category once it is removed.
CREATE TABLE channel_categories (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    external_id text NOT NULL UNIQUE,
    space_id bigint NOT NULL REFERENCES spaces (id),
    name text NOT NULL,
    emoji text,
    created_at timestamptz NOT NULL DEFAULT now(),
    deleted_at timestamptz
);
CREATE INDEX channel_categories_space ON channel_categories (space_id) WHERE deleted_at IS NULL;

ALTER TABLE channels ADD COLUMN category_id bigint REFERENCES channel_categories (id);
