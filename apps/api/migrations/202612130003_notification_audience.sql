-- How many people besides the author could read the conversation when its
-- notifications were created, for iPhone's "To you & N others". Counted once
-- per message instead of once per delivery batch. Nullable: older code leaves
-- it unset and delivery counts as before.
ALTER TABLE notifications ADD COLUMN audience integer;
