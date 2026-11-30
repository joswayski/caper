import { useSyncExternalStore } from "react";

// Compare calendar days, not elapsed 24-hour periods (DST days vary in length).
export function dateDivider(value: string, previous?: string, formatter?: Formatter): string | undefined {
  const date = new Date(value);
  if (Number.isNaN(date.valueOf())) return undefined;
  if (previous && date.toDateString() === new Date(previous).toDateString()) return undefined;
  return (formatter ?? dayFormatter()).format(date);
}

/** A timeline shares one across its rows: constructing a formatter costs far more than using it. */
export const dayFormatter = (order?: DateFormat) => dateFormatter({ dateStyle: "full" }, order);

/**
 * A message header's time: "1:43 PM" today, "Yesterday at 1:43 PM", then
 * "11/28/26, 1:43 PM", so a row still says its day once its divider scrolls away.
 */
export function messageTime(value: string, time: Formatter, dateTime: Formatter, now = new Date()): string {
  const date = new Date(value);
  if (Number.isNaN(date.valueOf())) return "";
  const midnight = (day: Date) => new Date(day.getFullYear(), day.getMonth(), day.getDate()).valueOf();
  // Round: a day across a DST change is 23 or 25 hours long.
  const days = Math.round((midnight(now) - midnight(date)) / 86_400_000);
  if (days <= 0) return time.format(date);
  if (days === 1) return `Yesterday at ${time.format(date)}`;
  return dateTime.format(date);
}

/** A message time's hover label: "Monday, November 30, 2026 at 12:04 AM", from the timeline's shared formatters. */
export function messageFullTime(value: string, day: Formatter, time: Formatter): string {
  const date = new Date(value);
  return Number.isNaN(date.valueOf()) ? "" : `${day.format(date)} at ${time.format(date)}`;
}

export const messageDateTimeFormatter = (order?: DateFormat) =>
  dateFormatter({ dateStyle: "short", timeStyle: "short" }, order);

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

export function loadDateFormat(): DateFormat {
  if (typeof window === "undefined") return "auto";
  try {
    const saved = window.localStorage.getItem(DATE_FORMAT_STORAGE_KEY);
    return DATE_FORMATS.some((format) => format.id === saved) ? (saved as DateFormat) : "auto";
  } catch {
    return "auto";
  }
}

export function saveDateFormat(format: DateFormat) {
  try {
    if (format === "auto") window.localStorage.removeItem(DATE_FORMAT_STORAGE_KEY);
    else window.localStorage.setItem(DATE_FORMAT_STORAGE_KEY, format);
  } catch {
    // Private mode: the choice lasts until reload.
  }
  window.dispatchEvent(new Event(DATE_FORMAT_EVENT));
}

function subscribeDateFormat(listener: () => void) {
  const onStorage = (event: StorageEvent) => {
    if (event.key === DATE_FORMAT_STORAGE_KEY) listener();
  };
  window.addEventListener(DATE_FORMAT_EVENT, listener);
  window.addEventListener("storage", onStorage);
  return () => {
    window.removeEventListener(DATE_FORMAT_EVENT, listener);
    window.removeEventListener("storage", onStorage);
  };
}

/** The saved date order, re-rendering when it changes here or in another tab. */
export const useDateFormat = () => useSyncExternalStore(subscribeDateFormat, loadDateFormat, () => "auto" as const);

export type Formatter = { format(date: Date): string };

/**
 * A formatter for `options` in the reader's date order. Automatic is the locale's own format. Otherwise
 * numeric dates (`dateStyle: "short"` or `month: "numeric"`) read 11/28/26, 28/11/26 or 2026-11-28, and
 * written English dates put the day first only for Day/Month/Year ("28 Nov 2026"). The clock keeps
 * following the locale.
 */
export function dateFormatter(
  options: Intl.DateTimeFormatOptions,
  order: DateFormat = loadDateFormat(),
  locale?: string,
): Formatter {
  if (order === "auto") return new Intl.DateTimeFormat(locale, options);
  const { timeStyle, hour, minute, second, hourCycle, ...dateOptions } = options;
  const time =
    timeStyle || hour
      ? new Intl.DateTimeFormat(locale, timeStyle ? { timeStyle, hourCycle } : { hour, minute, second, hourCycle })
      : undefined;
  const day: Formatter =
    dateOptions.dateStyle === "short" || dateOptions.month === "numeric"
      ? { format: (date) => numericDate(date, order, dateOptions.dateStyle === "short") }
      : new Intl.DateTimeFormat(writtenLocale(order, locale), dateOptions);
  return { format: (date) => (time ? `${day.format(date)}, ${time.format(date)}` : day.format(date)) };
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
export function fullTimestamp(value: string, order?: DateFormat) {
  const date = new Date(value);
  if (Number.isNaN(date.valueOf())) return "";
  return dateFormatter(
    { year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "2-digit", second: "2-digit" },
    order,
  ).format(date);
}
