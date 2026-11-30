import assert from "node:assert/strict";
import { test } from "vitest";
import { dateDivider, localeDateOrder, messageTime } from "../chat/dates.ts";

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

test("the chosen date order reorders numeric and written dates but keeps the locale's clock", async () => {
  const { dateFormatter } = await import("../chat/dates.ts");
  const previousTimezone = process.env.TZ;
  process.env.TZ = "America/New_York";
  try {
    const date = new Date("2026-11-28T18:43:00Z"); // 1:43 PM Nov 28 local
    const format = (options: Intl.DateTimeFormatOptions, order: "auto" | "mdy" | "dmy" | "ymd") =>
      dateFormatter(options, order, "en-US").format(date).replace(/\s/g, " ");
    const short = { dateStyle: "short", timeStyle: "short" } as const;
    assert.equal(format(short, "auto"), "11/28/26, 1:43 PM");
    assert.equal(format(short, "mdy"), "11/28/26, 1:43 PM");
    assert.equal(format(short, "dmy"), "28/11/26, 1:43 PM");
    assert.equal(format(short, "ymd"), "2026-11-28, 1:43 PM");
    assert.equal(format({ dateStyle: "full" }, "dmy"), "Saturday, 28 November 2026");
    assert.equal(format({ dateStyle: "medium" }, "ymd"), "Nov 28, 2026");
    assert.equal(format({ month: "short", day: "numeric" }, "dmy"), "28 Nov");
    // Other languages keep their own written order.
    assert.equal(dateFormatter({ dateStyle: "medium" }, "mdy", "de-DE").format(date), "28.11.2026");
  } finally {
    if (previousTimezone === undefined) delete process.env.TZ;
    else process.env.TZ = previousTimezone;
  }
});

test("Automatic names the order its locale's short date uses", () => {
  assert.equal(localeDateOrder("en-US"), "mdy");
  assert.equal(localeDateOrder("en-GB"), "dmy");
  assert.equal(localeDateOrder("de-DE"), "dmy");
  assert.equal(localeDateOrder("ja-JP"), "ymd");
  assert.equal(localeDateOrder("fr-CA"), "ymd");
});
