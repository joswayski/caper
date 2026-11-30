-- Aggregate Caper squishes per country, from Cloudflare's CF-IPCountry header
-- on POST /api/squishes. Only the two-letter code and running totals: no IPs,
-- accounts or timestamps per squish.
CREATE TABLE IF NOT EXISTS public.caper_squish_countries (
    country TEXT PRIMARY KEY CHECK (country ~ '^[A-Z]{2}$'),
    squishes BIGINT NOT NULL DEFAULT 0 CHECK (squishes >= 0),
    flings BIGINT NOT NULL DEFAULT 0 CHECK (flings >= 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
