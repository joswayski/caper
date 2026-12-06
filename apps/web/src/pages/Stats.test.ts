import { describe, expect, it } from "vitest";
import {
  countryFlag,
  countryName,
  formatUpdatedAt,
  plural,
  screenParts,
  squishParts,
  voiceParts,
  withPageSquishes,
} from "./Stats";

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
    expect(
      screenParts({ screenShares: 3, screenShareMinutes: 70, screenWatchMinutes: 95, longestScreenShareMinutes: 40 }),
    ).toEqual([
      [3, "screen shares"],
      [23, "minute average share"],
      [95, "minutes watched"],
      [40, "minute longest share"],
    ]);
    // Short shares keep a tenth of a minute.
    expect(screenParts({ screenShares: 4, screenShareMinutes: 13 })[1]).toEqual([3.3, "minute average share"]);
    // One share: average and longest are that share, so they are left out.
    expect(
      screenParts({ screenShares: 1, screenShareMinutes: 12, screenWatchMinutes: 1, longestScreenShareMinutes: 12 }),
    ).toEqual([
      [1, "screen share"],
      [1, "minute watched"],
    ]);
  });

  it("shows only your own squishes under Caper squishes", () => {
    expect(squishParts({ squishes: 7, flings: 2 })).toEqual([[7, "by you"]]);
    expect(squishParts({ squishes: 0, flings: 3 })).toEqual([]);
    expect(squishParts(null)).toEqual([]);
  });
});

it("turns country codes into flags and names", () => {
  expect(countryFlag("US")).toBe("🇺🇸");
  expect(countryFlag("jp")).toBe("🇯🇵");
  expect(countryName("DE")).toBe("Germany");
});

it("adds this page's squishes to the visitor's country and re-ranks", () => {
  const list = [
    { country: "CA", squishes: 625 },
    { country: "US", squishes: 433 },
    { country: "DE", squishes: 20 },
  ];
  // US passes Canada once it gains enough squishes.
  expect(withPageSquishes(list, "US", 200)).toEqual([
    { country: "US", squishes: 633 },
    { country: "CA", squishes: 625 },
    { country: "DE", squishes: 20 },
  ]);
  // A new country joins a short list (it had no squishes yet).
  expect(withPageSquishes(list, "MX", 3)?.at(-1)).toEqual({ country: "MX", squishes: 3 });
  // A full list leaves an unlisted country out: its real total is unknown.
  const full = Array.from({ length: 10 }, (_, i) => ({ country: `A${i}`, squishes: 100 - i }));
  expect(withPageSquishes(full, "MX", 500)).toBe(full);
  expect(withPageSquishes(list, null, 5)).toBe(list);
});
