-- Each member's own order for their spaces rail. NULL sorts after ordered
-- spaces, by name, so spaces joined after a reorder land at the end.
ALTER TABLE space_members ADD COLUMN rail_position integer;
