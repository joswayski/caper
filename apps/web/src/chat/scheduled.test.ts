import { afterEach, describe, expect, it } from "vitest";
import {
  clearScheduled,
  exampleLabel,
  getScheduled,
  loadScheduled,
  localTimeForOther,
  offsetCount,
  otherOffsetCount,
  receiveScheduled,
  scheduledContext,
  scheduledMessage,
  schedulePresets,
  zoneExamples,
  zonedTime,
} from "./scheduled.ts";

const NY = "America/New_York";
const iso = (at: number) => new Date(at).toISOString();

describe("zoned times", () => {
  it("reads a wall clock in the zone it was picked in, across daylight time", () => {
    // EDT (UTC−4) in July, EST (UTC−5) in December.
    expect(iso(zonedTime({ year: 2026, month: 7, day: 1, hour: 9, minute: 0 }, NY))).toBe("2026-07-01T13:00:00.000Z");
    expect(iso(zonedTime({ year: 2026, month: 12, day: 1, hour: 9, minute: 0 }, NY))).toBe("2026-12-01T14:00:00.000Z");
    expect(iso(zonedTime({ year: 2026, month: 12, day: 1, hour: 9, minute: 0 }, "Asia/Kolkata"))).toBe(
      "2026-12-01T03:30:00.000Z",
    );
  });

  it("moves a skipped time forward and picks the first of a repeated one", () => {
    // 2026-03-08 02:30 does not exist in New York: clocks jump 02:00 → 03:00 EDT.
    expect(iso(zonedTime({ year: 2026, month: 3, day: 8, hour: 2, minute: 30 }, NY))).toBe("2026-03-08T07:30:00.000Z");
    // 2026-11-01 01:30 happens twice; the first is EDT.
    expect(iso(zonedTime({ year: 2026, month: 11, day: 1, hour: 1, minute: 30 }, NY))).toBe("2026-11-01T05:30:00.000Z");
  });
});

describe("schedule presets", () => {
  const presets = (now: string, zone = NY) =>
    schedulePresets(Date.parse(now), zone).map((preset) => [preset.label.replace(/\u202f/g, " "), iso(preset.at)]);

  it("offers the first later-today slot an hour away, tomorrow and Monday", () => {
    // Wednesday 2026-12-02 11:30 EST: 1:00 PM is 90 minutes away.
    expect(presets("2026-12-02T16:30:00Z")).toEqual([
      ["Later today at 1:00 PM", "2026-12-02T18:00:00.000Z"],
      ["Tomorrow at 9:00 AM", "2026-12-03T14:00:00.000Z"],
      ["Monday at 9:00 AM", "2026-12-07T14:00:00.000Z"],
    ]);
  });

  it("skips later today within an hour of 6 PM and Monday when it is tomorrow", () => {
    // Sunday 2026-12-06 17:15 EST.
    expect(presets("2026-12-06T22:15:00Z")).toEqual([["Tomorrow at 9:00 AM", "2026-12-07T14:00:00.000Z"]]);
  });

  it("calls a Monday a week away Next Monday", () => {
    // Monday 2026-11-30 07:20 UTC.
    expect(presets("2026-11-30T07:20:00Z", "UTC")).toEqual([
      ["Later today at 9:00 AM", "2026-11-30T09:00:00.000Z"],
      ["Tomorrow at 9:00 AM", "2026-12-01T09:00:00.000Z"],
      ["Next Monday at 9:00 AM", "2026-12-07T09:00:00.000Z"],
    ]);
  });

  it("uses the chosen zone's calendar, not the device's", () => {
    // 2026-12-02 23:30 in New York is already Thursday 13:30 in Tokyo.
    expect(presets("2026-12-03T04:30:00Z", "Asia/Tokyo")[0]).toEqual([
      "Later today at 6:00 PM",
      "2026-12-03T09:00:00.000Z",
    ]);
  });

  it("puts tomorrow's 9 AM on the right side of a daylight-time change", () => {
    // Saturday 2026-03-07 20:00 EST; Sunday 9:00 is EDT.
    expect(presets("2026-03-08T01:00:00Z")[0]).toEqual(["Tomorrow at 9:00 AM", "2026-03-08T13:00:00.000Z"]);
  });
});

it("counts distinct other offsets excluding the viewer", () => {
  const at = Date.parse("2026-12-02T12:00:00Z");
  expect(offsetCount([NY, "America/Toronto"], at)).toBe(1);
  expect(offsetCount([NY, "America/Toronto", "Europe/Madrid", "Europe/Paris", "Asia/Kolkata"], at)).toBe(3);
  expect(otherOffsetCount([{ timeZone: "America/Toronto", members: 2 }], NY, at)).toBe(0);
  expect(
    otherOffsetCount(
      [
        { timeZone: "America/Toronto", members: 2 },
        { timeZone: "America/Denver", members: 1 },
      ],
      NY,
      at,
    ),
  ).toBe(1);
  expect(
    otherOffsetCount(
      [
        { timeZone: "Europe/Madrid", members: 3 },
        { timeZone: "Europe/Paris", members: 2 },
        { timeZone: "Asia/Kolkata", members: 1 },
      ],
      NY,
      at,
    ),
  ).toBe(2);
});

it("keeps full display names and member counts per other offset, busiest first", () => {
  const at = Date.parse("2026-12-02T12:00:00Z");
  const zones = [
    { timeZone: "Europe/Madrid", members: 3, example: "Dr. Backwood" },
    { timeZone: "Asia/Kolkata", members: 2, example: "Raj" },
    // Toronto shares New York's clock, so it is never an example.
    { timeZone: "America/Toronto", members: 5, example: "Tom" },
    { timeZone: "Europe/Paris", members: 2, example: "Eve" },
    { timeZone: "Asia/Tokyo", members: 1, example: "Carol" },
    { timeZone: "Pacific/Auckland", members: 4 },
  ];
  // Madrid and Paris are one offset of 5, named after Madrid's larger group;
  // Auckland names nobody, so it is skipped rather than shown blank.
  expect(zoneExamples(zones, NY, at, 2)).toEqual([
    { name: "Dr. Backwood", members: 5, timeZone: "Europe/Madrid" },
    { name: "Raj", members: 2, timeZone: "Asia/Kolkata" },
  ]);
  expect(zoneExamples(zones, NY, at, 3).map(exampleLabel)).toEqual([
    "Dr. Backwood & 4 others",
    "Raj & 1 other",
    "Carol",
  ]);
  expect(zoneExamples(zones, "Europe/Madrid", at, 3).map((example) => example.name)).toEqual(["Tom", "Raj", "Carol"]);
});

it("includes the short weekday and date only when the other zone is on a different calendar date", () => {
  // 2026-12-02 09:00 EST is 07:00 MST (same day) and 23:00 JST (same day).
  const morning = zonedTime({ year: 2026, month: 12, day: 2, hour: 9, minute: 0 }, NY);
  expect(localTimeForOther(morning, "America/Denver", NY).replace(/\u202f/g, " ")).toBe("7:00 AM");
  // 2026-12-02 22:00 EST is 2026-12-03 03:00 GMT (next day: Thursday).
  const late = zonedTime({ year: 2026, month: 12, day: 2, hour: 22, minute: 0 }, NY);
  expect(localTimeForOther(late, "Europe/London", NY).replace(/\u202f/g, " ")).toBe("Thu, Dec 3, 3:00 AM");
  // 2027-01-21 01:00 EST is 2027-01-20 22:00 PST (previous day).
  const early = zonedTime({ year: 2027, month: 1, day: 21, hour: 1, minute: 0 }, NY);
  expect(localTimeForOther(early, "America/Los_Angeles", NY).replace(/\u202f/g, " ")).toBe("Wed, Jan 20, 10:00 PM");
});

describe("the account's scheduled messages", () => {
  afterEach(clearScheduled);
  const item = (id: string, sendAt: string, status = "pending") => ({
    id,
    channelId: "channel00001",
    spaceId: null,
    conversationName: "general",
    text: id,
    attachments: [],
    suppressEmbeds: false,
    sendAt,
    timeZone: NY,
    status,
  });

  it("reads replies and forwards and names them for the list", () => {
    const reply = scheduledMessage({ ...item("r", "2026-12-02T12:00:00Z"), replyTo: { id: "m1", authorName: "Bob" } })!;
    expect(reply.replyTo).toEqual({ id: "m1", authorName: "Bob" });
    expect(scheduledContext(reply)).toBe("Reply to Bob");
    const forward = scheduledMessage({
      ...item("f", "2026-12-02T12:00:00Z"),
      text: "",
      forward: { channelId: "c2", messageId: "m2", authorName: null },
    })!;
    expect(forward.forward).toEqual({ channelId: "c2", messageId: "m2", authorName: null });
    // A deleted original has no author left to name.
    expect(scheduledContext(forward)).toBe("Forward");
    expect(scheduledContext(scheduledMessage(item("p", "2026-12-02T12:00:00Z"))!)).toBeUndefined();
  });

  it("rejects malformed rows", () => {
    expect(scheduledMessage({ ...item("a", "2026-12-02T12:00:00Z"), status: "queued" })).toBeUndefined();
    expect(scheduledMessage({ ...item("a", "soon") })).toBeUndefined();
  });

  it("keeps pending and failed ones in send order, and drops sent or canceled updates", () => {
    loadScheduled([
      scheduledMessage(item("late", "2026-12-05T12:00:00Z"))!,
      scheduledMessage(item("early", "2026-12-03T12:00:00Z"))!,
    ]);
    receiveScheduled(item("middle", "2026-12-04T12:00:00Z", "failed"));
    expect(getScheduled().map((s) => s.id)).toEqual(["early", "middle", "late"]);
    receiveScheduled(item("early", "2026-12-03T12:00:00Z", "sent"));
    receiveScheduled(item("late", "2026-12-01T12:00:00Z"));
    expect(getScheduled().map((s) => [s.id, s.status])).toEqual([
      ["late", "pending"],
      ["middle", "failed"],
    ]);
    receiveScheduled({ type: "nonsense" });
    expect(getScheduled()).toHaveLength(2);
  });
});
