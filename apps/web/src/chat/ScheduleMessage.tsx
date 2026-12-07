// The Schedule message menu, its custom-time dialog and the bar of a
// conversation's scheduled messages (docs/media.md, "Scheduled messages").
import { useEffect, useMemo, useRef, useState, useSyncExternalStore, type KeyboardEvent, type RefObject } from "react";
import { createPortal } from "react-dom";
import {
  autoUpdate,
  flip,
  FloatingFocusManager,
  FloatingPortal,
  offset,
  shift,
  useDismiss,
  useFloating,
  useInteractions,
  useRole,
} from "@floating-ui/react";
import { CalendarClock, ChevronDown, X } from "lucide-react";
import { useBackdropDismiss } from "../components/dialogBackdrop";
import { dialogKeyDown } from "../components/dialogKeyboard";
import {
  cancelScheduledMessage,
  editScheduledMessage,
  getConversationTimeZones,
  rescheduleMessage,
} from "../spaces/client.ts";
import {
  clockTime,
  deviceTimeZone,
  getScheduled,
  firstName,
  offsetCount,
  offsetMinutes,
  receiveScheduled,
  schedulePresets,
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
} from "./scheduled.ts";

const MAX_AHEAD_MS = 120 * 86_400_000;
const myZone = () => deviceTimeZone() ?? "UTC";

// One lookup per conversation a minute: zones change rarely.
const zoneLookups = new Map<string, { at: number; value: Promise<ConversationTimeZones> }>();
function lookupZones(channelId: string) {
  const cached = zoneLookups.get(channelId);
  if (cached && Date.now() - cached.at < 60_000) return cached.value;
  const value = getConversationTimeZones(channelId);
  zoneLookups.set(channelId, { at: Date.now(), value });
  value.catch(() => zoneLookups.delete(channelId));
  return value;
}

/** Who a scheduled message here reaches: a DM recipient on another clock,
 * or how many clocks a channel or group spans (you included). */
export interface ScheduleAudience {
  recipient?: { name: string; first: string; timeZone: string };
  spread: number;
  /** In a channel or group DM: a few people on other clocks, to show who a time reaches. */
  examples: { name: string; timeZone: string }[];
  /** A DM recipient with Do Not Disturb on, by first name. */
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
    if (!info) return { spread: 0, examples: [] };
    const now = Date.now();
    const mine = myZone();
    const theirs = info.recipient?.timeZone;
    if (info.recipient) {
      const first = firstName(info.recipient.name);
      const paused = info.recipient.paused ? { paused: first } : {};
      return theirs && offsetMinutes(now, theirs) !== offsetMinutes(now, mine)
        ? { recipient: { name: info.recipient.name, first, timeZone: theirs }, spread: 0, examples: [], ...paused }
        : { spread: 0, examples: [], ...paused };
    }
    return {
      spread: offsetCount([mine, ...info.zones.map((zone) => zone.timeZone)], now),
      examples: zoneExamples(info.zones, mine, now, 3),
    };
  }, [zones, channelId]);
}

/** "It's 3:12 PM for Bob" and the Your time / Bob's time switch. */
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
        It’s {clockTime(Date.now(), recipient.timeZone)} for {recipient.first}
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
            {value ? `${recipient.first}’s time` : "Your time"}
          </button>
        ))}
      </div>
    </div>
  );
}

function SpreadNotice({ audience }: { audience: ScheduleAudience }) {
  return audience.spread > 1 ? (
    <p className="chat-schedule-spread">This will notify people across {audience.spread} time zones.</p>
  ) : null;
}

/** The moment for a few people elsewhere: "3:00 PM for Bob · 11:00 PM for Carol". */
function exampleClocks(at: number, audience: ScheduleAudience, limit: number) {
  return audience.examples.slice(0, limit).map((example) => `${clockTime(at, example.timeZone)} for ${example.name}`);
}

/** The same moment on the other clock: "3:00 PM for Bob" or "9:00 AM your time". */
function otherClock(at: number, audience: ScheduleAudience, theirs: boolean) {
  const recipient = audience.recipient;
  if (!recipient) return;
  return theirs
    ? `${clockTime(at, myZone())} your time`
    : `${clockTime(at, recipient.timeZone)} for ${recipient.first}`;
}

/** "a", "a and b", "a, b and c". */
const listed = (items: string[]) =>
  items.length < 2 ? (items[0] ?? "") : `${items.slice(0, -1).join(", ")} and ${items[items.length - 1]}`;

/** The clock button beside Send and its menu. */
export function ScheduleButton({
  channelId,
  disabled,
  onSchedule,
  returnFocus,
}: {
  channelId?: string;
  disabled?: boolean;
  onSchedule: (at: number, timeZone: string) => Promise<void>;
  returnFocus?: RefObject<HTMLElement | null>;
}) {
  const [open, setOpen] = useState(false);
  // Opened with Enter or Space (a click with no pointer detail): focus the
  // first choice. Opened with the pointer: focus the menu itself, since the
  // composer's focus ring would otherwise carry over onto the first choice.
  const [byKeyboard, setByKeyboard] = useState(false);
  const [custom, setCustom] = useState(false);
  const [theirs, setTheirs] = useState(false);
  const audience = useAudience(channelId, open || custom);
  // Read only while the menu is open: the composer re-renders this on every
  // keystroke, and asking for the device zone builds an Intl formatter.
  const zone = () => (theirs && audience.recipient ? audience.recipient.timeZone : myZone());
  const { refs, floatingStyles, context } = useFloating({
    open,
    onOpenChange: setOpen,
    placement: "top-end",
    strategy: "fixed",
    middleware: [offset(8), flip(), shift({ padding: 12 })],
    whileElementsMounted: autoUpdate,
  });
  const { getReferenceProps, getFloatingProps } = useInteractions([
    useDismiss(context),
    useRole(context, { role: "menu" }),
  ]);
  const presets = open ? schedulePresets(Date.now(), zone()) : [];
  const pick = (at: number) => {
    setOpen(false);
    void onSchedule(at, zone()).catch(() => undefined);
  };
  return (
    <>
      <button
        ref={refs.setReference}
        type="button"
        className="chat-composer-tool chat-composer-schedule"
        aria-label="Schedule message"
        title="Schedule for later"
        aria-haspopup="menu"
        aria-expanded={open}
        disabled={disabled}
        onMouseDown={(event) => event.preventDefault()}
        {...getReferenceProps({
          onClick: (event) => {
            setByKeyboard(event.detail === 0);
            setOpen(!open);
          },
        })}
      >
        <CalendarClock size={18} aria-hidden="true" />
      </button>
      {open && (
        <FloatingPortal>
          <FloatingFocusManager
            context={context}
            returnFocus={returnFocus ?? true}
            initialFocus={byKeyboard ? 0 : refs.floating}
          >
            <div
              ref={refs.setFloating}
              className="chat-schedule-menu"
              style={floatingStyles}
              aria-label="Schedule message"
              {...getFloatingProps()}
            >
              <p className="chat-schedule-heading">Schedule message</p>
              <RecipientClock audience={audience} theirs={theirs} onTheirs={setTheirs} />
              {presets.map((preset) => (
                <button key={preset.label} type="button" role="menuitem" onClick={() => pick(preset.at)}>
                  <span>{preset.label}</span>
                  {audience.recipient ? (
                    <small>{otherClock(preset.at, audience, theirs)}</small>
                  ) : (
                    audience.examples.length > 0 && <small>{exampleClocks(preset.at, audience, 2).join(" · ")}</small>
                  )}
                </button>
              ))}
              <hr />
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setOpen(false);
                  setCustom(true);
                }}
              >
                <span>Custom time…</span>
              </button>
              <SpreadNotice audience={audience} />
            </div>
          </FloatingFocusManager>
        </FloatingPortal>
      )}
      {/* Outside the composer's form: a dialog's fields must never submit the message. */}
      {custom &&
        createPortal(
          <ScheduleDialog
            audience={audience}
            theirs={theirs}
            onTheirs={setTheirs}
            confirm="Schedule message"
            onClose={() => {
              setCustom(false);
              returnFocus?.current?.focus();
            }}
            onSchedule={onSchedule}
          />,
          document.body,
        )}
    </>
  );
}

const pad = (value: number) => String(value).padStart(2, "0");
const dateValue = (at: number, zone: string) => {
  const clock = wallClock(at, zone);
  return `${clock.year}-${pad(clock.month)}-${pad(clock.day)}`;
};
const timeValue = (at: number, zone: string) => {
  const clock = wallClock(at, zone);
  return `${pad(clock.hour)}:${pad(clock.minute)}`;
};

/** Custom time (and Reschedule): a date and a time on the chosen clock. */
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
  const zone = theirs && audience.recipient ? audience.recipient.timeZone : myZone();
  const start = useMemo(() => initial ?? schedulePresets(Date.now(), zone)[0].at, []);
  const [date, setDate] = useState(() => dateValue(start, zone));
  const [time, setTime] = useState(() => timeValue(start, zone));
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string>();
  const backdrop = useBackdropDismiss(onClose, !saving);
  useEffect(() => {
    dialog.current?.showModal();
  }, []);
  // Switching clocks keeps the moment and shows it on the new clock.
  const shownZone = useRef(zone);
  const at = (() => {
    const [year, month, day] = date.split("-").map(Number);
    const [hour, minute] = time.split(":").map(Number);
    if (![year, month, day, hour, minute].every(Number.isFinite)) return undefined;
    return zonedTime({ year, month, day, hour, minute }, shownZone.current);
  })();
  useEffect(() => {
    if (shownZone.current === zone) return;
    const moment = at;
    shownZone.current = zone;
    if (moment === undefined) return;
    setDate(dateValue(moment, zone));
    setTime(timeValue(moment, zone));
  }, [zone]);
  const now = Date.now();
  const submit = async () => {
    if (saving) return;
    if (at === undefined) return setError("Pick a date and a time.");
    if (at <= Date.now()) return setError("Pick a time in the future.");
    if (at > Date.now() + MAX_AHEAD_MS) return setError("Schedule up to 120 days ahead.");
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
      aria-labelledby="chat-schedule-heading"
      aria-describedby="chat-schedule-zone"
      onKeyDown={dialogKeyDown}
      {...backdrop}
      onCancel={(event) => {
        event.preventDefault();
        if (!saving) onClose();
      }}
    >
      <header>
        <div>
          <h2 id="chat-schedule-heading">Schedule message</h2>
          <p id="chat-schedule-zone" className="chat-edit-notice">
            Time zone: {zoneName(zone)}
          </p>
        </div>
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
      <div className="chat-schedule-fields" onKeyDown={submitOnEnter}>
        <label>
          <span>Date</span>
          <input
            type="date"
            required
            value={date}
            min={dateValue(now, zone)}
            max={dateValue(now + MAX_AHEAD_MS, zone)}
            onChange={(event) => {
              setDate(event.target.value);
              setError(undefined);
            }}
          />
        </label>
        <label>
          <span>Time</span>
          <input
            type="time"
            required
            value={time}
            onChange={(event) => {
              setTime(event.target.value);
              setError(undefined);
            }}
          />
        </label>
      </div>
      {at !== undefined && audience.recipient && (
        <p className="chat-schedule-other">That’s {otherClock(at, audience, theirs)}.</p>
      )}
      {at !== undefined && !audience.recipient && audience.examples.length > 0 && (
        <p className="chat-schedule-other">That’s {listed(exampleClocks(at, audience, 3))}.</p>
      )}
      <SpreadNotice audience={audience} />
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

/** At most 100 characters of a scheduled message, on up to two lines. */
const PREVIEW = 100;
const clip = (text: string) => (text.length > PREVIEW ? `${text.slice(0, PREVIEW).trimEnd()}…` : text);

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
                    <p className="chat-scheduled-text" title={text.length > PREVIEW ? text : undefined}>
                      {clip(text) || filesNote || "Message"}
                      {text && filesNote && <span className="chat-scheduled-files"> · {filesNote}</span>}
                    </p>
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
                        disabled={busy === item.id}
                        onClick={() => {
                          setError(undefined);
                          setEditing({ id: item.id, text: item.text });
                        }}
                      >
                        Edit
                      </button>
                      <button type="button" disabled={busy === item.id} onClick={() => setDeleting(item)}>
                        Delete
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
