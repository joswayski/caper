import { lazy, memo, useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { LazyBoundary } from "../components/LazyBoundary.tsx";
import {
  FloatingFocusManager,
  FloatingOverlay,
  FloatingPortal,
  useDismiss,
  useFloating,
  useInteractions,
  useRole,
} from "@floating-ui/react";
import { Forward, X } from "lucide-react";
import Avatar from "../components/Avatar";
import { MessageText } from "./MessageRow.tsx";
import MentionTextarea from "./MentionTextarea.tsx";
import { apiError, ChatHistoryError } from "./client.ts";
import ReactionEmoji from "./ReactionEmoji.tsx";
import { reactionLabel } from "./custom-emoji.ts";
import { fullTimestamp } from "./dates.ts";
import { attachmentsOf, isChatMessage, sequence, type ChatMessage } from "./types.ts";
import { MessageAttachments } from "./Attachments.tsx";
import MessageGif from "./MessageGif.tsx";
import type { ViewAttachment, ViewerTarget } from "./MediaViewer.tsx";

const MediaViewer = lazy(() => import("./MediaViewer.tsx"));
const ScheduleButton = lazy(() =>
  import("./ScheduleMessage.tsx").then((module) => ({ default: module.ScheduleButton })),
);

export interface ForwardTarget {
  messageId: string;
  anchor: HTMLElement;
}
interface Destination {
  id: string;
  name: string;
  spaceName: string;
  direct: boolean;
}
interface Conversation {
  root: ChatMessage | null;
  messages: ChatMessage[];
  cursor: string;
  hasMore: boolean;
  source?: { spaceId: string | null; message: ChatMessage } | null;
}

export async function forwardedConversation(
  message: ChatMessage,
  signal: AbortSignal,
  before?: string,
): Promise<Conversation> {
  const path = `/api/chat/channels/${encodeURIComponent(message.channelId)}/forwards/${encodeURIComponent(message.id)}/thread`;
  const response = await fetch(`${path}${before ? `?before=${encodeURIComponent(before)}` : ""}`, {
    cache: "no-store",
    signal: AbortSignal.any([signal, AbortSignal.timeout(10_000)]),
  });
  if (!response.ok) throw await apiError(response, "Conversation is unavailable.");
  const data = (await response.json()) as Conversation;
  if (
    !data ||
    !(data.root === null || isChatMessage(data.root)) ||
    !Array.isArray(data.messages) ||
    !data.messages.every(isChatMessage) ||
    typeof data.hasMore !== "boolean" ||
    typeof data.cursor !== "string" ||
    (data.source != null &&
      (!(data.source.spaceId === null || typeof data.source.spaceId === "string") ||
        !isChatMessage(data.source.message) ||
        data.source.message.id !== data.root?.id ||
        data.source.message.channelId !== data.root?.channelId))
  )
    throw new Error("Conversation is unavailable.");
  try {
    sequence(data.cursor);
  } catch {
    throw new Error("Conversation is unavailable.");
  }
  return data;
}

// fetch rejects with a TypeError when offline and a TimeoutError after AbortSignal.timeout;
// neither message ("Failed to fetch", "signal timed out") is meant for people.
function failureText(reason: unknown, fallback: string) {
  if (reason instanceof TypeError || (reason instanceof DOMException && reason.name === "TimeoutError"))
    return "Couldn’t reach Caper. Check your connection.";
  return reason instanceof Error && reason.message ? reason.message : fallback;
}

function ForwardDialog({
  title,
  anchor,
  busy = false,
  onClose,
  children,
}: {
  title: string;
  anchor: HTMLElement;
  /** While forwarding, closing would silently drop the remaining destinations. */
  busy?: boolean;
  onClose: () => void;
  children: ReactNode;
}) {
  const returnFocus = useRef(anchor);
  const { refs, context } = useFloating({
    open: true,
    onOpenChange: (open) => {
      if (!open) onClose();
    },
  });
  const { getFloatingProps } = useInteractions([useDismiss(context, { enabled: !busy }), useRole(context)]);
  return (
    <FloatingPortal>
      <FloatingOverlay lockScroll className="chat-forward-overlay">
        <FloatingFocusManager context={context} returnFocus={returnFocus}>
          <section className="chat-forward-dialog" ref={refs.setFloating} aria-label={title} {...getFloatingProps()}>
            <header className="chat-reaction-picker-heading">
              <strong>{title}</strong>
              <button
                type="button"
                aria-label={`Close ${title.toLowerCase()}`}
                title="Close"
                disabled={busy}
                onClick={onClose}
              >
                <X size={18} />
              </button>
            </header>
            {children}
          </section>
        </FloatingFocusManager>
      </FloatingOverlay>
    </FloatingPortal>
  );
}

export function OriginalMessage({ message, onView }: { message: ChatMessage; onView?: ViewAttachment }) {
  return (
    <article className="chat-forward-original">
      <header>
        <span className="chat-avatar">
          <Avatar person={message.author} name={message.author.name} />
        </span>
        <strong>{message.author.name}</strong>
        {message.editedAt && <small title={`Edited ${fullTimestamp(message.editedAt)}`}>edited</small>}
      </header>
      {message.content.text && (
        <div className="chat-message-text">
          <MessageText text={message.content.text} mentions={message.content.mentions} />
        </div>
      )}
      <MessageGif content={message.content} />
      <MessageAttachments attachments={attachmentsOf(message)} onView={onView} />
      {!!message.reactions?.length && (
        <div className="chat-forward-reactions" aria-label="Original reactions">
          {message.reactions.map(({ emoji, authorIds, custom }) => (
            <span
              key={emoji}
              aria-label={`${reactionLabel(emoji, custom)}, ${authorIds.length} ${authorIds.length === 1 ? "reaction" : "reactions"}`}
            >
              <ReactionEmoji emoji={emoji} custom={custom} size={18} />
              <span>{authorIds.length}</span>
            </span>
          ))}
        </div>
      )}
    </article>
  );
}

export const ForwardCard = memo(function ForwardCard({
  message,
  onOpen,
  onView,
}: {
  message: ChatMessage;
  onOpen: (anchor: HTMLElement) => void;
  onView?: ViewAttachment;
}) {
  if (!message.forward) return null;
  const original = message.forward.message;
  return (
    <div className="chat-forward-card">
      <small className="chat-forward-label">
        <Forward size={12} aria-hidden="true" />
        Forwarded
      </small>
      {original ? (
        <>
          <OriginalMessage message={original} onView={onView} />
          <button type="button" onClick={(event) => onOpen(event.currentTarget)}>
            {original.thread?.replyCount
              ? `${original.thread.replyCount} ${original.thread.replyCount === 1 ? "reply" : "replies"} · `
              : ""}
            View conversation
          </button>
        </>
      ) : (
        <p className="chat-forward-unavailable">Original conversation unavailable.</p>
      )}
    </div>
  );
});

export function ForwardPicker({
  message,
  target,
  onClose,
  onForward,
  onSent,
  onSchedule,
  onScheduled,
}: {
  message: ChatMessage;
  target: ForwardTarget;
  onClose: () => void;
  onForward: (destination: string, messageId: string, key: string, text: string) => Promise<ChatMessage>;
  onSent: (count: number) => void;
  /** Schedules a forward to `destination`; absent where scheduling is unavailable. */
  onSchedule?: (
    destination: string,
    messageId: string,
    key: string,
    text: string,
    at: number,
    timeZone: string,
  ) => Promise<unknown>;
  onScheduled?: (at: number, timeZone: string) => void;
}) {
  const [destinations, setDestinations] = useState<Destination[]>();
  const [search, setSearch] = useState("");
  const [selected, setSelected] = useState<Destination[]>([]);
  const [note, setNote] = useState("");
  const [attempt, setAttempt] = useState(0);
  const [error, setError] = useState<string>();
  const [sending, setSending] = useState(false);
  const [sent, setSent] = useState(0);
  const [command, setCommand] = useState<{
    pending: { destination: Destination; key: string }[];
    text: string;
  }>();
  const [viewer, setViewer] = useState<ViewerTarget>();
  const closeViewer = useCallback(() => setViewer(undefined), []);
  const original = message.forward?.message ?? message;
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  useEffect(() => {
    const controller = new AbortController();
    setError(undefined);
    void (async () => {
      try {
        const response = await fetch("/api/chat/forward-destinations", {
          cache: "no-store",
          signal: AbortSignal.any([controller.signal, AbortSignal.timeout(10_000)]),
        });
        if (!response.ok) throw await apiError(response, "Destinations are unavailable.");
        const data = (await response.json()) as {
          destinations?: Destination[];
        };
        if (
          !Array.isArray(data.destinations) ||
          !data.destinations.every(
            (item) =>
              !!item &&
              typeof item.id === "string" &&
              typeof item.name === "string" &&
              typeof item.spaceName === "string" &&
              typeof item.direct === "boolean",
          )
        )
          throw new Error("Destinations are unavailable.");
        if (!controller.signal.aborted)
          setDestinations(
            data.destinations.sort((a, b) => `${a.spaceName} ${a.name}`.localeCompare(`${b.spaceName} ${b.name}`)),
          );
      } catch (reason) {
        if (!controller.signal.aborted) setError(failureText(reason, "Destinations are unavailable."));
      }
    })();
    return () => controller.abort();
  }, [attempt]);
  const send = async () => {
    if (sending || !selected.length) return;
    const intent = command ?? {
      pending: selected.map((destination) => ({
        destination,
        key: crypto.randomUUID(),
      })),
      text: note.trim(),
    };
    let pending = intent.pending;
    let confirmed = sent;
    setCommand(intent);
    setSending(true);
    setError(undefined);
    try {
      while (pending.length) {
        const next = pending[0]!;
        await onForward(next.destination.id, message.id, next.key, intent.text);
        if (!mounted.current) return;
        pending = pending.slice(1);
        confirmed += 1;
        setSent(confirmed);
        setSelected((values) => values.filter((item) => item.id !== next.destination.id));
        setCommand({ ...intent, pending });
      }
      onSent(confirmed);
    } catch (reason) {
      if (mounted.current) {
        const rejected = reason instanceof ChatHistoryError && [400, 401, 403, 404, 409, 422].includes(reason.status);
        if (rejected) setCommand(undefined);
        // The client leaves the message empty when the response has no error body.
        const detail = failureText(reason, "");
        setError(
          // Multi-destination progress (main) with user-facing detail, never a raw error.
          `${confirmed ? `Forwarded to ${confirmed} ${confirmed === 1 ? "destination" : "destinations"}. ` : ""}${
            rejected
              ? `${confirmed ? "Remaining forwards not sent." : "Not sent."} ${detail || "Try again."}`
              : `${confirmed ? "The rest may not have sent." : "May not have sent."}${detail ? ` ${detail}` : ""} Retry to make sure it arrives.`
          }`,
        );
      }
    } finally {
      if (mounted.current) setSending(false);
    }
  };
  // One retry key per destination and time, so a retried schedule returns the first.
  const scheduleKeys = useRef(new Map<string, string>());
  const schedule = async (at: number, timeZone: string) => {
    if (!onSchedule || sending || !selected.length) return;
    const text = note.trim();
    setSending(true);
    setError(undefined);
    let pending = selected;
    try {
      while (pending.length) {
        const destination = pending[0]!;
        const id = JSON.stringify([destination.id, message.id, text, at, timeZone]);
        const key = scheduleKeys.current.get(id) ?? crypto.randomUUID();
        scheduleKeys.current.set(id, key);
        await onSchedule(destination.id, message.id, key, text, at, timeZone);
        if (!mounted.current) return;
        pending = pending.slice(1);
        setSelected(pending);
      }
      onScheduled?.(at, timeZone);
    } catch (reason) {
      const detail = failureText(reason, "Couldn’t schedule the forward. Try again.");
      if (mounted.current) setError(detail);
      throw new Error(detail);
    } finally {
      if (mounted.current) setSending(false);
    }
  };
  const terms = search
    .toLocaleLowerCase()
    .trim()
    .split(/\s+/)
    .map((term) => term.replace(/^#/, ""));
  const visible = destinations?.filter((item) =>
    terms.every((term) => `${item.spaceName} ${item.name}`.toLocaleLowerCase().includes(term)),
  );
  return (
    <ForwardDialog title="Forward message" anchor={target.anchor} busy={sending} onClose={onClose}>
      <div className="chat-forward-body">
        <p className="chat-forward-disclosure">
          Shares this message and its conversation, including future edits, reactions, and replies. People in that
          conversation can read and forward it.
        </p>
        <OriginalMessage
          message={original}
          onView={(attachmentId, anchor, onHideSpoiler) =>
            setViewer({ messageId: original.id, attachmentId, anchor, onHideSpoiler })
          }
        />
        <label>
          Send to
          <input
            type="search"
            placeholder="Find a space, channel, or DM"
            value={search}
            disabled={!!command}
            onChange={(event) => setSearch(event.target.value)}
          />
        </label>
        <div className="chat-forward-destinations" role="group" aria-label="Forward destinations">
          {visible?.map((item) => (
            <label key={item.id}>
              <span>
                <strong>
                  {item.direct ? "" : "# "}
                  {item.name}
                </strong>
                <small>{item.spaceName}</small>
              </span>
              <input
                type="checkbox"
                value={item.id}
                checked={selected.some((destination) => destination.id === item.id)}
                disabled={!!command}
                onChange={(event) =>
                  setSelected((values) =>
                    event.target.checked
                      ? [...values, item]
                      : values.filter((destination) => destination.id !== item.id),
                  )
                }
              />
            </label>
          ))}
          {!destinations && !error && (
            <p className="chat-forward-status" role="status">
              Loading destinations…
            </p>
          )}
          {visible?.length === 0 && (
            <p className="chat-forward-status">
              {destinations?.length ? "No matching destinations." : "Join a channel or start a DM to forward messages."}
            </p>
          )}
        </div>
        <label>
          Add a note (optional)
          <MentionTextarea rows={2} value={note} disabled={!!command} onValueChange={setNote} />
        </label>
        {error && (
          <p role="alert" className="chat-forward-error">
            {error}
            {!destinations && (
              <button type="button" onClick={() => setAttempt((value) => value + 1)}>
                Retry loading
              </button>
            )}
          </p>
        )}
        <div className="chat-forward-actions">
          {onSchedule && !command && (
            <LazyBoundary>
              <ScheduleButton
                channelId={selected.length === 1 ? selected[0]!.id : undefined}
                disabled={!selected.length || sending || Array.from(note).length > 4000}
                onSchedule={schedule}
              />
            </LazyBoundary>
          )}
          <button
            type="button"
            className="chat-forward-send"
            disabled={!selected.length || sending || Array.from(note).length > 4000}
            onClick={() => void send()}
          >
            {sending ? "Forwarding…" : command ? `Retry forwards (${selected.length})` : `Forward (${selected.length})`}
          </button>
        </div>
      </div>
      {viewer && (
        <LazyBoundary resetKey={viewer.attachmentId}>
          <MediaViewer
            attachments={attachmentsOf(original)}
            attachmentId={viewer.attachmentId}
            anchor={viewer.anchor}
            author={original.author.name}
            sentAt={original.createdAt}
            onClose={closeViewer}
            onHideSpoiler={viewer.onHideSpoiler}
          />
        </LazyBoundary>
      )}
    </ForwardDialog>
  );
}

export function ForwardConversation({
  message,
  target,
  onClose,
}: {
  message: ChatMessage;
  target: ForwardTarget;
  onClose: () => void;
}) {
  const [conversation, setConversation] = useState<Conversation>();
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string>();
  const [attempt, setAttempt] = useState(0);
  const oldest = useRef<string | undefined>(undefined);
  const controller = useRef<AbortController | undefined>(undefined);
  const [viewer, setViewer] = useState<ViewerTarget>();
  const closeViewer = useCallback(() => setViewer(undefined), []);
  const view =
    (messageId: string): ViewAttachment =>
    (attachmentId, anchor, onHideSpoiler) =>
      setViewer({ messageId, attachmentId, anchor, onHideSpoiler });
  // The card already has the original. Don't hide it while fetching replies;
  // a fetched null or an error must still revoke access to that cached original.
  const root = conversation ? conversation.root : error ? undefined : message.forward?.message;
  // Live: the viewer follows reloads of the conversation and closes if its message goes.
  const viewed = viewer && [root, ...(conversation?.messages ?? [])].find((item) => item?.id === viewer.messageId);
  const path = `/api/chat/channels/${encodeURIComponent(message.channelId)}/forwards/${encodeURIComponent(message.id)}/thread`;
  const page = (signal: AbortSignal, before?: string) => forwardedConversation(message, signal, before);
  useEffect(() => {
    controller.current?.abort();
    const request = new AbortController();
    controller.current = request;
    setLoading(true);
    setError(undefined);
    void (async () => {
      try {
        const fresh = await page(request.signal);
        // Refresh the loaded range too: edits and reactions on old replies do
        // not change their creation sequences or move them onto the last page.
        while (
          fresh.hasMore &&
          oldest.current &&
          fresh.messages[0] &&
          sequence(fresh.messages[0].seq) > sequence(oldest.current)
        ) {
          const earlier = await page(request.signal, fresh.messages[0].seq);
          if (!earlier.messages.length) {
            fresh.hasMore = false;
            break;
          }
          fresh.messages = [...earlier.messages, ...fresh.messages];
          fresh.hasMore = earlier.hasMore;
        }
        if (!request.signal.aborted) {
          oldest.current = fresh.messages[0]?.seq;
          setConversation(fresh);
        }
      } catch (reason) {
        if (!request.signal.aborted) {
          setConversation(undefined);
          setError(failureText(reason, "Conversation is unavailable."));
        }
      } finally {
        if (!request.signal.aborted) setLoading(false);
      }
    })();
    return () => request.abort();
  }, [path, message.forward?.seq, attempt]);
  const loadOlder = async () => {
    if (!conversation?.messages[0] || loading || !controller.current) return;
    const request = controller.current;
    setLoading(true);
    setError(undefined);
    try {
      const earlier = await page(request.signal, conversation.messages[0].seq);
      if (!request.signal.aborted) {
        oldest.current = earlier.messages[0]?.seq ?? oldest.current;
        setConversation({
          ...conversation,
          messages: [...earlier.messages, ...conversation.messages],
          hasMore: earlier.hasMore,
        });
      }
    } catch (reason) {
      if (!request.signal.aborted) setError(failureText(reason, "Older replies are unavailable."));
    } finally {
      if (!request.signal.aborted) setLoading(false);
    }
  };
  const replyCount = conversation?.root?.thread?.replyCount ?? conversation?.messages.length ?? 0;
  return (
    <ForwardDialog title="Forwarded conversation" anchor={target.anchor} onClose={onClose}>
      <div className="chat-forward-body" aria-busy={loading}>
        {root ? (
          <>
            <OriginalMessage message={root} onView={view(root.id)} />
            {replyCount > 0 && (
              <h3>
                {replyCount} {replyCount === 1 ? "reply" : "replies"}
              </h3>
            )}
            {conversation?.hasMore && (
              <button type="button" disabled={loading} onClick={() => void loadOlder()}>
                Load older replies
              </button>
            )}
            {conversation?.messages.map((reply) => (
              <OriginalMessage key={reply.id} message={reply} onView={view(reply.id)} />
            ))}
            {conversation?.messages.length === 0 && <p className="chat-forward-status">No replies yet.</p>}
          </>
        ) : (
          !loading && !error && <p className="chat-forward-status">Original conversation unavailable.</p>
        )}
        {loading && (
          <p className="sr-only" role="status">
            {conversation ? "Updating conversation…" : "Loading conversation…"}
          </p>
        )}
        {error && (
          <p role="alert" className="chat-forward-error">
            {error}
            <button type="button" onClick={() => setAttempt((value) => value + 1)}>
              Retry
            </button>
          </p>
        )}
      </div>
      {viewer && viewed && (
        <LazyBoundary resetKey={viewer.attachmentId}>
          <MediaViewer
            attachments={attachmentsOf(viewed)}
            attachmentId={viewer.attachmentId}
            anchor={viewer.anchor}
            author={viewed.author.name}
            sentAt={viewed.createdAt}
            onClose={closeViewer}
            onHideSpoiler={viewer.onHideSpoiler}
          />
        </LazyBoundary>
      )}
    </ForwardDialog>
  );
}
