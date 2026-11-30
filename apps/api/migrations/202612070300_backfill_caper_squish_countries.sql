-- Credit squishes from before countries were counted to the country of the
-- account that made them. Accounts that get a country from now on are
-- credited by GET /api/account/me. For accounts that already have one, their
-- squishes since then are already in caper_squish_countries and cannot be told
-- apart, so each country is raised to at least its accounts' lifetime totals:
-- never counted twice, possibly short by a few signed-out squishes.
WITH accounts AS (
    SELECT u.country,
           sum(s.squishes)::bigint AS squishes,
           sum(s.flings)::bigint AS flings
    FROM public.user_caper_squishes s
    JOIN public.users u ON u.id = s.user_id
    WHERE u.country IS NOT NULL
    GROUP BY u.country
)
INSERT INTO public.caper_squish_countries (country, squishes, flings, updated_at)
SELECT country, squishes, flings, now()
FROM accounts
WHERE squishes + flings > 0
ON CONFLICT (country) DO UPDATE
SET squishes = greatest(public.caper_squish_countries.squishes, EXCLUDED.squishes),
    flings = greatest(public.caper_squish_countries.flings, EXCLUDED.flings),
    updated_at = now();
