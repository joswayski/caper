-- Per-space setting controlling whether members can start reactions with this
-- space's custom emoji in other spaces and DMs. Off by default for every space,
-- including existing ones.
ALTER TABLE public.spaces
    ADD COLUMN IF NOT EXISTS emoji_sharing boolean NOT NULL DEFAULT false;
