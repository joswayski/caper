// Compare calendar days, not elapsed 24-hour periods (DST days vary in length).
export function dateDivider(value: string, previous?: string, formatter?: Intl.DateTimeFormat): string | undefined {
  const date = new Date(value);
  if (Number.isNaN(date.valueOf())) return undefined;
  if (previous && date.toDateString() === new Date(previous).toDateString()) return undefined;
  return (formatter ?? dayFormatter()).format(date);
}

/** A timeline shares one across its rows: constructing a formatter costs far more than using it. */
export const dayFormatter = () => new Intl.DateTimeFormat(undefined, { dateStyle: "full" });

/**
 * A message header's time: "1:43 PM" today, "Yesterday at 1:43 PM", then
 * "11/28/26, 1:43 PM", so a row still says its day once its divider scrolls away.
 */
export function messageTime(
  value: string,
  time: Intl.DateTimeFormat,
  dateTime: Intl.DateTimeFormat,
  now = new Date(),
): string {
  const date = new Date(value);
  if (Number.isNaN(date.valueOf())) return "";
  const midnight = (day: Date) => new Date(day.getFullYear(), day.getMonth(), day.getDate()).valueOf();
  // Round: a day across a DST change is 23 or 25 hours long.
  const days = Math.round((midnight(now) - midnight(date)) / 86_400_000);
  if (days <= 0) return time.format(date);
  if (days === 1) return `Yesterday at ${time.format(date)}`;
  return dateTime.format(date);
}

export const messageDateTimeFormatter = () =>
  new Intl.DateTimeFormat(undefined, { dateStyle: "short", timeStyle: "short" });
