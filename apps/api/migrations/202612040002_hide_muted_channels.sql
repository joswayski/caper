-- Per-space "Hide muted channels" for the space menu. Additive: clients that
-- omit it keep showing every channel.
ALTER TABLE notification_overrides ADD COLUMN hide_muted_channels boolean;
ALTER TABLE notification_overrides ADD CONSTRAINT hide_muted_override_space
    CHECK (hide_muted_channels IS NULL OR space_id IS NOT NULL);
