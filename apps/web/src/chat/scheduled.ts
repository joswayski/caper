// Scheduled messages (docs/media.md, "Scheduled messages"): times picked in an
// IANA zone, the presets the Schedule menu offers, and the account's pending
// and failed scheduled messages, kept live from the profiles feed.
import { clockOptions } from "./dates.ts";
import type { ChatAttachment } from "./types.ts";

export type ScheduledStatus = "pending" | "sent" | "failed" | "canceled";

export interface ScheduledMessage {
  id: string;
  channelId: string;
  spaceId: string | null;
  conversationName: string;
  text: string;
  attachments: ChatAttachment[];
  suppressEmbeds: boolean;
  /** RFC 3339 UTC. */
  sendAt: string;
  /** The zone the time was picked in. */
  timeZone: string;
  status: ScheduledStatus;
  failure?: string;
  messageId?: string;
  /** A reply to this message; `authorName` is null once it is deleted. */
  replyTo?: { id: string; authorName: string | null };
  /** A forward of this message; `text` is its note. */
  forward?: { channelId: string; messageId: string; authorName: string | null };
}

export interface ConversationTimeZones {
  /** The other person of a one-to-one DM. */
  recipient: { name: string; timeZone: string | null; paused: boolean } | null;
  /** Everyone else who can read it, by zone, with one of them named. */
  zones: { timeZone: string; members: number; example?: string }[];
  unknown: number;
}

const STATUSES = new Set<ScheduledStatus>(["pending", "sent", "failed", "canceled"]);

/** A well-formed scheduled message from the API or `scheduled.updated`, else undefined. */
export function scheduledMessage(value: unknown): ScheduledMessage | undefined {
  if (!value || typeof value !== "object") return;
  const item = value as Partial<ScheduledMessage>;
  if (
    typeof item.id !== "string" ||
    typeof item.channelId !== "string" ||
    typeof item.text !== "string" ||
    typeof item.sendAt !== "string" ||
    Number.isNaN(Date.parse(item.sendAt)) ||
    typeof item.timeZone !== "string" ||
    !STATUSES.has(item.status as ScheduledStatus)
  )
    return;
  return {
    id: item.id,
    channelId: item.channelId,
    spaceId: typeof item.spaceId === "string" ? item.spaceId : null,
    conversationName: typeof item.conversationName === "string" ? item.conversationName : "",
    text: item.text,
    attachments: Array.isArray(item.attachments) ? item.attachments : [],
    suppressEmbeds: item.suppressEmbeds === true,
    sendAt: item.sendAt,
    timeZone: item.timeZone,
    status: item.status as ScheduledStatus,
    ...(typeof item.failure === "string" ? { failure: item.failure } : {}),
    ...(typeof item.messageId === "string" ? { messageId: item.messageId } : {}),
    ...(item.replyTo && typeof item.replyTo.id === "string"
      ? { replyTo: { id: item.replyTo.id, authorName: nameOrNull(item.replyTo.authorName) } }
      : {}),
    ...(item.forward && typeof item.forward.channelId === "string" && typeof item.forward.messageId === "string"
      ? {
          forward: {
            channelId: item.forward.channelId,
            messageId: item.forward.messageId,
            authorName: nameOrNull(item.forward.authorName),
          },
        }
      : {}),
  };
}

const nameOrNull = (value: unknown) => (typeof value === "string" && value ? value : null);

/** "Reply to Bob", "Forward of Bob's message", or nothing for a plain message. */
export function scheduledContext(item: ScheduledMessage) {
  if (item.forward) return item.forward.authorName ? `Forward of ${item.forward.authorName}’s message` : "Forward";
  if (item.replyTo) return item.replyTo.authorName ? `Reply to ${item.replyTo.authorName}` : "Reply";
}

export function conversationTimeZones(value: unknown): ConversationTimeZones {
  const body = (value ?? {}) as Partial<ConversationTimeZones>;
  const recipient =
    body.recipient && typeof body.recipient === "object" && typeof body.recipient.name === "string"
      ? {
          name: body.recipient.name,
          timeZone: typeof body.recipient.timeZone === "string" ? body.recipient.timeZone : null,
          paused: body.recipient.paused === true,
        }
      : null;
  const zones = Array.isArray(body.zones)
    ? body.zones
        .filter(
          (zone): zone is ConversationTimeZones["zones"][number] =>
            !!zone && typeof zone.timeZone === "string" && typeof zone.members === "number",
        )
        .map(({ timeZone, members, example }) => ({
          timeZone,
          members,
          ...(typeof example === "string" && example.trim() ? { example: example.trim() } : {}),
        }))
    : [];
  return { recipient, zones, unknown: typeof body.unknown === "number" ? body.unknown : 0 };
}

/** This device's IANA zone, if the platform reports one. */
export function deviceTimeZone(): string | undefined {
  const zone = new Intl.DateTimeFormat().resolvedOptions().timeZone;
  return zone && zone.includes("/") ? zone : zone === "UTC" ? "UTC" : undefined;
}

// --- Wall clocks in a zone ---------------------------------------------------

export interface WallClock {
  year: number;
  /** 1–12. */
  month: number;
  day: number;
  hour: number;
  minute: number;
}

const partFormatters = new Map<string, Intl.DateTimeFormat>();
function parts(at: number, zone: string): WallClock {
  let formatter = partFormatters.get(zone);
  if (!formatter) {
    formatter = new Intl.DateTimeFormat("en-US", {
      timeZone: zone,
      hourCycle: "h23",
      year: "numeric",
      month: "numeric",
      day: "numeric",
      hour: "numeric",
      minute: "numeric",
    });
    partFormatters.set(zone, formatter);
  }
  const value = (type: string) => Number(formatter.formatToParts(at).find((part) => part.type === type)?.value);
  return {
    year: value("year"),
    month: value("month"),
    day: value("day"),
    hour: value("hour"),
    minute: value("minute"),
  };
}

/** The wall clock in `zone` at `at` (milliseconds since the epoch). */
export const wallClock = (at: number, zone: string) => parts(at, zone);

/** `zone`'s UTC offset at `at`, in minutes east of UTC. */
export function offsetMinutes(at: number, zone: string) {
  const clock = parts(at, zone);
  const asUtc = Date.UTC(clock.year, clock.month - 1, clock.day, clock.hour, clock.minute);
  return Math.round((asUtc - Math.floor(at / 60_000) * 60_000) / 60_000);
}

/** The instant a wall clock in `zone` shows `clock`. A time skipped by a
 * daylight-saving jump moves forward by the jump, as clocks do; a repeated one
 * picks the first. */
export function zonedTime(clock: WallClock, zone: string) {
  const asUtc = Date.UTC(clock.year, clock.month - 1, clock.day, clock.hour, clock.minute);
  const before = offsetMinutes(asUtc - 86_400_000, zone);
  const after = offsetMinutes(asUtc + 86_400_000, zone);
  // Try the earlier offset first, so an hour shown twice resolves to its first.
  for (const offset of before >= after ? [before, after] : [after, before]) {
    const at = asUtc - offset * 60_000;
    const back = parts(at, zone);
    if (back.hour === clock.hour && back.minute === clock.minute && back.day === clock.day) return at;
  }
  // Skipped: read with the offset before the jump, landing after it.
  return asUtc - before * 60_000;
}

/** The calendar date `days` after `clock`'s date. */
function addDays(clock: WallClock, days: number): WallClock {
  const date = new Date(Date.UTC(clock.year, clock.month - 1, clock.day + days));
  return { ...clock, year: date.getUTCFullYear(), month: date.getUTCMonth() + 1, day: date.getUTCDate() };
}
const weekday = (clock: WallClock) => new Date(Date.UTC(clock.year, clock.month - 1, clock.day)).getUTCDay();

export interface SchedulePreset {
  label: string;
  at: number;
}

/** Up to three presets in `zone`: Later today at the first of 9:00 AM, 1:00 PM
 * and 6:00 PM at least an hour away; Tomorrow at 9:00 AM; and Monday at
 * 9:00 AM unless Monday is tomorrow ("Next Monday" on a Monday). */
export function schedulePresets(now: number, zone: string): SchedulePreset[] {
  const today = parts(now, zone);
  const at = (date: WallClock, hour: number) => zonedTime({ ...date, hour, minute: 0 }, zone);
  const presets: SchedulePreset[] = [];
  const later = [9, 13, 18].map((hour) => at(today, hour)).find((time) => time - now >= 3_600_000);
  if (later !== undefined) presets.push({ label: `Later today at ${clockTime(later, zone)}`, at: later });
  const tomorrow = addDays(today, 1);
  presets.push({ label: `Tomorrow at ${clockTime(at(tomorrow, 9), zone)}`, at: at(tomorrow, 9) });
  const untilMonday = (8 - weekday(today)) % 7 || 7;
  if (untilMonday !== 1) {
    const monday = at(addDays(today, untilMonday), 9);
    // On a Monday, the one a week away.
    const label = untilMonday === 7 ? "Next Monday" : "Monday";
    presets.push({ label: `${label} at ${clockTime(monday, zone)}`, at: monday });
  }
  return presets;
}

/** How many different UTC offsets `zones` have at `now`. */
export function offsetCount(zones: string[], now: number) {
  return new Set(zones.map((zone) => offsetMinutes(now, zone))).size;
}

/** How many distinct UTC offsets in `zones` differ from `viewer`'s offset at `now`. */
export function otherOffsetCount(zones: ConversationTimeZones["zones"], viewer: string, now: number) {
  const mine = offsetMinutes(now, viewer);
  const others = new Set<number>();
  for (const zone of zones) {
    const offset = offsetMinutes(now, zone.timeZone);
    if (offset !== mine) others.add(offset);
  }
  return others.size;
}

export interface ZoneExample {
  /** Full display name of one reader in this UTC offset (never chopped at spaces). */
  name: string;
  /** Total readers sharing this UTC offset. */
  members: number;
  timeZone: string;
}

/**
 * Up to `limit` groups of readers on other clocks than `viewer`'s, one per
 * UTC offset, the offsets with the most people first: "7:00 AM for Dr. Backwood"
 * gives a feel for who is asleep. Zones sharing an offset (New York and Toronto)
 * count as one.
 */
export function zoneExamples(
  zones: ConversationTimeZones["zones"],
  viewer: string,
  now: number,
  limit: number,
): ZoneExample[] {
  const mine = offsetMinutes(now, viewer);
  const groups = new Map<number, { members: number; example?: { name: string; timeZone: string } }>();
  for (const zone of zones) {
    const offset = offsetMinutes(now, zone.timeZone);
    if (offset === mine) continue;
    const group = groups.get(offset) ?? { members: 0 };
    group.members += zone.members;
    // Zones arrive largest first, so the first named one represents its offset.
    const trimmed = zone.example?.trim();
    if (!group.example && trimmed) group.example = { name: trimmed, timeZone: zone.timeZone };
    groups.set(offset, group);
  }
  return [...groups.entries()]
    .filter((entry): entry is [number, { members: number; example: { name: string; timeZone: string } }] =>
      Boolean(entry[1].example),
    )
    .sort(([a, x], [b, y]) => y.members - x.members || a - b)
    .slice(0, limit)
    .map(([, group]) => ({ name: group.example.name, members: group.members, timeZone: group.example.timeZone }));
}

/** "Dr. Backwood" for 1 person, "Dr. Backwood & 1 other" for 2, "Dr. Backwood & 3 others" for 4. */
export function exampleLabel(example: Pick<ZoneExample, "name" | "members">): string {
  const extra = example.members - 1;
  if (extra <= 0) return example.name;
  return `${example.name} & ${extra} ${extra === 1 ? "other" : "others"}`;
}

/** Local clock time in `targetZone` for `at`, adding its short weekday and date
 * when the calendar date differs from `referenceZone` (e.g. "Wed, Jan 20, 3:00 AM"). */
export function localTimeForOther(at: number, targetZone: string, referenceZone: string): string {
  const time = clockTime(at, targetZone);
  const a = parts(at, targetZone);
  const b = parts(at, referenceZone);
  if (a.year === b.year && a.month === b.month && a.day === b.day) return time;
  const day = new Intl.DateTimeFormat(undefined, {
    timeZone: targetZone,
    weekday: "short",
    month: "short",
    day: "numeric",
  }).format(at);
  return `${day}, ${time}`;
}

/** Calendar date comparison in days relative to `clock`. */
export function calendarDaysInMonth(year: number, month: number): number {
  return new Date(Date.UTC(year, month, 0)).getUTCDate();
}

/** Weekday (0 = Sun … 6 = Sat) of the first day of `year`/`month` (1–12). */
export function firstWeekdayOfMonth(year: number, month: number): number {
  return new Date(Date.UTC(year, month - 1, 1)).getUTCDay();
}

// --- Words ------------------------------------------------------------------

/** "9:00 AM" (or "09:00"), in the reader's chosen clock. */
export function clockTime(at: number, zone: string) {
  return new Intl.DateTimeFormat(
    undefined,
    clockOptions({ timeZone: zone, hour: "numeric", minute: "2-digit" }),
  ).format(at);
}

/** "Eastern Time" for "America/New_York", falling back to the zone's ID. */
export function zoneName(zone: string) {
  if (zone === "UTC" || zone === "Etc/UTC") return "UTC";
  for (const timeZoneName of ["longGeneric", "long"] as const) {
    try {
      const name = new Intl.DateTimeFormat(undefined, { timeZone: zone, timeZoneName })
        .formatToParts(Date.now())
        .find((part) => part.type === "timeZoneName")?.value;
      if (name) return name;
    } catch {
      /* An older engine without generic names. */
    }
  }
  return zone.replace(/_/g, " ");
}

/** "Today at 9:00 AM", "Tomorrow at …", "Friday at …" within a week, else "Dec 14 at …". */
export function scheduleWhen(at: number, zone: string, now = Date.now()) {
  const day = (clock: WallClock) => Date.UTC(clock.year, clock.month - 1, clock.day) / 86_400_000;
  const days = day(parts(at, zone)) - day(parts(now, zone));
  const time = clockTime(at, zone);
  if (days === 0) return `Today at ${time}`;
  if (days === 1) return `Tomorrow at ${time}`;
  if (days > 1 && days < 7)
    return `${new Intl.DateTimeFormat(undefined, { timeZone: zone, weekday: "long" }).format(at)} at ${time}`;
  const date = new Intl.DateTimeFormat(undefined, {
    timeZone: zone,
    month: "short",
    day: "numeric",
    ...(parts(at, zone).year === parts(now, zone).year ? {} : { year: "numeric" }),
  }).format(at);
  return `${date} at ${time}`;
}

/** `scheduleWhen` inside a sentence: "Scheduled for tomorrow at 9:00 AM." */
export const scheduleWhenInSentence = (at: number, zone: string, now = Date.now()) =>
  scheduleWhen(at, zone, now).replace(/^(Today|Tomorrow)\b/, (word) => word.toLowerCase());

// --- The account's scheduled messages -----------------------------------------

let scheduled: ScheduledMessage[] = [];
const listeners = new Set<() => void>();
const publish = (next: ScheduledMessage[]) => {
  scheduled = next.sort((a, b) => Date.parse(a.sendAt) - Date.parse(b.sendAt) || a.id.localeCompare(b.id));
  for (const listener of listeners) listener();
};
const listed = (item: ScheduledMessage) => item.status === "pending" || item.status === "failed";

export function subscribeScheduled(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}
export const getScheduled = () => scheduled;

/** Replaces the list with `GET /api/scheduled-messages`. */
export function loadScheduled(items: ScheduledMessage[]) {
  publish(items.filter(listed));
}

/** A `scheduled.updated` event or a change made here: sent and canceled ones leave. */
export function receiveScheduled(value: unknown) {
  const item = scheduledMessage(value);
  if (!item) return;
  const rest = scheduled.filter((existing) => existing.id !== item.id);
  publish(listed(item) ? [...rest, item] : rest);
}

/** Signing out forgets them. */
export function clearScheduled() {
  publish([]);
}
