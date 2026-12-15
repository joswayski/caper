import { useSyncExternalStore } from "react";
import {
  getNotificationSettings,
  setChannelNotifications,
  setDirectNotifications,
  setSpaceNotifications,
  updateNotificationSettings,
  type ChosenPresence,
  type MobileNotifications,
  type MutedUntil,
  type NotificationChange,
  type NotificationLevel,
  type NotificationOverride,
  type NotificationSettings,
} from "./client.ts";
import { clockOptions, dateFormatter, type DateFormat, type TimeFormat } from "../chat/dates.ts";

export const levelLabels: Record<NotificationLevel, string> = {
  all: "All messages",
  mentions: "Only @mentions",
  nothing: "Nothing",
};

export const mutePresets: ReadonlyArray<{ label: string; minutes?: number }> = [
  { label: "For 15 minutes", minutes: 15 },
  { label: "For 1 hour", minutes: 60 },
  { label: "For 8 hours", minutes: 8 * 60 },
  { label: "For 24 hours", minutes: 24 * 60 },
  { label: "Until I turn it back on" },
];

/** The `mutedUntil` a preset sends, in whole seconds like the API's own timestamps. */
export function muteUntil(minutes: number | undefined, now = Date.now()): MutedUntil {
  if (minutes === undefined) return "forever";
  return new Date(now + minutes * 60_000).toISOString().replace(/\.\d+Z$/, "Z");
}

/** Expired mutes read as not muted, as they do on the server. */
export function isMuted(mutedUntil: MutedUntil | undefined, now = Date.now()) {
  return mutedUntil === "forever" || (!!mutedUntil && Date.parse(mutedUntil) > now);
}

/** "Muted until 5:00 PM" in local time, with the date when it isn't today, or "Muted" with no end. */
export function muteLabel(
  mutedUntil: MutedUntil | undefined,
  now = new Date(),
  locale?: string,
  order?: DateFormat,
  clock?: TimeFormat,
) {
  if (!mutedUntil || !isMuted(mutedUntil, now.getTime())) return undefined;
  if (mutedUntil === "forever") return "Muted";
  const until = new Date(mutedUntil);
  const time: Intl.DateTimeFormatOptions = { hour: "numeric", minute: "2-digit" };
  if (until.toDateString() === now.toDateString())
    return `Muted until ${until.toLocaleTimeString(locale, clockOptions(time, clock))}`;
  const year = until.getFullYear() === now.getFullYear() ? undefined : "numeric";
  return `Muted until ${dateFormatter({ month: "short", day: "numeric", year, ...time }, order, locale, clock).format(until)}`;
}

/** Do Not Disturb's choices, the same on every client. */
export const pausePresets: ReadonlyArray<{ label: string; minutes?: number; morning?: true }> = [
  { label: "30 minutes", minutes: 30 },
  { label: "1 hour", minutes: 60 },
  { label: "8 hours", minutes: 8 * 60 },
  { label: "Until tomorrow morning", morning: true },
  { label: "Until I turn it off" },
];

/** The `pausedUntil` a preset sends. Tomorrow morning is 8:00 local time the next day, or today before 5:00. */
export function pauseUntil(preset: (typeof pausePresets)[number], now = new Date()): MutedUntil {
  if (preset.minutes !== undefined) return muteUntil(preset.minutes, now.getTime());
  if (!preset.morning) return "forever";
  const morning = new Date(now.getFullYear(), now.getMonth(), now.getDate() + (now.getHours() < 5 ? 0 : 1), 8);
  return morning.toISOString().replace(/\.\d+Z$/, "Z");
}

/** When Do Not Disturb ends, in local time: "Until 3:45 PM", "Until tomorrow at 8:00 AM", "Until Thu 8:00 AM",
 * "Until Dec 3, 8:00 AM", or "Until you turn it off". Undefined when it is off. */
export function pauseLabel(
  pausedUntil: MutedUntil | undefined,
  now = new Date(),
  locale?: string,
  order?: DateFormat,
  clock?: TimeFormat,
) {
  if (!pausedUntil || !isMuted(pausedUntil, now.getTime())) return undefined;
  if (pausedUntil === "forever") return "Until you turn it off";
  const until = new Date(pausedUntil);
  const time = until.toLocaleTimeString(locale, clockOptions({ hour: "numeric", minute: "2-digit" }, clock));
  const day = (date: Date) => new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
  const days = Math.round((day(until) - day(now)) / 86_400_000);
  if (days <= 0) return `Until ${time}`;
  if (days === 1) return `Until tomorrow at ${time}`;
  if (days < 7) return `Until ${until.toLocaleDateString(locale, { weekday: "short" })} ${time}`;
  return `Until ${dateFormatter({ month: "short", day: "numeric" }, order, locale).format(until)}, ${time}`;
}

export type NotificationScope = { spaceId: string; channelId?: string } | { conversationId: string };

export interface NotificationState {
  /** False until the first load, so menus never show a guessed level. */
  loaded: boolean;
  level: NotificationLevel;
  mobile: MobileNotifications;
  voiceStarted: boolean;
  /** Do Not Disturb; read it through `isMuted`, since it may have ended. */
  pausedUntil: MutedUntil;
  presence: ChosenPresence;
  /** Keyed by `scopeKey`; scopes with nothing set are absent. */
  overrides: ReadonlyMap<string, NotificationOverride>;
}

export function scopeKey(scope: { spaceId?: string; channelId?: string; conversationId?: string }) {
  if (scope.conversationId) return `dm:${scope.conversationId}`;
  return scope.channelId ? `channel:${scope.channelId}` : `space:${scope.spaceId}`;
}

export function overrideFor(state: NotificationState, scope: NotificationScope) {
  return state.overrides.get(scopeKey(scope));
}

/** Whether the channel list leaves a channel out: its space hides muted channels and the channel's own mute is on. */
export function hidesMutedChannel(state: NotificationState, spaceId: string, channelId: string, now = Date.now()) {
  return (
    !!overrideFor(state, { spaceId })?.hideMutedChannels &&
    isMuted(overrideFor(state, { spaceId, channelId })?.mutedUntil, now)
  );
}

/** What "Default" means in a menu: a channel inherits its space's level, a space the account level. */
export function inheritedLevel(state: NotificationState, scope: NotificationScope) {
  if ("channelId" in scope && scope.channelId)
    return overrideFor(state, { spaceId: scope.spaceId })?.level ?? state.level;
  return state.level;
}

// One copy per tab, shared by the sidebar, every menu and the settings dialog.
const INITIAL: NotificationState = {
  loaded: false,
  level: "all",
  mobile: "whenInactive",
  voiceStarted: true,
  pausedUntil: null,
  presence: "online",
  overrides: new Map(),
};
let state = INITIAL;
const listeners = new Set<() => void>();
// Every local change bumps `revision`, so a slower response never undoes a newer choice.
let revision = 0;
let pending = 0;
let refreshing: Promise<void> | undefined;
let expiry: ReturnType<typeof setTimeout> | undefined;
// Account saves go out one at a time, in the order they were chosen, so a quick toggle and back
// lands as the last choice instead of racing the first.
let accountSaves: Promise<unknown> = Promise.resolve();

function queueAccountSave<T>(send: () => Promise<T>): Promise<T> {
  const run = accountSaves.then(send, send);
  accountSaves = run.catch(() => undefined);
  return run;
}

function sameOverride(a: NotificationOverride | undefined, b: NotificationOverride | undefined) {
  if (a === b) return true;
  if (!a || !b) return false;
  return (
    a.level === b.level &&
    a.mutedUntil === b.mutedUntil &&
    (a.voiceStarted ?? null) === (b.voiceStarted ?? null) &&
    (a.hideMutedChannels ?? null) === (b.hideMutedChannels ?? null)
  );
}

function sameState(a: NotificationState, b: NotificationState) {
  if (a === b) return true;
  if (
    a.loaded !== b.loaded ||
    a.level !== b.level ||
    a.mobile !== b.mobile ||
    a.voiceStarted !== b.voiceStarted ||
    a.pausedUntil !== b.pausedUntil ||
    a.presence !== b.presence ||
    a.overrides.size !== b.overrides.size
  )
    return false;
  for (const [key, override] of a.overrides) {
    if (!sameOverride(override, b.overrides.get(key))) return false;
  }
  return true;
}

function publish(next: NotificationState) {
  if (sameState(state, next)) return;
  state = next;
  scheduleExpiry();
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function put(overrides: Map<string, NotificationOverride>, key: string, override: NotificationOverride) {
  if (
    override.level === null &&
    override.mutedUntil === null &&
    override.voiceStarted == null &&
    override.hideMutedChannels == null
  )
    overrides.delete(key);
  else overrides.set(key, override);
}

function withOverride(key: string, override: NotificationOverride) {
  const overrides = new Map(state.overrides);
  put(overrides, key, override);
  return { ...state, overrides };
}

function fromSettings(settings: NotificationSettings): NotificationState {
  return {
    voiceStarted: settings.voiceStarted,
    loaded: true,
    level: settings.level,
    mobile: settings.mobile,
    pausedUntil: settings.pausedUntil,
    presence: settings.presence,
    overrides: new Map(settings.overrides.map((override) => [scopeKey(override), override])),
  };
}

// Re-render when the next timed mute or Do Not Disturb ends, dropping it as the server would.
function scheduleExpiry() {
  clearTimeout(expiry);
  const now = Date.now();
  let next = Infinity;
  for (const { mutedUntil } of [...state.overrides.values(), { mutedUntil: state.pausedUntil }]) {
    const end = mutedUntil && mutedUntil !== "forever" ? Date.parse(mutedUntil) : NaN;
    if (end > now) next = Math.min(next, end);
  }
  if (next !== Infinity) expiry = setTimeout(dropExpiredMutes, Math.min(next - now + 250, 2 ** 31 - 1));
}

function dropExpiredMutes() {
  const now = Date.now();
  const overrides = new Map(state.overrides);
  for (const [key, override] of state.overrides) {
    if (override.mutedUntil && !isMuted(override.mutedUntil, now))
      put(overrides, key, { ...override, mutedUntil: null });
  }
  const next = { ...state, overrides, pausedUntil: isMuted(state.pausedUntil, now) ? state.pausedUntil : null };
  if (sameState(state, next)) scheduleExpiry();
  else publish(next);
}

/** Whether Do Not Disturb holds alerts back right now. */
export function notificationsPaused(now = Date.now()) {
  return isMuted(state.pausedUntil, now);
}

/** Account settings saved on another device (`notifications.updated`, without overrides). A change of
 * this tab's in flight wins; its own answer settles the fields. */
export function receiveAccountNotificationSettings(settings: Omit<NotificationSettings, "overrides">) {
  if (!state.loaded || pending) return;
  revision++;
  const { level, mobile, voiceStarted, pausedUntil, presence } = settings;
  publish({ ...state, level, mobile, voiceStarted, pausedUntil, presence });
}

/** Loads after sign-in and whenever settings or a menu opens; ignored if a change was made meanwhile. */
export function refreshNotificationSettings() {
  refreshing ??= (async () => {
    const started = revision;
    try {
      const settings = await getNotificationSettings();
      if (started === revision && !pending) publish(fromSettings(settings));
    } finally {
      refreshing = undefined;
    }
  })();
  return refreshing;
}

/** Optimistic; on failure only the fields this change still owns go back, and the error is rethrown. */
export async function setNotificationLevel(level: NotificationLevel) {
  const previous = state.level;
  const mine = ++revision;
  pending++;
  publish({ ...state, level });
  try {
    const settings = await queueAccountSave(() => updateNotificationSettings({ level }));
    // Overrides may have changes of their own in flight; take only the account fields.
    if (mine === revision) publish({ ...state, level: settings.level, mobile: settings.mobile });
  } catch (error) {
    if (state.level === level) publish({ ...state, level: previous });
    throw error;
  } finally {
    pending--;
  }
}

export async function setVoiceStarted(voiceStarted: boolean) {
  const previous = state.voiceStarted;
  const mine = ++revision;
  pending++;
  publish({ ...state, voiceStarted });
  try {
    const settings = await queueAccountSave(() => updateNotificationSettings({ voiceStarted }));
    if (mine === revision) publish({ ...state, voiceStarted: settings.voiceStarted });
  } catch (error) {
    if (state.voiceStarted === voiceStarted) publish({ ...state, voiceStarted: previous });
    throw error;
  } finally {
    pending--;
  }
}

/** Starts (`forever` or a time) or ends (null) Do Not Disturb. */
export async function setPausedUntil(pausedUntil: MutedUntil) {
  const previous = state.pausedUntil;
  const mine = ++revision;
  pending++;
  publish({ ...state, pausedUntil });
  try {
    const settings = await queueAccountSave(() => updateNotificationSettings({ pausedUntil }));
    if (mine === revision) publish({ ...state, pausedUntil: settings.pausedUntil });
  } catch (error) {
    if (state.pausedUntil === pausedUntil) publish({ ...state, pausedUntil: previous });
    throw error;
  } finally {
    pending--;
  }
}

/** The account menu's status: one choice, so Online, Idle and Invisible end Do Not Disturb, and Do Not
 * Disturb (`pausedUntil` set) shows as Online underneath. */
export async function setStatus(presence: ChosenPresence, pausedUntil: MutedUntil = null) {
  const previous = { presence: state.presence, pausedUntil: state.pausedUntil };
  const mine = ++revision;
  pending++;
  publish({ ...state, presence, pausedUntil });
  try {
    const settings = await queueAccountSave(() => updateNotificationSettings({ presence, pausedUntil }));
    if (mine === revision) publish({ ...state, presence: settings.presence, pausedUntil: settings.pausedUntil });
  } catch (error) {
    if (state.presence === presence && state.pausedUntil === pausedUntil) publish({ ...state, ...previous });
    throw error;
  } finally {
    pending--;
  }
}

async function changeOverride(
  scope: NotificationScope,
  change: NotificationChange,
  send: () => Promise<NotificationOverride>,
) {
  const key = scopeKey(scope);
  const before: NotificationOverride = state.overrides.get(key) ?? { ...scope, level: null, mutedUntil: null };
  const optimistic = { ...before, ...change };
  const mine = ++revision;
  pending++;
  publish(withOverride(key, optimistic));
  try {
    const saved = await send();
    if (mine === revision) publish(withOverride(key, saved));
  } catch (error) {
    const reverted = { ...(state.overrides.get(key) ?? { ...scope, level: null, mutedUntil: null }) };
    if ("level" in change && reverted.level === optimistic.level) reverted.level = before.level;
    if ("mutedUntil" in change && reverted.mutedUntil === optimistic.mutedUntil)
      reverted.mutedUntil = before.mutedUntil;
    if ("voiceStarted" in change && reverted.voiceStarted === optimistic.voiceStarted)
      reverted.voiceStarted = before.voiceStarted;
    if ("hideMutedChannels" in change && reverted.hideMutedChannels === optimistic.hideMutedChannels)
      reverted.hideMutedChannels = before.hideMutedChannels;
    publish(withOverride(key, reverted));
    throw error;
  } finally {
    pending--;
  }
}

export function changeSpaceNotifications(spaceId: string, change: NotificationChange) {
  return changeOverride({ spaceId }, change, () => setSpaceNotifications(spaceId, change));
}

export function changeChannelNotifications(spaceId: string, channelId: string, change: NotificationChange) {
  return changeOverride({ spaceId, channelId }, change, () => setChannelNotifications(spaceId, channelId, change));
}

/** A DM is either on (level null) or off (`nothing`), plus mute. */
export function changeDirectNotifications(
  conversationId: string,
  change: { level?: "nothing" | null; mutedUntil?: MutedUntil },
) {
  return changeOverride({ conversationId }, change, () => setDirectNotifications(conversationId, change));
}

export function useNotificationSettings() {
  return useSyncExternalStore(
    subscribe,
    () => state,
    () => INITIAL,
  );
}
