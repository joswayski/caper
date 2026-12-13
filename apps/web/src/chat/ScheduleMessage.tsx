// The Schedule message button, its date and time dialog and the bar of a
// conversation's scheduled messages (docs/media.md, "Scheduled messages").
import { useEffect, useMemo, useRef, useState, useSyncExternalStore, type KeyboardEvent, type RefObject } from "react";
import { createPortal } from "react-dom";
import { CalendarClock, ChevronDown, ChevronLeft, ChevronRight, Pencil, Trash2, X } from "lucide-react";
import { useBackdropDismiss } from "../components/dialogBackdrop";
import { dialogKeyDown } from "../components/dialogKeyboard";
import {
  cancelScheduledMessage,
  editScheduledMessage,
  getConversationTimeZones,
  rescheduleMessage,
} from "../spaces/client.ts";
import { localeTimeFormat, useTimeFormat } from "./dates.ts";
import LinkedText from "./LinkedText.tsx";
import {
  calendarDaysInMonth,
  clockTime,
  dayHint,
  deviceTimeZone,
  exampleLabel,
  firstWeekdayOfMonth,
  getScheduled,
  localTimeForOther,
  offsetMinutes,
  otherOffsetCount,
  nextHour,
  receiveScheduled,
  scheduleWhen,
  scheduleWhenInSentence,
  subscribeScheduled,
  scheduledContext,
  wallClock,
  zoneExamples,
  zonedTime,
  zoneName,
  type ConversationTimeZones,
  type ScheduledMessage,
  type ZoneExample,
} from "./scheduled.ts";

const MAX_AHEAD_MS = 365 * 86_400_000;
const myZone = () => deviceTimeZone() ?? "UTC";
const WEEKDAYS = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"] as const;
const MAX_DIALOG_EXAMPLES = 5;

// One lookup per conversation a minute: zones change rarely.
const MAX_ZONE_LOOKUPS = 64;
const zoneLookups = new Map<string, { at: number; value: Promise<ConversationTimeZones> }>();
function lookupZones(channelId: string) {
  const now = Date.now();
  const cached = zoneLookups.get(channelId);
  if (cached && now - cached.at < 60_000) return cached.value;
  if (cached) zoneLookups.delete(channelId);
  if (zoneLookups.size >= MAX_ZONE_LOOKUPS) {
    for (const [key, entry] of zoneLookups) {
      if (now - entry.at >= 60_000) zoneLookups.delete(key);
    }
    while (zoneLookups.size >= MAX_ZONE_LOOKUPS) {
      const oldest = zoneLookups.keys().next().value;
      if (oldest === undefined) break;
      zoneLookups.delete(oldest);
    }
  }
  const value = getConversationTimeZones(channelId);
  zoneLookups.set(channelId, { at: now, value });
  value.catch(() => zoneLookups.delete(channelId));
  return value;
}

/** Who a scheduled message here reaches: a DM recipient on another clock,
 * or readers on other clocks than yours in a channel or group DM. */
export interface ScheduleAudience {
  recipient?: { name: string; timeZone: string };
  /** Distinct UTC offsets among other readers that differ from yours. */
  otherZones: number;
  /** In a channel or group DM: groups of readers on other clocks, busiest first. */
  examples: ZoneExample[];
  /** A DM recipient with Do Not Disturb on, by display name. */
  paused?: string;
}

function useAudience(channelId: string | undefined, active: boolean): ScheduleAudience {
  const [zones, setZones] = useState<{ channelId: string; value: ConversationTimeZones }>();
  useEffect(() => {
    if (!active || !channelId) return;
    let live = true;
    lookupZones(channelId)
      .then((value) => live && setZones({ channelId, value }))
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [channelId, active]);
  return useMemo(() => {
    const info = zones?.channelId === channelId ? zones?.value : undefined;
    if (!info) return { otherZones: 0, examples: [] };
    const now = Date.now();
    const mine = myZone();
    const theirs = info.recipient?.timeZone;
    if (info.recipient) {
      const name = info.recipient.name.trim();
      const paused = info.recipient.paused && name ? { paused: name } : {};
      return theirs && offsetMinutes(now, theirs) !== offsetMinutes(now, mine)
        ? { recipient: { name, timeZone: theirs }, otherZones: 1, examples: [], ...paused }
        : { otherZones: 0, examples: [], ...paused };
    }
    return {
      otherZones: otherOffsetCount(info.zones, mine, now),
      examples: zoneExamples(info.zones, mine, now, MAX_DIALOG_EXAMPLES),
    };
  }, [zones, channelId]);
}

/** "It’s 3:12 PM for Bob" and the Your time / Bob’s time switch. */
function RecipientClock({
  audience,
  theirs,
  onTheirs,
}: {
  audience: ScheduleAudience;
  theirs: boolean;
  onTheirs: (theirs: boolean) => void;
}) {
  const recipient = audience.recipient;
  if (!recipient) return null;
  return (
    <div className="chat-schedule-recipient">
      <p>
        It’s {clockTime(Date.now(), recipient.timeZone)} for {recipient.name}
      </p>
      <div className="chat-schedule-switch" role="radiogroup" aria-label="Pick times in">
        {[false, true].map((value) => (
          <button
            key={String(value)}
            type="button"
            role="radio"
            aria-checked={theirs === value}
            onClick={() => onTheirs(value)}
          >
            {value ? `${recipient.name}’s time` : "Your time"}
          </button>
        ))}
      </div>
    </div>
  );
}

/** Local delivery times card inside the custom-time dialog. */
function LocalTimesCard({
  at,
  audience,
  theirs,
  referenceZone,
}: {
  at: number;
  audience: ScheduleAudience;
  theirs: boolean;
  referenceZone: string;
}) {
  if (audience.recipient) {
    const label = theirs ? "Your time" : audience.recipient.name;
    const targetZone = theirs ? myZone() : audience.recipient.timeZone;
    return (
      <div className="chat-schedule-locals">
        <div className="chat-schedule-locals-head">
          <span>{theirs ? "Your local time" : "Their local time"}</span>
        </div>
        <ul>
          <li>
            <span className="chat-schedule-local-name">{label}</span>
            <span className="chat-schedule-local-time">{localTimeForOther(at, targetZone, referenceZone)}</span>
          </li>
        </ul>
      </div>
    );
  }
  if (audience.examples.length === 0) {
    return audience.otherZones > 0 ? (
      <p className="chat-schedule-spread">
        Reaches {audience.otherZones} other {audience.otherZones === 1 ? "time zone" : "time zones"}
      </p>
    ) : null;
  }
  const extraZones = Math.max(0, audience.otherZones - audience.examples.length);
  return (
    <div className="chat-schedule-locals">
      <div className="chat-schedule-locals-head">
        <span>Local time for others</span>
        {audience.otherZones >= 2 && (
          <span className="chat-schedule-locals-count">{audience.otherZones} other time zones</span>
        )}
      </div>
      <ul>
        {audience.examples.map((example) => (
          <li key={example.timeZone}>
            <span className="chat-schedule-local-name">{exampleLabel(example)}</span>
            <span className="chat-schedule-local-time">{localTimeForOther(at, example.timeZone, referenceZone)}</span>
          </li>
        ))}
      </ul>
      {extraZones > 0 && (
        <p className="chat-schedule-locals-more">
          +{extraZones} more {extraZones === 1 ? "time zone" : "time zones"}
        </p>
      )}
    </div>
  );
}

/** Controlled schedule date/time modal, used by both `+ → Schedule message` and `ScheduleButton`. */
export function ScheduleDialogModal({
  open,
  channelId,
  onClose,
  onSchedule,
}: {
  open: boolean;
  channelId?: string;
  onClose: () => void;
  onSchedule: (at: number, timeZone: string) => Promise<void>;
}) {
  const [theirs, setTheirs] = useState(false);
  const audience = useAudience(channelId, open);
  if (!open) return null;
  return createPortal(
    <ScheduleDialog
      audience={audience}
      theirs={theirs}
      onTheirs={setTheirs}
      confirm="Schedule message"
      onClose={onClose}
      onSchedule={onSchedule}
    />,
    document.body,
  );
}

/** The clock button beside Forward: it opens the date and time dialog. */
export function ScheduleButton({
  channelId,
  disabled,
  title = "Schedule message",
  onSchedule,
  returnFocus,
}: {
  channelId?: string;
  disabled?: boolean;
  title?: string;
  onSchedule: (at: number, timeZone: string) => Promise<void>;
  returnFocus?: RefObject<HTMLElement | null>;
}) {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  return (
    <>
      <button
        ref={button}
        type="button"
        className="chat-composer-tool chat-composer-schedule"
        aria-label="Schedule message"
        title={title}
        aria-haspopup="dialog"
        disabled={disabled}
        onMouseDown={(event) => event.preventDefault()}
        onClick={() => setOpen(true)}
      >
        <CalendarClock size={18} aria-hidden="true" />
      </button>
      {/* Outside the composer's form: a dialog's fields must never submit the message. */}
      <ScheduleDialogModal
        open={open}
        channelId={channelId}
        onClose={() => {
          setOpen(false);
          (returnFocus?.current ?? button.current)?.focus();
        }}
        onSchedule={onSchedule}
      />
    </>
  );
}

interface DayParts {
  year: number;
  month: number;
  day: number;
}

const pad = (value: number) => String(value).padStart(2, "0");
const dayKey = (d: DayParts) => d.year * 10000 + d.month * 100 + d.day;
const monthKey = (year: number, month: number) => year * 12 + (month - 1);
const shiftMonth = (year: number, month: number, delta: number) => {
  const total = monthKey(year, month) + delta;
  return { year: Math.floor(total / 12), month: (total % 12) + 1 };
};
const shiftDay = (d: DayParts, delta: number): DayParts => {
  const date = new Date(Date.UTC(d.year, d.month - 1, d.day + delta));
  return { year: date.getUTCFullYear(), month: date.getUTCMonth() + 1, day: date.getUTCDate() };
};

/** Inline month calendar styled with Caper's Obsidian/Paper tokens. */
function ScheduleCalendar({
  selected,
  minDay,
  maxDay,
  today,
  onSelect,
}: {
  selected: DayParts;
  minDay: DayParts;
  maxDay: DayParts;
  today: DayParts;
  onSelect: (day: DayParts) => void;
}) {
  const [view, setView] = useState(() => ({ year: selected.year, month: selected.month }));
  useEffect(() => {
    setView((current) =>
      current.year === selected.year && current.month === selected.month
        ? current
        : { year: selected.year, month: selected.month },
    );
  }, [selected.year, selected.month]);

  const minMonth = monthKey(minDay.year, minDay.month);
  const maxMonth = monthKey(maxDay.year, maxDay.month);
  const currentMonth = monthKey(view.year, view.month);
  const canPrev = currentMonth > minMonth;
  const canNext = currentMonth < maxMonth;
  const viewingTodayMonth = view.year === today.year && view.month === today.month;

  const monthLabel = useMemo(
    () =>
      new Intl.DateTimeFormat(undefined, { month: "long", year: "numeric", timeZone: "UTC" }).format(
        new Date(Date.UTC(view.year, view.month - 1, 15)),
      ),
    [view.year, view.month],
  );

  const cells = useMemo(() => {
    const startWeekday = firstWeekdayOfMonth(view.year, view.month);
    const daysInCurrent = calendarDaysInMonth(view.year, view.month);
    const prev = shiftMonth(view.year, view.month, -1);
    const daysInPrev = calendarDaysInMonth(prev.year, prev.month);
    const next = shiftMonth(view.year, view.month, 1);
    const list: { day: DayParts; outside: boolean }[] = [];
    for (let i = startWeekday - 1; i >= 0; i--) {
      list.push({ day: { year: prev.year, month: prev.month, day: daysInPrev - i }, outside: true });
    }
    for (let d = 1; d <= daysInCurrent; d++) {
      list.push({ day: { year: view.year, month: view.month, day: d }, outside: false });
    }
    let trailing = 1;
    while (list.length < 42) {
      list.push({ day: { year: next.year, month: next.month, day: trailing++ }, outside: true });
    }
    return list;
  }, [view.year, view.month]);

  const minK = dayKey(minDay);
  const maxK = dayKey(maxDay);
  const selectedK = dayKey(selected);
  const todayK = dayKey(today);

  const moveSelection = (delta: number) => {
    const next = shiftDay(selected, delta);
    const k = dayKey(next);
    if (k < minK || k > maxK) return;
    onSelect(next);
    setView({ year: next.year, month: next.month });
  };

  return (
    <div className="chat-schedule-calendar">
      <div className="chat-schedule-cal-bar">
        <span className="chat-schedule-cal-month" aria-live="polite">
          {monthLabel}
        </span>
        <div className="chat-schedule-cal-nav">
          {!viewingTodayMonth && (
            <button
              type="button"
              className="chat-schedule-cal-today"
              onClick={() => {
                setView({ year: today.year, month: today.month });
                onSelect(today);
              }}
            >
              Today
            </button>
          )}
          <button
            type="button"
            className="chat-schedule-cal-step"
            aria-label="Previous month"
            disabled={!canPrev}
            onClick={() => setView((v) => shiftMonth(v.year, v.month, -1))}
          >
            <ChevronLeft size={15} aria-hidden="true" />
          </button>
          <button
            type="button"
            className="chat-schedule-cal-step"
            aria-label="Next month"
            disabled={!canNext}
            onClick={() => setView((v) => shiftMonth(v.year, v.month, 1))}
          >
            <ChevronRight size={15} aria-hidden="true" />
          </button>
        </div>
      </div>
      <div className="chat-schedule-cal-weekdays" aria-hidden="true">
        {WEEKDAYS.map((weekday) => (
          <span key={weekday}>{weekday}</span>
        ))}
      </div>
      <div
        className="chat-schedule-cal-grid"
        role="grid"
        aria-label="Choose a date"
        onKeyDown={(event) => {
          if (event.key === "ArrowLeft") {
            event.preventDefault();
            moveSelection(-1);
          } else if (event.key === "ArrowRight") {
            event.preventDefault();
            moveSelection(1);
          } else if (event.key === "ArrowUp") {
            event.preventDefault();
            moveSelection(-7);
          } else if (event.key === "ArrowDown") {
            event.preventDefault();
            moveSelection(7);
          }
        }}
      >
        {cells.map(({ day, outside }) => {
          const k = dayKey(day);
          const disabled = k < minK || k > maxK;
          const isSelected = k === selectedK;
          const isToday = k === todayK;
          return (
            <button
              key={k}
              type="button"
              className="chat-schedule-cal-day"
              data-outside={outside || undefined}
              data-today={isToday || undefined}
              aria-current={isToday ? "date" : undefined}
              data-selected={isSelected || undefined}
              aria-pressed={isSelected}
              aria-label={`${day.year}-${pad(day.month)}-${pad(day.day)}`}
              disabled={disabled}
              onClick={() => {
                onSelect(day);
                if (outside) setView({ year: day.year, month: day.month });
              }}
            >
              <span>{day.day}</span>
            </button>
          );
        })}
      </div>
    </div>
  );
}

/** Custom time (and Reschedule): an inline calendar and centered time inputs. */
export function ScheduleDialog({
  audience,
  theirs,
  onTheirs,
  initial,
  confirm,
  onClose,
  onSchedule,
}: {
  audience: ScheduleAudience;
  theirs: boolean;
  onTheirs: (theirs: boolean) => void;
  initial?: number;
  confirm: string;
  onClose: () => void;
  onSchedule: (at: number, timeZone: string) => Promise<void>;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const timeFormat = useTimeFormat();
  const is24h = (timeFormat === "auto" ? localeTimeFormat() : timeFormat) === "24h";
  const zone = theirs && audience.recipient ? audience.recipient.timeZone : myZone();
  const [now] = useState(() => Date.now());
  const start = useMemo(() => initial ?? nextHour(now, zone), []);
  const startClock = useMemo(() => wallClock(start, zone), [start, zone]);
  const [day, setDay] = useState<DayParts>(() => ({
    year: startClock.year,
    month: startClock.month,
    day: startClock.day,
  }));
  const [hour, setHour] = useState(() => startClock.hour);
  const [minute, setMinute] = useState(() => startClock.minute);
  const [hourDraft, setHourDraft] = useState<string | null>(null);
  const [minuteDraft, setMinuteDraft] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string>();
  const backdrop = useBackdropDismiss(onClose, !saving);
  useEffect(() => {
    dialog.current?.showModal();
    // The box takes focus, not the close button: opened from the composer,
    // the composer's keyboard focus ring would otherwise carry over onto it.
    dialog.current?.focus();
  }, []);

  // Switching clocks keeps the moment and shows it on the new clock.
  const shownZone = useRef(zone);
  const at = useMemo(
    () => zonedTime({ year: day.year, month: day.month, day: day.day, hour, minute }, shownZone.current),
    [day.year, day.month, day.day, hour, minute, zone],
  );
  useEffect(() => {
    if (shownZone.current === zone) return;
    const moment = zonedTime({ year: day.year, month: day.month, day: day.day, hour, minute }, shownZone.current);
    shownZone.current = zone;
    const next = wallClock(moment, zone);
    setDay({ year: next.year, month: next.month, day: next.day });
    setHour(next.hour);
    setMinute(next.minute);
    setHourDraft(null);
    setMinuteDraft(null);
  }, [zone]);

  // A time that has passed (after picking a day, leaving a field or stepping
  // a value) becomes the next whole hour; typing waits until the field is left.
  const snapToNextHour = () => {
    const next = wallClock(nextHour(Date.now(), zone), zone);
    setDay({ year: next.year, month: next.month, day: next.day });
    setHour(next.hour);
    setMinute(next.minute);
  };
  useEffect(() => {
    if (hourDraft === null && minuteDraft === null && at <= Date.now()) snapToNextHour();
  }, [at, hourDraft, minuteDraft]);

  const today = useMemo(() => {
    const c = wallClock(now, zone);
    return { year: c.year, month: c.month, day: c.day };
  }, [now, zone]);
  const maxDay = useMemo(() => {
    const c = wallClock(now + MAX_AHEAD_MS, zone);
    return { year: c.year, month: c.month, day: c.day };
  }, [now, zone]);

  const isPm = hour >= 12;
  // Every AM time today has passed once it is afternoon.
  const morningPassed = dayKey(day) === dayKey(today) && wallClock(Date.now(), zone).hour >= 12;
  const shownHour = is24h ? pad(hour) : String(hour % 12 || 12);
  const shownMinute = pad(minute);

  const commitHour = (raw: string) => {
    const digits = raw.replace(/\D/g, "");
    if (digits) {
      const parsed = Number(digits);
      if (is24h) {
        setHour(Math.min(23, Math.max(0, parsed)));
      } else {
        const h12 = Math.min(12, Math.max(1, parsed));
        setHour((h12 % 12) + (isPm ? 12 : 0));
      }
      setError(undefined);
    }
    setHourDraft(null);
  };

  const commitMinute = (raw: string) => {
    const digits = raw.replace(/\D/g, "");
    if (digits) {
      setMinute(Math.min(59, Math.max(0, Number(digits))));
      setError(undefined);
    }
    setMinuteDraft(null);
  };

  const stepHour = (delta: number) => {
    setHour((current) => (current + delta + 24) % 24);
    setHourDraft(null);
    setError(undefined);
  };

  const stepMinute = (delta: number) => {
    setMinute((current) => (current + delta + 60) % 60);
    setMinuteDraft(null);
    setError(undefined);
  };

  const submit = async () => {
    if (saving) return;
    if (at <= Date.now()) {
      snapToNextHour();
      return setError("That time has passed. Pick another.");
    }
    if (at > Date.now() + MAX_AHEAD_MS) return setError("Schedule up to a year ahead.");
    setSaving(true);
    setError(undefined);
    try {
      await onSchedule(at, zone);
      onClose();
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Couldn’t schedule the message. Try again.");
      setSaving(false);
    }
  };

  const submitOnEnter = (event: KeyboardEvent<HTMLElement>) => {
    if (event.key !== "Enter") return;
    event.preventDefault();
    event.stopPropagation();
    void submit();
  };

  return (
    <dialog
      ref={dialog}
      className="chat-edit-dialog chat-schedule-dialog"
      tabIndex={-1}
      aria-labelledby="chat-schedule-heading"
      onKeyDown={dialogKeyDown}
      {...backdrop}
      // Safari doesn't focus a clicked button, so a field would keep its
      // focus ring (and its uncommitted draft) after clicking elsewhere.
      onPointerDown={(event) => {
        backdrop.onPointerDown(event);
        const active = document.activeElement;
        if (active instanceof HTMLInputElement && active !== event.target && dialog.current?.contains(active))
          active.blur();
      }}
      onCancel={(event) => {
        event.preventDefault();
        if (!saving) onClose();
      }}
    >
      <header>
        <h2 id="chat-schedule-heading">{confirm === "Reschedule" ? "Reschedule message" : "Schedule message"}</h2>
        <button
          type="button"
          className="chat-schedule-close"
          aria-label="Close"
          title="Close"
          disabled={saving}
          onClick={onClose}
        >
          <X size={18} aria-hidden="true" />
        </button>
      </header>
      <RecipientClock audience={audience} theirs={theirs} onTheirs={onTheirs} />
      <ScheduleCalendar
        selected={day}
        minDay={today}
        maxDay={maxDay}
        today={today}
        onSelect={(next) => {
          setDay(next);
          setError(undefined);
        }}
      />
      <div className="chat-schedule-time-row" onKeyDown={submitOnEnter}>
        <span className="chat-schedule-time-label">
          Time
          <small aria-live="polite">{dayHint(day, today)}</small>
        </span>
        <div className="chat-schedule-time-controls">
          <input
            type="text"
            inputMode="numeric"
            aria-label="Hour"
            className="chat-schedule-time-input"
            maxLength={2}
            value={hourDraft ?? shownHour}
            onFocus={(event) => {
              setHourDraft(shownHour);
              event.currentTarget.select();
            }}
            onChange={(event) => {
              const digits = event.target.value.replace(/\D/g, "").slice(0, 2);
              setHourDraft(digits);
              if (digits.length > 0) {
                const parsed = Number(digits);
                if (is24h && parsed >= 0 && parsed <= 23) {
                  setHour(parsed);
                  setError(undefined);
                } else if (!is24h && parsed >= 1 && parsed <= 12) {
                  setHour((parsed % 12) + (isPm ? 12 : 0));
                  setError(undefined);
                }
              }
            }}
            onBlur={() => commitHour(hourDraft ?? shownHour)}
            onKeyDown={(event) => {
              if (event.key === "ArrowUp") {
                event.preventDefault();
                stepHour(1);
              } else if (event.key === "ArrowDown") {
                event.preventDefault();
                stepHour(-1);
              }
            }}
          />
          <span className="chat-schedule-time-colon" aria-hidden="true">
            :
          </span>
          <input
            type="text"
            inputMode="numeric"
            aria-label="Minute"
            className="chat-schedule-time-input"
            maxLength={2}
            value={minuteDraft ?? shownMinute}
            onFocus={(event) => {
              setMinuteDraft(shownMinute);
              event.currentTarget.select();
            }}
            onChange={(event) => {
              const digits = event.target.value.replace(/\D/g, "").slice(0, 2);
              setMinuteDraft(digits);
              if (digits.length > 0) {
                const parsed = Number(digits);
                if (parsed >= 0 && parsed <= 59) {
                  setMinute(parsed);
                  setError(undefined);
                }
              }
            }}
            onBlur={() => commitMinute(minuteDraft ?? shownMinute)}
            onKeyDown={(event) => {
              if (event.key === "ArrowUp") {
                event.preventDefault();
                stepMinute(1);
              } else if (event.key === "ArrowDown") {
                event.preventDefault();
                stepMinute(-1);
              }
            }}
          />
          {!is24h && (
            <div className="chat-schedule-ampm" role="radiogroup" aria-label="AM or PM">
              {(["AM", "PM"] as const).map((period) => {
                const checked = period === "PM" ? isPm : !isPm;
                return (
                  <button
                    key={period}
                    type="button"
                    role="radio"
                    aria-checked={checked}
                    disabled={period === "AM" && morningPassed}
                    onClick={() => {
                      const nextPm = period === "PM";
                      if (nextPm !== isPm) {
                        setHour((current) => (current + 12) % 24);
                        setError(undefined);
                      }
                    }}
                  >
                    {period}
                  </button>
                );
              })}
            </div>
          )}
        </div>
      </div>
      <LocalTimesCard at={at} audience={audience} theirs={theirs} referenceZone={zone} />
      {error && (
        <p role="alert" className="chat-action-error">
          {error}
        </p>
      )}
      <div className="chat-edit-buttons">
        <button type="button" disabled={saving} onClick={onClose}>
          Cancel
        </button>
        <button type="button" className="chat-edit-save" disabled={saving} onClick={() => void submit()}>
          {saving ? "Scheduling…" : confirm}
        </button>
      </div>
    </dialog>
  );
}

function useConversationScheduled(channelId: string | undefined) {
  const all = useSyncExternalStore(subscribeScheduled, getScheduled, getScheduled);
  return useMemo(() => all.filter((item) => item.channelId === channelId), [all, channelId]);
}

/** Above the composer: this conversation's scheduled messages and their actions. */
export function ScheduledBar({ channelId }: { channelId?: string }) {
  const items = useConversationScheduled(channelId);
  const [open, setOpen] = useState(true);
  const [busy, setBusy] = useState<string>();
  const [error, setError] = useState<string>();
  const [editing, setEditing] = useState<{ id: string; text: string }>();
  const [rescheduling, setRescheduling] = useState<ScheduledMessage>();
  const [deleting, setDeleting] = useState<ScheduledMessage>();
  const [sending, setSending] = useState<ScheduledMessage>();
  const [theirs, setTheirs] = useState(false);
  const audience = useAudience(channelId, items.length > 0);
  // A message just scheduled shows in the list, even one you had collapsed.
  const count = useRef(items.length);
  useEffect(() => {
    if (items.length > count.current) setOpen(true);
    count.current = items.length;
  }, [items.length]);
  if (!items.length) return null;
  const failed = items.some((item) => item.status === "failed");
  const mine = myZone();
  const run = async (item: ScheduledMessage, action: () => Promise<ScheduledMessage>) => {
    setBusy(item.id);
    setError(undefined);
    try {
      receiveScheduled(await action());
      return true;
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "That didn’t work. Try again.");
      return false;
    } finally {
      setBusy(undefined);
    }
  };
  const sendNow = (item: ScheduledMessage) => rescheduleMessage(item.id, Date.now(), mine);
  const save = async (item: ScheduledMessage, text: string) => {
    if (text === item.text || (await run(item, () => editScheduledMessage(item.id, text)))) setEditing(undefined);
  };
  const summary =
    items.length === 1
      ? `1 scheduled message · ${items[0].status === "failed" ? "Not sent" : scheduleWhen(Date.parse(items[0].sendAt), mine)}`
      : `${items.length} scheduled messages${failed ? " · Not sent" : ""}`;
  return (
    <div className="chat-scheduled" data-failed={failed || undefined}>
      <button
        type="button"
        className="chat-scheduled-summary"
        aria-expanded={open}
        aria-controls="chat-scheduled-list"
        onClick={() => setOpen(!open)}
      >
        <CalendarClock size={15} aria-hidden="true" />
        <span>{summary}</span>
        <ChevronDown size={15} aria-hidden="true" data-open={open || undefined} />
      </button>
      {open && (
        <ul id="chat-scheduled-list" className="chat-scheduled-list">
          {items.map((item) => {
            const at = Date.parse(item.sendAt);
            const files = item.attachments.length;
            const context = scheduledContext(item);
            const text = item.text.trim();
            const filesNote = files ? `${files} ${files === 1 ? "file" : "files"}` : "";
            const picked =
              offsetMinutes(at, item.timeZone) !== offsetMinutes(at, mine)
                ? ` · ${clockTime(at, item.timeZone)} ${zoneName(item.timeZone)}`
                : "";
            const draft = editing?.id === item.id ? editing : undefined;
            return (
              <li key={item.id} data-failed={item.status === "failed" || undefined}>
                {context && <p className="chat-scheduled-context">{context}</p>}
                {draft ? (
                  <textarea
                    className="chat-scheduled-editor"
                    aria-label="Scheduled message"
                    autoFocus
                    rows={Math.min(5, Math.max(2, draft.text.split("\n").length))}
                    value={draft.text}
                    disabled={busy === item.id}
                    onChange={(event) => setEditing({ id: item.id, text: event.target.value })}
                    onKeyDown={(event) => {
                      if (event.key === "Escape") {
                        event.preventDefault();
                        event.stopPropagation();
                        setEditing(undefined);
                      } else if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
                        event.preventDefault();
                        void save(item, draft.text);
                      }
                    }}
                  />
                ) : (
                  (text || filesNote || !context) && (
                    // Formatted as it will read once sent, clipped to two lines.
                    <div className="chat-scheduled-text">
                      {text ? <LinkedText text={text} /> : filesNote || "Message"}
                      {text && filesNote && <span className="chat-scheduled-files"> · {filesNote}</span>}
                    </div>
                  )
                )}
                <p className="chat-scheduled-when">
                  {item.status === "failed"
                    ? `Not sent: ${item.failure ?? "try again"}`
                    : `${scheduleWhen(at, mine)}${picked}`}
                </p>
                <div className="chat-scheduled-actions">
                  {draft ? (
                    <>
                      <button type="button" disabled={busy === item.id} onClick={() => setEditing(undefined)}>
                        Cancel
                      </button>
                      <button
                        type="button"
                        className="chat-scheduled-save"
                        disabled={busy === item.id || (!draft.text.trim() && !files && !item.forward)}
                        onClick={() => void save(item, draft.text)}
                      >
                        {busy === item.id ? "Saving…" : "Save"}
                      </button>
                    </>
                  ) : (
                    <>
                      <button
                        type="button"
                        disabled={busy === item.id}
                        onClick={() => (audience.paused ? setSending(item) : void run(item, () => sendNow(item)))}
                      >
                        Send now
                      </button>
                      <button type="button" disabled={busy === item.id} onClick={() => setRescheduling(item)}>
                        Reschedule
                      </button>
                      <button
                        type="button"
                        className="chat-scheduled-icon"
                        aria-label="Edit"
                        title="Edit"
                        disabled={busy === item.id}
                        onClick={() => {
                          setError(undefined);
                          setEditing({ id: item.id, text: item.text });
                        }}
                      >
                        <Pencil size={15} aria-hidden="true" />
                      </button>
                      <button
                        type="button"
                        className="chat-scheduled-icon chat-scheduled-delete"
                        aria-label="Delete"
                        title="Delete"
                        disabled={busy === item.id}
                        onClick={() => setDeleting(item)}
                      >
                        <Trash2 size={15} aria-hidden="true" />
                      </button>
                    </>
                  )}
                </div>
              </li>
            );
          })}
        </ul>
      )}
      {error && (
        <p role="alert" className="chat-inline-error">
          {error}
        </p>
      )}
      {rescheduling && (
        <ScheduleDialog
          audience={audience}
          theirs={theirs}
          onTheirs={setTheirs}
          initial={Math.max(Date.parse(rescheduling.sendAt), Date.now() + 5 * 60_000)}
          confirm="Reschedule"
          onClose={() => setRescheduling(undefined)}
          onSchedule={async (at, zone) => receiveScheduled(await rescheduleMessage(rescheduling.id, at, zone))}
        />
      )}
      {deleting && (
        <ConfirmScheduled
          heading="Delete scheduled message?"
          notice={`${
            deleting.status === "pending"
              ? `It was going to send ${scheduleWhenInSentence(Date.parse(deleting.sendAt), mine)}. `
              : ""
          }This can’t be undone.`}
          confirm="Delete"
          working="Deleting…"
          danger
          onClose={() => setDeleting(undefined)}
          onConfirm={async () => receiveScheduled(await cancelScheduledMessage(deleting.id))}
        />
      )}
      {sending && audience.paused && (
        <ConfirmScheduled
          heading="Send now?"
          notice={`${audience.paused} has Do Not Disturb on, so they won’t be notified until it ends. It was going to send ${scheduleWhenInSentence(Date.parse(sending.sendAt), mine)}.`}
          confirm="Send now"
          working="Sending…"
          onClose={() => setSending(undefined)}
          onConfirm={async () => receiveScheduled(await sendNow(sending))}
        />
      )}
    </div>
  );
}

/** Asks before an action on a scheduled message: Delete, or Send now to someone on Do Not Disturb. */
function ConfirmScheduled({
  heading,
  notice,
  confirm,
  working,
  danger,
  onConfirm,
  onClose,
}: {
  heading: string;
  notice: string;
  confirm: string;
  working: string;
  danger?: boolean;
  onConfirm: () => Promise<void>;
  onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [pending, setPending] = useState(false);
  const backdrop = useBackdropDismiss(onClose, !pending);
  const [error, setError] = useState<string>();
  useEffect(() => {
    dialog.current?.showModal();
  }, []);
  const go = async () => {
    setPending(true);
    setError(undefined);
    try {
      await onConfirm();
      onClose();
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "That didn’t work. Try again.");
      setPending(false);
    }
  };
  return (
    <dialog
      ref={dialog}
      className={`chat-edit-dialog${danger ? " chat-delete-dialog" : ""}`}
      aria-labelledby="chat-scheduled-confirm-heading"
      onKeyDown={dialogKeyDown}
      {...backdrop}
      onCancel={(event) => {
        event.preventDefault();
        if (!pending) onClose();
      }}
    >
      <h2 id="chat-scheduled-confirm-heading">{heading}</h2>
      <p className="chat-edit-notice">{notice}</p>
      {error && (
        <p role="alert" className="chat-action-error">
          {error}
        </p>
      )}
      <div className="chat-edit-buttons">
        <button type="button" autoFocus disabled={pending} onClick={onClose}>
          Cancel
        </button>
        <button
          type="button"
          className={danger ? "chat-delete-confirm" : "chat-edit-save"}
          disabled={pending}
          onClick={() => void go()}
        >
          {pending ? working : confirm}
        </button>
      </div>
    </dialog>
  );
}
