-- A personal typing indicator: up to three emoji shown beside the person's
-- name and the word that replaces "typing" ("Rose is yapping…").
ALTER TABLE public.users
    ADD COLUMN IF NOT EXISTS typing_emojis TEXT[] NOT NULL DEFAULT '{}'
        CHECK (cardinality(typing_emojis) <= 3),
    ADD COLUMN IF NOT EXISTS typing_verb TEXT
        CHECK (typing_verb IS NULL OR char_length(typing_verb) BETWEEN 1 AND 24);
