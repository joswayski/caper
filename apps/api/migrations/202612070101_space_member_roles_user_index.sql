-- no-transaction
-- channel_permissions joins a member's role overwrites by user, so look up a
-- member's live roles by index instead of every holder of each role.
-- CONCURRENTLY keeps role changes writable; it must be the migration's only
-- statement.
CREATE INDEX CONCURRENTLY IF NOT EXISTS space_member_roles_user
    ON space_member_roles (user_id, role_id) WHERE deleted_at IS NULL;
