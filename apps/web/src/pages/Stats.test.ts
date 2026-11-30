import { describe, expect, it } from "vitest";
import { countryFlag, countryName, formatUpdatedAt, plural, screenParts, squishParts, voiceParts } from "./Stats";

describe("stats formatting", () => {
  it("pluralizes singular and plural counts", () => {
    expect(plural(0, "reaction")).toBe("reactions");
    expect(plural(1, "reaction")).toBe("reaction");
    expect(plural(2, "reaction")).toBe("reactions");
    expect(plural(1, "voice message")).toBe("voice message");
    expect(plural(3, "voice message")).toBe("voice messages");
    expect(plural(1, "attachment")).toBe("attachment");
    expect(plural(1, "time")).toBe("time");
    expect(plural(4, "time")).toBe("times");
  });

  it("formats relative updatedAt timestamps cleanly", () => {
    const base = Date.parse("2026-11-30T05:00:00.000Z");
    expect(formatUpdatedAt("not-a-date", base)).toBeNull();
    // Future timestamps (clock skew) clamp to just now instead of "in X seconds".
    expect(formatUpdatedAt("2026-11-30T05:00:15.000Z", base)).toBe("just now");
    expect(formatUpdatedAt("2026-11-30T04:59:15.000Z", base)).toBe("just now");
    expect(formatUpdatedAt("2026-11-30T04:59:00.000Z", base)).toBe("1 minute ago");
    expect(formatUpdatedAt("2026-11-30T04:18:00.000Z", base)).toBe("42 minutes ago");
    // Rounds 59m 40s up to 1 hour ago instead of "60 minutes ago".
    expect(formatUpdatedAt("2026-11-30T04:00:20.000Z", base)).toBe("1 hour ago");
    expect(formatUpdatedAt("2026-11-29T05:00:00.000Z", base)).toBe("1 day ago");
  });

  it("builds voice sub-lines under Minutes in voice", () => {
    expect(
      voiceParts({
        voiceCalls: 4,
        voiceCallMinutes: 135,
        longestVoiceCallMinutes: 60,
      }),
    ).toEqual([
      [4, "calls"],
      [34, "minute average call"],
      [60, "minute longest call"],
    ]);

    // Single call omits redundant longest call and uses singular call.
    expect(
      voiceParts({
        voiceCalls: 1,
        voiceCallMinutes: 1,
        longestVoiceCallMinutes: 1,
      }),
    ).toEqual([
      [1, "call"],
      [1, "minute average call"],
    ]);

    // Older API without voiceCallMinutes or longestVoiceCallMinutes still shows call count.
    expect(
      voiceParts({
        voiceCalls: 3,
      }),
    ).toEqual([[3, "calls"]]);
  });

  it("builds screen sharing sub-lines", () => {
    expect(screenParts({ screenShares: 3, screenWatchMinutes: 95, longestScreenShareMinutes: 40 })).toEqual([
      [3, "screen shares"],
      [95, "minutes watched"],
      [40, "minute longest share"],
    ]);
    // One share: the longest is that share, so it is left out.
    expect(screenParts({ screenShares: 1, screenWatchMinutes: 1, longestScreenShareMinutes: 12 })).toEqual([
      [1, "screen share"],
      [1, "minute watched"],
    ]);
  });

  it("builds squish sub-lines for dizzy flings and signed-in personal counts", () => {
    expect(squishParts({ caperSquishes: 25, caperFlings: 1 })).toEqual([[1, "dizzy fling"]]);
    expect(squishParts({ caperSquishes: 25, caperFlings: 4 }, { squishes: 7, flings: 2 })).toEqual([
      [4, "dizzy flings"],
      [7, "by you"],
    ]);
    // Personal flings still surface ahead of the hourly /api/stats refresh.
    expect(squishParts({ caperSquishes: 0, caperFlings: 0 }, { squishes: 3, flings: 1 })).toEqual([
      [1, "dizzy fling"],
      [3, "by you"],
    ]);
    expect(squishParts({ caperSquishes: 5, caperFlings: 0 }, { squishes: 0, flings: 0 })).toEqual([]);
  });
});

it("turns country codes into flags and names", () => {
  expect(countryFlag("US")).toBe("🇺🇸");
  expect(countryFlag("jp")).toBe("🇯🇵");
  expect(countryName("DE")).toBe("Germany");
});
