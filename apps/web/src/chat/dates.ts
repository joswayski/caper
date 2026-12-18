import { useSyncExternalStore } from "react";

const PARSED_DATES = new Map<string, { date: Date; dayKey: string; midnight: number }>();

export function parseTimestamp(value: string) {
  const cached = PARSED_DATES.get(value);
  if (cached) return cached;
  const date = new Date(value);
  const valid = !Number.isNaN(date.valueOf());
  const entry = valid
    ? {
        date,
        dayKey: `${date.getFullYear()}-${date.getMonth()}-${date.getDate()}`,
        midnight: new Date(date.getFullYear(), date.getMonth(), date.getDate()).valueOf(),
      }
    : { date, dayKey: "", midnight: NaN };
  if (PARSED_DATES.size >= 4096) PARSED_DATES.clear();
  PARSED_DATES.set(value, entry);
  return entry;
}

const FORMATTER_CACHE = new WeakMap<Formatter, Map<string, string>>();
const FULL_TIME_CACHE = new WeakMap<Formatter, WeakMap<Formatter, Map<string, string>>>();
const MESSAGE_TIME_CACHE = new WeakMap<
  Formatter,
  WeakMap<Formatter, { midnight: number; values: Map<string, string> }>
>();
const FORMAT_CACHE_LIMIT = 2048;

function cachedFormat(formatter: Formatter, key: string, date: Date): string {
  let map = FORMATTER_CACHE.get(formatter);
  if (!map) {
    map = new Map();
    FORMATTER_CACHE.set(formatter, map);
  }
  const hit = map.get(key);
  if (hit !== undefined) return hit;
  if (map.size >= FORMAT_CACHE_LIMIT) map.clear();
  const formatted = formatter.format(date);
  map.set(key, formatted);
  return formatted;
}

// Compare calendar days, not elapsed 24-hour periods (DST days vary in length).
export function dateDivider(value: string, previous?: string, formatter?: Formatter): string | undefined {
  const parsed = parseTimestamp(value);
  if (Number.isNaN(parsed.midnight)) return undefined;
  if (previous && parsed.dayKey === parseTimestamp(previous).dayKey) return undefined;
  if (!formatter) return dayFormatter().format(parsed.date);
  return cachedFormat(formatter, parsed.dayKey, parsed.date);
}

/** A timeline shares one across its rows: constructing a formatter costs far more than using it. */
export const dayFormatter = (order?: DateFormat) => dateFormatter({ dateStyle: "full" }, order);

let cachedNowDayExpires = 0;
let cachedNowMidnight = 0;

function currentMidnight(): number {
  const ts = Date.now();
  if (ts < cachedNowDayExpires) return cachedNowMidnight;
  const now = new Date(ts);
  cachedNowMidnight = new Date(now.getFullYear(), now.getMonth(), now.getDate()).valueOf();
  // Re-check at the next local midnight (or in 1 hour across DST transitions).
  cachedNowDayExpires = Math.min(cachedNowMidnight + 86_400_000, ts + 3_600_000);
  return cachedNowMidnight;
}

/**
 * A message header's time: "1:43 PM" today, "Yesterday at 1:43 PM", then
 * "11/28/26, 1:43 PM", so a row still says its day once its divider scrolls away.
 */
export function messageTime(value: string, time: Formatter, dateTime: Formatter, now?: Date): string {
  const parsed = parseTimestamp(value);
  if (Number.isNaN(parsed.midnight)) return "";
  const nowMidnight = now ? new Date(now.getFullYear(), now.getMonth(), now.getDate()).valueOf() : currentMidnight();
  let byDateTime = MESSAGE_TIME_CACHE.get(time);
  if (!byDateTime) {
    byDateTime = new WeakMap();
    MESSAGE_TIME_CACHE.set(time, byDateTime);
  }
  let entry = byDateTime.get(dateTime);
  if (!entry || entry.midnight !== nowMidnight) {
    entry = { midnight: nowMidnight, values: new Map() };
    byDateTime.set(dateTime, entry);
  }
  const hit = entry.values.get(value);
  if (hit !== undefined) return hit;
  // Round: a day across a DST change is 23 or 25 hours long.
  const days = Math.round((nowMidnight - parsed.midnight) / 86_400_000);
  const formatted =
    days <= 0
      ? cachedFormat(time, value, parsed.date)
      : days === 1
        ? `Yesterday at ${cachedFormat(time, value, parsed.date)}`
        : cachedFormat(dateTime, value, parsed.date);
  if (entry.values.size >= FORMAT_CACHE_LIMIT) entry.values.clear();
  entry.values.set(value, formatted);
  return formatted;
}

/** A message time's hover label: "Monday, November 30, 2026 at 12:04 AM", from the timeline's shared formatters. */
export function messageFullTime(value: string, day: Formatter, time: Formatter): string {
  const parsed = parseTimestamp(value);
  if (Number.isNaN(parsed.midnight)) return "";
  let byTime = FULL_TIME_CACHE.get(day);
  if (!byTime) {
    byTime = new WeakMap();
    FULL_TIME_CACHE.set(day, byTime);
  }
  let values = byTime.get(time);
  if (!values) {
    values = new Map();
    byTime.set(time, values);
  }
  const hit = values.get(value);
  if (hit !== undefined) return hit;
  const formatted = `${cachedFormat(day, parsed.dayKey, parsed.date)} at ${cachedFormat(time, value, parsed.date)}`;
  if (values.size >= FORMAT_CACHE_LIMIT) values.clear();
  values.set(value, formatted);
  return formatted;
}

export const messageDateTimeFormatter = (order?: DateFormat, clock?: TimeFormat) =>
  dateFormatter({ dateStyle: "short", timeStyle: "short" }, order, undefined, clock);

/** The reader's date order, a per-device choice under Settings → Appearance, the same on every client. */
export type DateFormat = "auto" | "mdy" | "dmy" | "ymd";
export const DATE_FORMATS: ReadonlyArray<{ id: DateFormat; label: string }> = [
  { id: "auto", label: "Automatic" },
  { id: "mdy", label: "Month/Day/Year" },
  { id: "dmy", label: "Day/Month/Year" },
  { id: "ymd", label: "Year-Month-Day" },
];
export const DATE_FORMAT_STORAGE_KEY = "caper.dateFormat.v1";

/** Settings' example date, December 31 this year: day and month can't be mistaken for each other. */
export const dateFormatSample = (now = new Date()) => new Date(now.getFullYear(), 11, 31);

/** The order Automatic resolves to: the locale's short date, by where its year, month and day fall. */
export function localeDateOrder(locale?: string): Exclude<DateFormat, "auto"> {
  const parts = new Intl.DateTimeFormat(locale, { dateStyle: "short" })
    .formatToParts(new Date(2026, 11, 31))
    .map((part) => part.type);
  const at = (type: Intl.DateTimeFormatPartTypes) => parts.indexOf(type);
  if (at("year") < at("month")) return "ymd";
  return at("day") < at("month") ? "dmy" : "mdy";
}
const DATE_FORMAT_EVENT = "caper:date-format";
let cachedDateFormat: DateFormat | undefined;
let dateFormatStorageFailed = false;
const dateFormatListeners = new Set<() => void>();

function readDateFormatFromStorage(): DateFormat {
  if (typeof window === "undefined") return "auto";
  try {
    const saved = window.localStorage.getItem(DATE_FORMAT_STORAGE_KEY);
    return DATE_FORMATS.some((format) => format.id === saved) ? (saved as DateFormat) : "auto";
  } catch {
    return cachedDateFormat ?? "auto";
  }
}

export function loadDateFormat(): DateFormat {
  if (typeof window === "undefined") return "auto";
  if (dateFormatListeners.size > 0 || dateFormatStorageFailed) {
    if (cachedDateFormat === undefined) cachedDateFormat = readDateFormatFromStorage();
    return cachedDateFormat;
  }
  return readDateFormatFromStorage();
}

function getDateFormatSnapshot(): DateFormat {
  if (typeof window === "undefined") return "auto";
  if (cachedDateFormat === undefined) cachedDateFormat = readDateFormatFromStorage();
  return cachedDateFormat;
}

const notifyDateFormat = () => {
  for (const listener of dateFormatListeners) listener();
};

const onDateFormatEvent = () => {
  const next = dateFormatStorageFailed ? (cachedDateFormat ?? "auto") : readDateFormatFromStorage();
  if (next === cachedDateFormat) return;
  cachedDateFormat = next;
  notifyDateFormat();
};

const onDateFormatStorage = (event: StorageEvent) => {
  if (event.key !== null && event.key !== DATE_FORMAT_STORAGE_KEY) return;
  const next = readDateFormatFromStorage();
  if (next === cachedDateFormat) return;
  cachedDateFormat = next;
  notifyDateFormat();
};

export function saveDateFormat(format: DateFormat) {
  let failed = false;
  try {
    if (format === "auto") window.localStorage.removeItem(DATE_FORMAT_STORAGE_KEY);
    else window.localStorage.setItem(DATE_FORMAT_STORAGE_KEY, format);
  } catch {
    // Private mode: the choice lasts until reload.
    failed = true;
  }
  dateFormatStorageFailed = failed;
  const prev = cachedDateFormat;
  if (dateFormatListeners.size > 0 || failed) cachedDateFormat = format;
  if (typeof window !== "undefined") {
    if (dateFormatListeners.size > 0 && prev !== format) notifyDateFormat();
    window.dispatchEvent(new Event(DATE_FORMAT_EVENT));
  }
}

function subscribeDateFormat(listener: () => void) {
  if (typeof window === "undefined") return () => {};
  if (dateFormatListeners.size === 0) {
    if (!dateFormatStorageFailed) cachedDateFormat = readDateFormatFromStorage();
    window.addEventListener(DATE_FORMAT_EVENT, onDateFormatEvent);
    window.addEventListener("storage", onDateFormatStorage);
  }
  dateFormatListeners.add(listener);
  return () => {
    dateFormatListeners.delete(listener);
    if (dateFormatListeners.size === 0) {
      window.removeEventListener(DATE_FORMAT_EVENT, onDateFormatEvent);
      window.removeEventListener("storage", onDateFormatStorage);
      if (!dateFormatStorageFailed) cachedDateFormat = undefined;
    }
  };
}

/** The saved date order, re-rendering when it changes here or in another tab. */
export const useDateFormat = () =>
  useSyncExternalStore(subscribeDateFormat, getDateFormatSnapshot, () => "auto" as const);

/** The reader's clock, a per-device choice under Settings → Appearance next to the date order. */
export type TimeFormat = "auto" | "12h" | "24h";
export const TIME_FORMATS: ReadonlyArray<{ id: TimeFormat; label: string }> = [
  { id: "auto", label: "Automatic" },
  { id: "12h", label: "12-hour" },
  { id: "24h", label: "24-hour" },
];
export const TIME_FORMAT_STORAGE_KEY = "caper.timeFormat.v1";
const TIME_FORMAT_EVENT = "caper:time-format";
let cachedTimeFormat: TimeFormat | undefined;
let timeFormatStorageFailed = false;
const timeFormatListeners = new Set<() => void>();

/** Settings' example time, 1:45 PM today: the afternoon shows which clock it is. */
export const timeFormatSample = (now = new Date()) =>
  new Date(now.getFullYear(), now.getMonth(), now.getDate(), 13, 45);

/** The clock Automatic resolves to: whether the locale's hours run past 12. */
export function localeTimeFormat(locale?: string): Exclude<TimeFormat, "auto"> {
  const cycle = new Intl.DateTimeFormat(locale, { hour: "numeric" }).resolvedOptions().hourCycle;
  return cycle === "h23" || cycle === "h24" ? "24h" : "12h";
}

function readTimeFormatFromStorage(): TimeFormat {
  if (typeof window === "undefined") return "auto";
  try {
    const saved = window.localStorage.getItem(TIME_FORMAT_STORAGE_KEY);
    return TIME_FORMATS.some((format) => format.id === saved) ? (saved as TimeFormat) : "auto";
  } catch {
    return cachedTimeFormat ?? "auto";
  }
}

export function loadTimeFormat(): TimeFormat {
  if (typeof window === "undefined") return "auto";
  if (timeFormatListeners.size > 0 || timeFormatStorageFailed) {
    if (cachedTimeFormat === undefined) cachedTimeFormat = readTimeFormatFromStorage();
    return cachedTimeFormat;
  }
  return readTimeFormatFromStorage();
}

function getTimeFormatSnapshot(): TimeFormat {
  if (typeof window === "undefined") return "auto";
  if (cachedTimeFormat === undefined) cachedTimeFormat = readTimeFormatFromStorage();
  return cachedTimeFormat;
}

const notifyTimeFormat = () => {
  for (const listener of timeFormatListeners) listener();
};

const onTimeFormatEvent = () => {
  const next = timeFormatStorageFailed ? (cachedTimeFormat ?? "auto") : readTimeFormatFromStorage();
  if (next === cachedTimeFormat) return;
  cachedTimeFormat = next;
  notifyTimeFormat();
};

const onTimeFormatStorage = (event: StorageEvent) => {
  if (event.key !== null && event.key !== TIME_FORMAT_STORAGE_KEY) return;
  const next = readTimeFormatFromStorage();
  if (next === cachedTimeFormat) return;
  cachedTimeFormat = next;
  notifyTimeFormat();
};

export function saveTimeFormat(format: TimeFormat) {
  let failed = false;
  try {
    if (format === "auto") window.localStorage.removeItem(TIME_FORMAT_STORAGE_KEY);
    else window.localStorage.setItem(TIME_FORMAT_STORAGE_KEY, format);
  } catch {
    // Private mode: the choice lasts until reload.
    failed = true;
  }
  timeFormatStorageFailed = failed;
  const prev = cachedTimeFormat;
  if (timeFormatListeners.size > 0 || failed) cachedTimeFormat = format;
  if (typeof window !== "undefined") {
    if (timeFormatListeners.size > 0 && prev !== format) notifyTimeFormat();
    window.dispatchEvent(new Event(TIME_FORMAT_EVENT));
  }
}

function subscribeTimeFormat(listener: () => void) {
  if (typeof window === "undefined") return () => {};
  if (timeFormatListeners.size === 0) {
    if (!timeFormatStorageFailed) cachedTimeFormat = readTimeFormatFromStorage();
    window.addEventListener(TIME_FORMAT_EVENT, onTimeFormatEvent);
    window.addEventListener("storage", onTimeFormatStorage);
  }
  timeFormatListeners.add(listener);
  return () => {
    timeFormatListeners.delete(listener);
    if (timeFormatListeners.size === 0) {
      window.removeEventListener(TIME_FORMAT_EVENT, onTimeFormatEvent);
      window.removeEventListener("storage", onTimeFormatStorage);
      if (!timeFormatStorageFailed) cachedTimeFormat = undefined;
    }
  };
}

/** The saved clock, re-rendering when it changes here or in another tab. */
export const useTimeFormat = () =>
  useSyncExternalStore(subscribeTimeFormat, getTimeFormatSnapshot, () => "auto" as const);

/**
 * Time-only options (`timeStyle` or `hour`, plus `second`) in the reader's clock. Automatic keeps them;
 * 12-hour reads "1:45 PM" and 24-hour "09:05" and "13:45", whatever the locale's own clock.
 */
export function clockOptions(
  options: Intl.DateTimeFormatOptions,
  clock: TimeFormat = loadTimeFormat(),
): Intl.DateTimeFormatOptions {
  if (clock === "auto" || !(options.timeStyle || options.hour)) return options;
  const { timeStyle: _timeStyle, hour: _hour, minute: _minute, hour12: _hour12, hourCycle: _cycle, ...rest } = options;
  return clock === "24h"
    ? { ...rest, hour: "2-digit", minute: "2-digit", hourCycle: "h23" }
    : { ...rest, hour: "numeric", minute: "2-digit", hourCycle: "h12" };
}

export type Formatter = { format(date: Date): string };

const formatterCache = new Map<string, Formatter>();
const MAX_FORMATTER_CACHE = 64;

/**
 * A formatter for `options` in the reader's date order and clock. Automatic is the locale's own format.
 * Otherwise numeric dates (`dateStyle: "short"` or `month: "numeric"`) read 11/28/26, 28/11/26 or
 * 2026-11-28, and written English dates put the day first only for Day/Month/Year ("28 Nov 2026").
 * Times follow `clockOptions`.
 */
export function dateFormatter(
  options: Intl.DateTimeFormatOptions,
  order: DateFormat = loadDateFormat(),
  locale?: string,
  clock: TimeFormat = loadTimeFormat(),
): Formatter {
  const key = `${order}|${clock}|${locale ?? ""}|${JSON.stringify(options)}`;
  const cached = formatterCache.get(key);
  if (cached) return cached;
  // `dateStyle` can't be combined with an explicit hour, so a chosen clock formats the time apart.
  let built: Formatter;
  if (order === "auto" && (clock === "auto" || !options.dateStyle || !options.timeStyle)) {
    built = new Intl.DateTimeFormat(locale, options.dateStyle ? options : clockOptions(options, clock));
  } else {
    const { timeStyle, hour, minute, second, hourCycle, ...dateOptions } = options;
    const time =
      timeStyle || hour
        ? new Intl.DateTimeFormat(
            locale,
            clockOptions(timeStyle ? { timeStyle, hourCycle } : { hour, minute, second, hourCycle }, clock),
          )
        : undefined;
    const day: Formatter =
      order === "auto"
        ? new Intl.DateTimeFormat(locale, dateOptions)
        : dateOptions.dateStyle === "short" || dateOptions.month === "numeric"
          ? { format: (date) => numericDate(date, order, dateOptions.dateStyle === "short") }
          : new Intl.DateTimeFormat(writtenLocale(order, locale), dateOptions);
    built = { format: (date) => (time ? `${day.format(date)}, ${time.format(date)}` : day.format(date)) };
  }
  if (formatterCache.size >= MAX_FORMATTER_CACHE) {
    const oldest = formatterCache.keys().next().value;
    if (oldest !== undefined) formatterCache.delete(oldest);
  }
  formatterCache.set(key, built);
  return built;
}

function numericDate(date: Date, order: Exclude<DateFormat, "auto">, shortYear: boolean) {
  const year = date.getFullYear();
  const month = date.getMonth() + 1;
  const day = date.getDate();
  const pad = (value: number) => String(value).padStart(2, "0");
  if (order === "ymd") return `${year}-${pad(month)}-${pad(day)}`;
  const shown = shortYear ? pad(year % 100) : String(year);
  return order === "mdy" ? `${month}/${day}/${shown}` : `${day}/${month}/${shown}`;
}

/** English varies its written order by region; other languages keep their own. */
function writtenLocale(order: Exclude<DateFormat, "auto">, locale?: string) {
  const resolved = new Intl.DateTimeFormat(locale).resolvedOptions().locale;
  if (new Intl.Locale(resolved).language !== "en") return locale;
  return order === "dmy" ? "en-GB" : "en-US";
}

/** A full date and time for tooltips and edit history, as `toLocaleString()` reads, in the reader's date order. */
export function fullTimestamp(value: string, order?: DateFormat, clock?: TimeFormat) {
  const date = new Date(value);
  if (Number.isNaN(date.valueOf())) return "";
  return dateFormatter(
    { year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "2-digit", second: "2-digit" },
    order,
    undefined,
    clock,
  ).format(date);
}
