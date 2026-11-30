-- Aggregate counts for each Squishy Caper mood triggered across clients
-- (happy, giggle, surprised, shy, blep, love, smug, starry, sleepy, dizzy).
CREATE TABLE IF NOT EXISTS public.caper_squish_moods (
    mood TEXT PRIMARY KEY,
    total BIGINT NOT NULL DEFAULT 0 CHECK (total >= 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
