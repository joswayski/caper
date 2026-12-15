-- A code whose email never went out does not count against sign-in limits.
ALTER TABLE auth_email_challenges ADD COLUMN delivery_failed_at timestamptz;
