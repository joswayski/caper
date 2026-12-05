import assert from "node:assert/strict";
import { describe, it } from "vitest";
import { MAX_GIF_BYTES, MAX_PICTURE_BYTES, MAX_PICTURE_EDGE } from "../account/pictures";
import { EMOJI_MAX_BYTES } from "../chat/custom-emoji";
import {
  buildLimitsPayload,
  filterLimitSections,
  formatBytes,
  formatLimitValue,
  limitsSpec,
  resolveLimitSections,
} from "../docs/limits";
import { GROUP_MEMBER_LIMIT } from "../spaces/client";

describe("docs limits catalog", () => {
  it("formats byte, duration, range, and configurable zero values cleanly", () => {
    assert.equal(formatBytes(262_144), "256 KiB");
    assert.equal(formatBytes(5 * 1024 * 1024), "5 MiB");
    assert.equal(formatBytes(5 * 1024 * 1024 * 1024), "5 GiB");
    assert.equal(formatLimitValue(4000, "characters"), "4,000 characters");
    assert.equal(formatLimitValue(32, "characters", 3), "3–32 characters");
    assert.equal(formatLimitValue(600, "seconds"), "10 minutes");
    assert.equal(formatLimitValue(86_400, "seconds"), "24 hours");
    assert.equal(formatLimitValue(0, "px", undefined, true), "Original (no resize)");
    assert.equal(formatLimitValue(0, "shares", undefined, true), "Disabled");
  });

  it("matches web client constants against shared/limits/limits.json", () => {
    const payload = buildLimitsPayload(resolveLimitSections(null));
    assert.equal(payload.schemaVersion, limitsSpec.schemaVersion);
    assert.equal(payload.values["profiles.pictureMaxBytes"], MAX_PICTURE_BYTES);
    assert.equal(payload.values["profiles.pictureMaxBytes"], MAX_GIF_BYTES);
    assert.equal(payload.values["profiles.pictureMaxDimensionPx"], MAX_PICTURE_EDGE);
    assert.equal(payload.values["profiles.customEmojiMaxBytes"], EMOJI_MAX_BYTES);
    assert.equal(payload.values["direct.groupMembers"], GROUP_MEMBER_LIMIT);
  });

  it("merges live API overrides and filters across names, keys, and formatted values", () => {
    const sections = resolveLimitSections({
      schemaVersion: 1,
      values: {
        "files.storageQuotaBytes": 20 * 1024 ** 3,
        "spaces.ownedPerAccount": 35,
      },
    });
    const storage = sections
      .flatMap((section) => section.limits)
      .find((item) => item.key === "files.storageQuotaBytes");
    assert.ok(storage);
    assert.equal(storage.formattedValue, "20 GiB");
    assert.equal(storage.overridden, true);

    const byValue = filterLimitSections(sections, "20 gib");
    assert.equal(byValue.length, 1);
    assert.equal(byValue[0].limits[0].key, "files.storageQuotaBytes");

    const byKey = filterLimitSections(sections, "messages.maxCharacters");
    assert.equal(byKey.length, 1);
    assert.equal(byKey[0].limits[0].key, "messages.maxCharacters");
  });
});
