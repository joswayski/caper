/**
 * Consecutive messages from one person within five minutes, on the same day,
 * render as one compact block (no repeated avatar or name). Presentation only.
 * Native clients implement the same rule; see docs/media.md "Message text".
 */
import { blockedAuthor } from "./blocked.ts";
import { isChannelMessage, type ChatMessage } from "./types.ts";

export const GROUP_WINDOW_MS = 5 * 60_000;

interface Groupable {
  author?: { id: string } | null;
  createdAt: string;
  threadRootId?: string | null;
  replyTo?: object;
  content?: { event?: string };
  /** A DM call record stands alone: it never joins, or is joined by, a neighbour. */
  call?: unknown;
}

export function groupsWithPrevious(
  previous: Groupable | undefined,
  message: Groupable,
  { inThread = false }: { inThread?: boolean } = {},
) {
  if (!previous?.author || !message.author || previous.author.id !== message.author.id) return false;
  if (message.replyTo || isJoin(previous) || isJoin(message) || previous.call || message.call) return false;
  // A "Replied to a thread" broadcast keeps its own header above its context line.
  if (!inThread && message.threadRootId) return false;
  const before = new Date(previous.createdAt);
  const after = new Date(message.createdAt);
  const gap = after.valueOf() - before.valueOf();
  if (!Number.isFinite(gap) || Math.abs(gap) > GROUP_WINDOW_MS) return false;
  return before.toDateString() === after.toDateString();
}

/** A "joined the space" message, which the server posts for a newcomer. */
export function isJoin(message: { content?: { event?: string } }) {
  return message.content?.event === "joined";
}

export const JOIN_RUN_MS = 10 * 60_000;

/**
 * Consecutive join messages, each within ten minutes of the one before and on
 * the same day, show as one line: "Ana, Ben and 3 others joined the space."
 * Maps each join's `clientMessageId` to its run; the run's first message shows
 * it, and the rest stay one-pixel list items, so history paging is unchanged.
 */
export function joinRuns<T extends { clientMessageId: string; createdAt: string; content?: { event?: string } }>(
  messages: readonly T[],
) {
  const runs = new Map<string, { first: string; people: T[] }>();
  let run: { first: string; people: T[] } | undefined;
  let last: T | undefined;
  for (const message of messages) {
    if (!isJoin(message)) {
      run = undefined;
      continue;
    }
    const gap = last ? new Date(message.createdAt).valueOf() - new Date(last.createdAt).valueOf() : NaN;
    if (
      !run ||
      !last ||
      !(gap >= 0 && gap <= JOIN_RUN_MS) ||
      new Date(last.createdAt).toDateString() !== new Date(message.createdAt).toDateString()
    )
      run = { first: message.clientMessageId, people: [] };
    run.people.push(message);
    runs.set(message.clientMessageId, run);
    last = message;
  }
  return runs;
}

/** Keep the entry boundary out of truncated history rather than labeling its first loaded row. */
export function channelNewMessagesId(
  messages: ChatMessage[],
  entry: { readSeq?: string; lastSeq: string } | undefined,
  hasMore: boolean,
  viewerId: string | undefined,
  blocked: ReadonlySet<string>,
) {
  if (entry?.readSeq === undefined || !messages.length) return undefined;
  const read = BigInt(entry.readSeq);
  if (hasMore && BigInt(messages[0].seq) > read + 1n) return undefined;
  return messages.find(
    (message) =>
      isChannelMessage(message) &&
      !message.deletedAt &&
      !isJoin(message) &&
      message.author.id !== viewerId &&
      !blockedAuthor(message.author, blocked, viewerId) &&
      BigInt(message.seq) > read &&
      BigInt(message.seq) <= BigInt(entry.lastSeq),
  )?.id;
}
