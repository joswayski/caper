-- The country an account last used Caper from (Cloudflare's CF-IPCountry,
-- two letters), so Caper can apply country-specific rules when required.
ALTER TABLE public.users
    ADD COLUMN IF NOT EXISTS country TEXT CHECK (country ~ '^[A-Z]{2}$'),
    ADD COLUMN IF NOT EXISTS country_updated_at TIMESTAMPTZ;
