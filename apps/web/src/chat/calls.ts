/**
 * DM call records: the message a DM call's first join posts ("Name started a
 * call."), which the call's end turns into its duration or a missed call. See
 * docs/media.md "Calls in DMs".
 */
import type { ChatMessage } from "./types.ts";

export interface ChatCall {
  /** Null while the call is live. */
  endedAt: string | null;
  /** Someone other than the caller joined. */
  answered: boolean;
}

/** A call ended: replaces its record's `call`. Sequenced like reactions. */
export interface ChatCallEvent {
  type: "message.call";
  schemaVersion: 1;
  channelId: string;
  seq: string;
  messageId: string;
  call: ChatCall;
}

function isChatCall(value: unknown): value is ChatCall {
  if (!value || typeof value !== "object") return false;
  const call = value as Partial<ChatCall>;
  return (
    (call.endedAt === null || (typeof call.endedAt === "string" && Number.isFinite(Date.parse(call.endedAt)))) &&
    typeof call.answered === "boolean"
  );
}

/** The message's call, when it is a well-formed call record. */
export function callOf(message: Pick<ChatMessage, "call">): ChatCall | undefined {
  return isChatCall(message.call) ? message.call : undefined;
}

export function isChatCallEvent(value: unknown): value is ChatCallEvent {
  if (!value || typeof value !== "object") return false;
  const event = value as Partial<ChatCallEvent>;
  return (
    event.type === "message.call" &&
    event.schemaVersion === 1 &&
    typeof event.channelId === "string" &&
    typeof event.seq === "string" &&
    /^(0|[1-9]\d*)$/.test(event.seq) &&
    typeof event.messageId === "string" &&
    isChatCall(event.call)
  );
}

/** An ended call never reopens: an ended copy wins over an open one. */
export function laterCall(current: ChatCall | undefined, incoming: ChatCall | undefined) {
  if (!incoming) return current;
  if (!current || current.endedAt === null) return incoming;
  return current;
}

const plural = (count: number, unit: string) => `${count} ${unit}${count === 1 ? "" : "s"}`;

/** "a few seconds", "1 minute", "20 minutes", "1 hour 5 minutes", "2 hours". */
export function callDuration(startedAt: string, endedAt: string) {
  const seconds = Math.max(0, Math.floor((Date.parse(endedAt) - Date.parse(startedAt)) / 1000));
  if (!Number.isFinite(seconds) || seconds < 60) return "a few seconds";
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return plural(minutes, "minute");
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  return rest ? `${plural(hours, "hour")} ${plural(rest, "minute")}` : plural(hours, "hour");
}

export type CallTone = "live" | "ended" | "missed";

/** How a record reads to `viewerId`: the name and the text after it. A missed
 * call puts the name last ("You missed a call from" + name). */
export function callLine(
  message: Pick<ChatMessage, "author" | "createdAt">,
  call: ChatCall,
  viewerId: string | undefined,
): { tone: CallTone; before: string; after: string } {
  if (call.endedAt === null) return { tone: "live", before: "", after: " started a call." };
  if (call.answered)
    return {
      tone: "ended",
      before: "",
      after: ` started a call that lasted ${callDuration(message.createdAt, call.endedAt)}.`,
    };
  if (message.author.id === viewerId) return { tone: "ended", before: "", after: " started a call. No answer." };
  return { tone: "missed", before: "You missed a call from ", after: "." };
}
