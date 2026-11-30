-- Backfill historical caper squishes and dizzy flings recorded before
-- public.caper_squish_moods existed. Only credits the unaccounted gap so
-- moods already recorded after 202612050002 are preserved untouched.
WITH totals AS (
    SELECT
        coalesce(sum(squishes), 0)::bigint AS total_squishes,
        coalesce(sum(flings), 0)::bigint AS total_flings
    FROM public.caper_squish_totals
),
existing AS (
    SELECT
        coalesce(sum(total), 0)::bigint AS total_moods,
        coalesce(sum(total) FILTER (WHERE mood = 'dizzy'), 0)::bigint AS existing_dizzy
    FROM public.caper_squish_moods
),
gaps AS (
    SELECT
        greatest(0, totals.total_flings - existing.existing_dizzy) AS backfill_dizzy,
        greatest(
            0,
            greatest(0, totals.total_squishes - existing.total_moods)
                - greatest(0, totals.total_flings - existing.existing_dizzy)
        ) AS rem
    FROM totals, existing
),
backfill(mood, amount) AS (
    SELECT 'dizzy', backfill_dizzy FROM gaps
    UNION ALL
    -- Before the 7 new moods shipped, non-dizzy pokes cycled 3:1 happy/blep.
    SELECT 'blep', rem / 4 FROM gaps
    UNION ALL
    SELECT 'happy', rem - (rem / 4) FROM gaps
)
INSERT INTO public.caper_squish_moods (mood, total, updated_at)
SELECT mood, amount, now()
FROM backfill
WHERE amount > 0
ON CONFLICT (mood) DO UPDATE
SET total = public.caper_squish_moods.total + EXCLUDED.total,
    updated_at = now();
