/**
 * Timer polls for sidebar state the gateway also reports. While the account's
 * notification feed is live it reports activity within a second, so a poll only
 * catches what never notifies (muted conversations, membership, a call ending)
 * and runs once a minute. Without the feed the poll is the only source and runs
 * every 15 seconds.
 */
export const POLL_MS = 15_000;
export const LIVE_POLL_MS = 60_000;

let live = false;
let session = 0;

const listeners = new Set<() => void>();

/** Reported by the notification feed's subscription, once per tab. */
export function setAccountFeedLive(next: boolean) {
  const changed = next !== live;
  if (next && !live) session += 1;
  live = next;
  if (changed) {
    for (const listener of listeners) listener();
  }
}

/**
 * Which connection of the live feed is up, or `undefined` while it is down.
 * Events are not replayed, so state checked during one connection is current
 * for as long as that connection lasts, and needs a refetch after a reconnect.
 */
export function feedSession() {
  return live ? session : undefined;
}

/**
 * The shortest gap between refreshes when the tab is focused or shown again.
 * While the feed is live, those refreshes are only a safety net, so switching
 * back and forth between windows does not repeat them.
 */
export function wakeGapMs() {
  return live ? 30_000 : 1_500;
}

interface PollEntry {
  run: () => void;
  last: number;
  stopped: boolean;
}

function createPool(background: boolean) {
  const entries = new Set<PollEntry>();
  let timer: ReturnType<typeof setTimeout> | undefined;
  let listeningVisibility = false;

  const clear = () => {
    if (timer !== undefined) {
      clearTimeout(timer);
      timer = undefined;
    }
  };

  const reschedule = () => {
    clear();
    if (entries.size === 0) return;
    if (!background && typeof document !== "undefined" && document.hidden) return;
    const interval = live ? LIVE_POLL_MS : POLL_MS;
    const now = Date.now();
    let minWait = Infinity;
    for (const entry of entries) {
      const wait = Math.max(0, interval - (now - entry.last));
      if (wait < minWait) minWait = wait;
    }
    timer = setTimeout(() => {
      timer = undefined;
      if (entries.size === 0) return;
      if (!background && typeof document !== "undefined" && document.hidden) return;
      const tickNow = Date.now();
      const currentInterval = live ? LIVE_POLL_MS : POLL_MS;
      // Coalesce entries due within 500 ms so multiple shell polls wake up together.
      const slack = live ? POLL_MS / 2 : 500;
      const due: PollEntry[] = [];
      for (const entry of entries) {
        if (tickNow - entry.last >= currentInterval - slack) due.push(entry);
      }
      for (const entry of due) {
        if (entry.stopped) continue;
        entry.last = tickNow;
        entry.run();
      }
      reschedule();
    }, minWait);
  };

  const onVisibility = () => {
    if (document.hidden) clear();
    else reschedule();
  };

  return {
    add(run: () => void) {
      const entry: PollEntry = { run, last: Date.now(), stopped: false };
      if (entries.size === 0) {
        listeners.add(reschedule);
        if (!background && typeof document !== "undefined" && !listeningVisibility) {
          document.addEventListener("visibilitychange", onVisibility);
          listeningVisibility = true;
        }
      }
      entries.add(entry);
      reschedule();
      return () => {
        if (entry.stopped) return;
        entry.stopped = true;
        entries.delete(entry);
        if (entries.size === 0) {
          clear();
          listeners.delete(reschedule);
          if (listeningVisibility && typeof document !== "undefined") {
            document.removeEventListener("visibilitychange", onVisibility);
            listeningVisibility = false;
          }
        } else {
          reschedule();
        }
      };
    },
  };
}

const foregroundPool = createPool(false);
const backgroundPool = createPool(true);

export function shellPoll(run: () => void, options?: { background?: boolean }): () => void {
  return (options?.background ? backgroundPool : foregroundPool).add(run);
}
