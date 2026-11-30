import assert from "node:assert/strict";
import { test } from "vitest";
import { dateDivider, messageTime } from "../chat/dates.ts";

test("date dividers follow local midnight, not UTC midnight or elapsed hours", () => {
  const previousTimezone = process.env.TZ;
  process.env.TZ = "America/New_York";
  try {
    assert.ok(dateDivider("2026-09-29T03:59:00Z")?.includes("28"));
    assert.equal(dateDivider("2026-09-29T03:59:00Z", "2026-09-28T23:00:00Z"), undefined);
    assert.ok(dateDivider("2026-09-29T04:00:00Z", "2026-09-29T03:59:00Z")?.includes("29"));
    assert.equal(dateDivider("2026-11-01T06:30:00Z", "2026-11-01T05:30:00Z"), undefined);
    assert.ok(dateDivider("2027-01-01T05:00:00Z", "2027-01-01T04:59:00Z")?.includes("2027"));
    // Prepending an earlier same-day message moves the divider to that message.
    assert.ok(dateDivider("2026-09-29T10:00:00Z"));
    assert.equal(dateDivider("2026-09-29T12:00:00Z", "2026-09-29T10:00:00Z"), undefined);
    assert.equal(dateDivider("invalid"), undefined);
  } finally {
    if (previousTimezone === undefined) delete process.env.TZ;
    else process.env.TZ = previousTimezone;
  }
});

test("message headers add the day once a message is older than today", () => {
  const previousTimezone = process.env.TZ;
  process.env.TZ = "America/New_York";
  try {
    const time = new Intl.DateTimeFormat("en-US", { hour: "numeric", minute: "2-digit" });
    const dateTime = new Intl.DateTimeFormat("en-US", { dateStyle: "short", timeStyle: "short" });
    const now = new Date("2026-11-30T05:21:00Z"); // 12:21 AM Nov 30 local
    // Under 24 hours old but before local midnight: yesterday, not a bare time.
    assert.equal(messageTime("2026-11-30T04:43:00Z", time, dateTime, now), "Yesterday at 11:43 PM");
    assert.equal(messageTime("2026-11-30T05:16:00Z", time, dateTime, now), "12:16 AM");
    assert.equal(messageTime("2026-11-29T04:59:00Z", time, dateTime, now), "11/28/26, 11:59 PM");
    // Across the November DST change, the previous calendar day is still yesterday.
    const afterDst = new Date("2026-11-02T06:00:00Z"); // 1:00 AM Nov 2 local; Nov 1 had 25 hours
    assert.equal(messageTime("2026-11-01T04:30:00Z", time, dateTime, afterDst), "Yesterday at 12:30 AM");
    assert.equal(messageTime("invalid", time, dateTime, now), "");
  } finally {
    if (previousTimezone === undefined) delete process.env.TZ;
    else process.env.TZ = previousTimezone;
  }
});
