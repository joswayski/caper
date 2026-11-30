-- Caper Chat is the official Caper space. It's found by its vanity invite link
-- (`/invite/feedback`): link codes are unique and vanity names are never
-- deleted, so the code always means that space. Databases without it (local,
-- tests) mark nothing.
UPDATE spaces SET official = true
WHERE id = (SELECT space_id FROM space_invite_links WHERE code = 'feedback' AND vanity)
  AND deleted_at IS NULL
  AND NOT EXISTS (SELECT 1 FROM spaces WHERE official);
