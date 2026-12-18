import { ArrowDown } from "lucide-react";
import { memo, useEffect, useRef, useState, type RefObject } from "react";

interface TimelineEntry {
  clientMessageId: string;
  author?: { id: string };
}

const gap = (scroller: HTMLElement) => scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight;
/** How many messages below the viewport show the toast: reading the last few is still reading the newest. */
export const JUMP_AFTER = 10;
/** Within this of the bottom the reader is back at the newest message. */
const AT_END = 48;
/**
 * The rows of `scroller` (matching `rows`) that start below its visible area. A virtual list renders only rows near
 * the viewport, so the rest of the content below its last rendered row counts at their average height.
 */
export function rowsBelow(scroller: HTMLElement, rows: string): number {
  const fold = scroller.getBoundingClientRect().top + scroller.clientHeight;
  let below = 0;
  let total = 0;
  let count = 0;
  let last = -Infinity;
  for (const row of scroller.querySelectorAll<HTMLElement>(rows)) {
    const box = row.getBoundingClientRect();
    if (box.top >= fold) below++;
    total += box.height;
    count++;
    last = Math.max(last, box.bottom);
  }
  if (!count || !total) return below;
  const rest = fold + gap(scroller) - last;
  return below + (rest > 1 ? Math.round(rest / (total / count)) : 0);
}
/**
 * Keeps the message the reader left at while they stay away; forgets it at the live end. It appears once
 * `JUMP_AFTER` messages lie below the viewport and stays until the reader is back at the bottom.
 */
const position =
  (
    scroller: HTMLElement,
    latest: string | undefined,
    rowSelector: string,
    messageCount: number,
    lastVisibleIndexRef?: RefObject<number>,
  ) =>
  (current: { key: string | undefined } | undefined) => {
    if (gap(scroller) <= AT_END) return undefined;
    if (current) return current;
    const knownLast = lastVisibleIndexRef?.current;
    const below =
      knownLast !== undefined && knownLast >= 0
        ? Math.max(0, messageCount - 1 - knownLast)
        : rowsBelow(scroller, rowSelector);
    return below >= JUMP_AFTER ? { key: latest } : undefined;
  };

/**
 * A floating toast above the composer: "You're viewing older messages" with a
 * way back to the newest message, shown once ten or more messages lie below
 * the viewport, or always while `detached` (a jump's history window that
 * stops short of the live end). Counts what other people post meanwhile. It
 * keeps its own scroll state, so scrolling never re-renders the conversation.
 */
export default memo(function JumpToLatest({
  scroller,
  messages,
  viewerId,
  blockedIds,
  detached,
  rowSelector = "[data-item-index]",
  lastVisibleIndexRef,
  onJump,
}: {
  scroller: HTMLElement | null;
  /** The loaded messages, oldest first, reaching the live end unless `detached`. */
  messages: readonly TimelineEntry[];
  viewerId?: string;
  blockedIds?: ReadonlySet<string>;
  /** The loaded window stops short of the live end; jumping reloads the latest page. */
  detached?: boolean;
  /** CSS selector matching message rows inside `scroller`. */
  rowSelector?: string;
  /** Optional ref to the last rendered Virtuoso row index to avoid per-scroll DOM scans. */
  lastVisibleIndexRef?: RefObject<number>;
  /** Scroll to the newest message and follow new ones again. */
  onJump: (smooth: boolean) => void;
}) {
  const latest = messages.at(-1)?.clientMessageId;
  const latestRef = useRef(latest);
  latestRef.current = latest;
  const countRef = useRef(messages.length);
  countRef.current = messages.length;
  // The newest message when the reader left the live end; later ones are new.
  const [leftAt, setLeftAt] = useState<{ key: string | undefined }>();
  useEffect(() => {
    if (!scroller) return setLeftAt(undefined);
    let frame = 0;
    const measure = () => {
      frame = 0;
      setLeftAt(position(scroller, latestRef.current, rowSelector, countRef.current, lastVisibleIndexRef));
    };
    const schedule = () => {
      if (!frame) frame = requestAnimationFrame(measure);
    };
    measure();
    scroller.addEventListener("scroll", schedule, { passive: true });
    // Rows that grow or a window that shrinks move the live end without a scroll event.
    const observer = new ResizeObserver(schedule);
    observer.observe(scroller);
    return () => {
      if (frame) cancelAnimationFrame(frame);
      scroller.removeEventListener("scroll", schedule);
      observer.disconnect();
    };
  }, [scroller, rowSelector, lastVisibleIndexRef]);
  // Messages arriving under a reader who is not scrolling move the live end
  // without a scroll event: look again once the new rows are laid out.
  useEffect(() => {
    if (!scroller) return;
    const frame = requestAnimationFrame(() =>
      setLeftAt(position(scroller, latestRef.current, rowSelector, countRef.current, lastVisibleIndexRef)),
    );
    return () => cancelAnimationFrame(frame);
  }, [scroller, rowSelector, latest, messages.length, lastVisibleIndexRef]);
  if (detached) return <JumpToast onJump={() => onJump(false)} />;
  if (!leftAt || !scroller) return null;

  let since = -1;
  for (let i = messages.length - 1; i >= 0; i--) {
    if (messages[i].clientMessageId === leftAt.key) {
      since = i;
      break;
    }
  }
  let count = 0;
  if (since !== -1) {
    for (let i = since + 1; i < messages.length; i++) {
      const author = messages[i].author?.id;
      if (author && author !== viewerId && !blockedIds?.has(author)) count++;
    }
  }
  return (
    <JumpToast
      count={count}
      onJump={() =>
        onJump(
          gap(scroller) <= scroller.clientHeight * 3 && !window.matchMedia("(prefers-reduced-motion: reduce)").matches,
        )
      }
    />
  );
});

/**
 * The toast itself, shared with the homepage simulation. On phones it folds into a round arrow at the right edge, as
 * in Discord, with the count as a badge: the full toast would cover too much of a short conversation.
 */
export function JumpToast({ count = 0, onJump }: { count?: number; onJump: () => void }) {
  const label = count ? `${count > 99 ? "99+" : count} new ${count === 1 ? "message" : "messages"}` : undefined;
  return (
    <div className="chat-jump-latest" data-new={count > 0 || undefined}>
      <span>{label ?? "You’re viewing older messages"}</span>
      <button type="button" aria-label={label ? `Jump to latest, ${label}` : "Jump to latest"} onClick={onJump}>
        <ArrowDown aria-hidden="true" />
        <span>Jump to latest</span>
        {count > 0 && <small aria-hidden="true">{count > 99 ? "99+" : count}</small>}
      </button>
    </div>
  );
}
