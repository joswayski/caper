-- Messages a scheduled send wrote. The live per-minute send budgets skip
-- them, so a scheduled burst doesn't block people typing in that channel.
-- Additive with a constant default: older code writes false.
ALTER TABLE messages ADD COLUMN scheduled boolean NOT NULL DEFAULT false;
