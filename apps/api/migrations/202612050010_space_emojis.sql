-- Custom emoji uploaded to a space. The image is an `assets` row (purpose
-- `emoji`) and never changes; a new image is a new emoji. Reactions refer to an
-- emoji by `custom:{external_id}` in `message_reactions.emoji`, so renaming one
-- keeps every reaction, and a removed emoji (`deleted_at`) still shows on the
-- reactions that used it but can't be added again.
ALTER TABLE assets DROP CONSTRAINT assets_purpose_check;
ALTER TABLE assets ADD CONSTRAINT assets_purpose_check
    CHECK (purpose IN ('attachment', 'avatar', 'space_icon', 'emoji'));
ALTER TABLE assets ADD CONSTRAINT assets_emoji_space
    CHECK (purpose <> 'emoji' OR space_id IS NOT NULL);

CREATE TABLE space_emojis (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    external_id text NOT NULL UNIQUE,
    space_id bigint NOT NULL REFERENCES spaces (id),
    asset_id text NOT NULL UNIQUE REFERENCES assets (external_id),
    name text NOT NULL,
    created_by bigint NOT NULL REFERENCES users (id),
    created_at timestamptz NOT NULL DEFAULT now(),
    deleted_at timestamptz
);
-- Names are unique among a space's current emoji; a removed emoji's name is free.
CREATE UNIQUE INDEX space_emojis_name ON space_emojis (space_id, name) WHERE deleted_at IS NULL;
