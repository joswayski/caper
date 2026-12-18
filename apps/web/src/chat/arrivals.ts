import { useEffect, useRef } from "react";
import { haptics } from "../haptics.ts";

/** How long a row counts as arriving: long enough for its entrance, short enough
 * that a row the list remounts later (scrolled away and back) never replays it. */
export const ARRIVAL_MS = 1000;

type List = { key: string; source: readonly string[]; ids: Set<string>; last?: string; live: boolean };

/**
 * Remembers which messages arrived while the reader watched the live end of a
 * list, so only those animate in. The first render of a channel or thread,
 * older pages, jumps into history and newer pages loaded towards the live end
 * all appear in place. A pending send keeps its client message ID once
 * confirmed, so it animates once.
 */
export class Arrivals {
  private lists = new Map<string, List>();
  private arrived = new Map<string, number>();

  constructor(private now: () => number = () => performance.now()) {}

  /**
   * Call on every render with the list's client message IDs, oldest first.
   * `live` is true when the list ends at the newest message. Both this and the
   * previous render must be live, so a newer page loaded on the way back to the
   * live end does not count.
   */
  observe(scope: string, key: string, ids: readonly string[], live: boolean) {
    const previous = this.lists.get(scope);
    // The same (memoized) list again can hold no arrivals; skip rebuilding it.
    if (previous && previous.source === ids && previous.key === key && previous.live === live) return;
    const last = ids.at(-1);
    if (!previous || previous.key !== key || !previous.last || !previous.live || !live) {
      this.lists.set(scope, { key, source: ids, ids: new Set(ids), last, live });
      return;
    }
    // Common case: live reactions/edits produce a new array with identical IDs,
    // or new messages append at the tail. Update the existing Set incrementally
    // instead of rebuilding a 2,000-entry Set on every event.
    if (ids.length === previous.source.length && last === previous.last && ids[0] === previous.source[0]) {
      let same = true;
      for (let i = ids.length - 1; i >= 0; i--) {
        if (ids[i] !== previous.source[i]) {
          same = false;
          break;
        }
      }
      if (same) {
        previous.source = ids;
        return;
      }
    }
    const tail = ids.lastIndexOf(previous.last);
    if (tail >= 0) {
      const at = this.now();
      for (let i = tail + 1; i < ids.length; i++) {
        const id = ids[i];
        if (!previous.ids.has(id) && !this.arrived.has(id)) this.arrived.set(id, at);
      }
      for (const [id, time] of this.arrived) if (at - time > ARRIVAL_MS) this.arrived.delete(id);
      // Fast-path pure tail append (every prior item kept at the same prefix).
      if (tail === previous.source.length - 1 && ids[0] === previous.source[0]) {
        for (let i = tail + 1; i < ids.length; i++) previous.ids.add(ids[i]);
        previous.source = ids;
        previous.last = last;
        return;
      }
    }
    this.lists.set(scope, { key, source: ids, ids: new Set(ids), last, live });
  }

  has(id: string) {
    const time = this.arrived.get(id);
    return time !== undefined && this.now() - time <= ARRIVAL_MS;
  }
}

/**
 * A faint tap on phones, once per message, when someone else's message arrives
 * at the live end of a list (see `Arrivals`). `skip` leaves out your own
 * messages and blocked people's.
 */
export function useArrivalTap(
  arrivals: Arrivals | null,
  messages: readonly { clientMessageId: string; author: { id: string } }[],
  skip: (authorId: string) => boolean,
) {
  const tapped = useRef(new Set<string>());
  useEffect(() => {
    let tap = false;
    for (const message of messages.slice(-10)) {
      const id = message.clientMessageId;
      if (tapped.current.has(id) || !arrivals?.has(id) || skip(message.author.id)) continue;
      if (tapped.current.size > 200) tapped.current.clear();
      tapped.current.add(id);
      tap = true;
    }
    if (tap) haptics.arrival();
  }, [arrivals, messages, skip]);
}
