import {
  Fragment,
  memo,
  useCallback,
  useContext,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type PointerEvent as ReactPointerEvent,
  type Ref,
} from "react";
import { Ban, MoreHorizontal, Pencil, Phone, Pin, SmilePlus, UserPlus } from "lucide-react";
import { Reply, Thread } from "../../../../shared/message-icons.ts";
import MessageReactions, { type ReactionSave } from "./MessageReactions.tsx";
import { preloadReactionPicker, useQuickReactions } from "./MessageActions.tsx";
import { emojiAsset, emojiCode } from "./emoji.ts";
import { ForwardCard } from "./Forwarding.tsx";
import { fullTimestamp, messageFullTime, messageTime, parseTimestamp, type Formatter } from "./dates.ts";
import { ReplyContext } from "./Replies.tsx";
import LinkedText from "./LinkedText.tsx";
import FormattedText, { CodeBlockView, QuoteBlock, quoteBlocks } from "./FormattedText.tsx";
import { formattedRuns, hasFormatTrigger } from "./formatting.ts";
import { parseMessageFences } from "./code-blocks.ts";
import {
  attachmentsOf,
  type ChatAttachment,
  type ChatAuthor,
  type ChatMessage,
  type ChatReplyReference,
} from "./types.ts";
import type { PendingChatMessage } from "./client.ts";
import { SendPendingContext } from "./SendPendingContext.ts";
import { MessageAttachments, type LocalPreview } from "./Attachments.tsx";
import { MessageEmbeds } from "./Embeds.tsx";
import { MessageLinkCards } from "./MessageLinkCards.tsx";
import { embedsOf } from "./embeds.ts";
import { callLine, callOf } from "./calls.ts";
import MessageGif from "./MessageGif.tsx";
import type { ViewAttachment } from "./MediaViewer.tsx";
import Avatar from "../components/Avatar";
import AdminBadge from "./AdminBadge.tsx";
import { blockedLabel } from "./blocked.ts";
import { isJoin } from "./grouping.ts";
import { feedbackAliases, mentionSegments, mentionsAccount, reportsFeedback, type MentionedUser } from "./mentions.ts";

export type FreshUrls = Record<string, { url?: string; previewUrl?: string }>;

const TOUCH_LAYOUT = "(max-width: 760px), (pointer: coarse)";
const HOVER_POINTER = "(hover: hover) and (pointer: fine)";
export const isTouchLayout = () => window.matchMedia(TOUCH_LAYOUT).matches;

// chat.css hides a row's action buttons until hover or focus for a mouse, and
// all but the actions menu on touch layouts. Anything else (a wide window with
// no hovering pointer) shows every button on every row.
let toolsQueries: [MediaQueryList, MediaQueryList] | undefined;
const toolsListeners = new Set<() => void>();
const onToolsMediaChange = () => {
  for (const listener of toolsListeners) listener();
};
const getToolsQueries = () => {
  if (!toolsQueries) toolsQueries = [window.matchMedia(TOUCH_LAYOUT), window.matchMedia(HOVER_POINTER)];
  return toolsQueries;
};
const toolsAlwaysShown = () => {
  const [touch, hover] = getToolsQueries();
  return !touch.matches && !hover.matches;
};
function subscribeToolsShown(listener: () => void) {
  if (toolsListeners.size === 0) {
    for (const query of getToolsQueries()) query.addEventListener("change", onToolsMediaChange);
  }
  toolsListeners.add(listener);
  return () => {
    toolsListeners.delete(listener);
    if (toolsListeners.size === 0 && toolsQueries) {
      for (const query of toolsQueries) query.removeEventListener("change", onToolsMediaChange);
    }
  };
}

/** Only ready files have URLs worth refreshing; processing ones get theirs from events. */
export const withFreshUrls = (attachments: ChatAttachment[], freshUrls?: FreshUrls) => {
  if (!freshUrls || !attachments.length) return attachments;
  let changed = false;
  for (const attachment of attachments) {
    if ((attachment.status === undefined || attachment.status === "ready") && freshUrls[attachment.id]) {
      changed = true;
      break;
    }
  }
  if (!changed) return attachments;
  return attachments.map((attachment) =>
    (attachment.status === undefined || attachment.status === "ready") && freshUrls[attachment.id]
      ? { ...attachment, ...freshUrls[attachment.id] }
      : attachment,
  );
};

/**
 * What a message row can ask of its conversation. Chat hands rows one stable
 * object whose methods call the latest render's handlers, so a row re-renders
 * only when its own data changes, never because the conversation did.
 */
export interface RowActions {
  cancelPress(): void;
  /** A touch hold on `event.currentTarget` runs `onHold` unless the press is cancelled first. */
  holdPress(event: ReactPointerEvent<HTMLElement>, onHold: (anchor: HTMLElement) => void, row?: boolean): void;
  movePress(event: ReactPointerEvent<HTMLElement>): void;
  /** The click that ends a touch hold must not activate what opened under it. */
  suppressNextClick(): void;
  openAuthor(author: ChatAuthor, anchor: HTMLElement, focusOnOpen?: boolean): void;
  hoverAuthor(author: ChatAuthor, anchor: HTMLElement, entered: boolean): void;
  openMention(user: MentionedUser, anchor: HTMLElement): void;
  openActions(messageId: string, anchor: HTMLElement, inThread: boolean): void;
  /** A second click on the open menu's own trigger closes it, like a toggle. */
  toggleActions(messageId: string, anchor: HTMLElement, inThread: boolean): void;
  toggleReactionPicker(messageId: string, anchor: HTMLElement, inThread: boolean): void;
  openThread(rootId: string, replying?: boolean): void;
  prefetchThread(rootId: string): void;
  openHistory(messageId: string): void;
  openReply(reference: ChatReplyReference): void;
  toggleRun(first: string, shown: boolean): void;
  reply(message: ChatMessage, inThread: boolean): void;
  react(messageId: string, emoji: string, active: boolean): Promise<void>;
  showReactors(messageId: string, emoji: string, anchor: HTMLElement): void;
  dismissReactionError(messageId: string): void;
  viewFile(messageId: string, forwarded?: boolean): ViewAttachment;
  openConversation(message: ChatMessage, anchor: HTMLElement): void;
  refreshUrls(ids: string[]): void;
  /** A rejected pending send: back into the composer, or away. */
  editRejected(): void;
  discardRejected(): void;
  dismissPending(): void;
  retrySend(): void;
}

const EMPTY_ATTACHMENTS: ChatAttachment[] = [];
const EMPTY_EMBEDS: ReturnType<typeof embedsOf> = [];

/**
 * Message text with links, code blocks, and @mentions that open the person's
 * profile card. Without `actions` (a forwarded original), mentions are quiet,
 * non-interactive highlights. Memoized: rows re-render on hover and focus, and
 * parsing (code highlighting included) only depends on these props.
 */
export const MessageText = memo(function MessageText({
  text,
  mentions,
  mentionNames,
  actions,
}: {
  text: string;
  mentions?: ChatMessage["content"]["mentions"];
  mentionNames?: ReadonlyMap<string, string>;
  actions?: Pick<RowActions, "openMention">;
}) {
  // Fast path: plain text with no Markdown delimiters, mentions, or autolinks
  // needs no fence/run/quote/link parsing or nested wrapper components.
  if (
    (!mentions || mentions.length === 0) &&
    !text.includes("@") &&
    !text.includes("```") &&
    !hasFormatTrigger(text) &&
    !text.includes("://") &&
    !/www\./i.test(text)
  ) {
    return <>{text}</>;
  }
  return parseMessageFences(text).map((messageBlock) => {
    if (messageBlock.kind === "code") return <CodeBlockView key={messageBlock.start} block={messageBlock} />;
    const runs = formattedRuns(messageBlock.text);
    // Keep mentions out of inline code spans while preserving character offsets.
    const mentionScan = runs.map((run) => (run.code ? " ".repeat(run.text.length) : run.text)).join("");
    let offset = 0;
    const segments = mentionSegments(mentionScan, mentions).map((segment) => {
      const start = offset;
      offset += segment.text.length;
      return { segment, start, end: offset };
    });
    const part = (segment: (typeof segments)[number]["segment"], start: number, end: number) => {
      const content = (
        <FormattedText key={start} runs={runs} range={{ start, end }}>
          {segment.mention ? undefined : (text) => <LinkedText text={text} formatted={false} />}
        </FormattedText>
      );
      if (!segment.mention) return content;
      const user = segment.user;
      if (!user || !actions) {
        const roleColor =
          actions && segment.role?.color != null ? `#${segment.role.color.toString(16).padStart(6, "0")}` : undefined;
        return (
          <span
            key={start}
            className={actions ? "chat-mention" : "chat-mention chat-mention-quiet"}
            style={roleColor ? { color: roleColor, backgroundColor: `${roleColor}26` } : undefined}
            title={
              segment.channel
                ? `#${segment.channel.name}`
                : segment.role
                  ? `Role: ${segment.role.name}`
                  : feedbackAliases.some((alias) => segment.text.slice(1).toLowerCase() === alias)
                    ? "Asks the Caper team to look at this conversation"
                    : undefined
            }
          >
            {content}
          </span>
        );
      }
      return (
        <button
          type="button"
          key={start}
          className="chat-mention chat-mention-person"
          aria-haspopup="dialog"
          aria-label={`Open profile for ${mentionNames?.get(user.id) ?? `@${user.username}`}`}
          onClick={(event) => {
            event.stopPropagation();
            actions.openMention(user, event.currentTarget);
          }}
        >
          {content}
        </button>
      );
    };
    // A mention never holds a newline, so it never crosses a quote's edge.
    return (
      <Fragment key={messageBlock.start}>
        {quoteBlocks(runs).map((block) => (
          <QuoteBlock key={block.start} quote={block.quote}>
            {segments
              .filter(({ start, end }) => start < block.end && end > block.start)
              .map(({ segment, start, end }) => part(segment, Math.max(start, block.start), Math.min(end, block.end)))}
          </QuoteBlock>
        ))}
      </Fragment>
    );
  });
});

export function PinMarker({
  author,
  viewerId,
  actions,
}: {
  author: ChatAuthor;
  viewerId?: string;
  actions: RowActions;
}) {
  return (
    <small className="chat-pin-marker">
      <Pin size={12} aria-hidden="true" />
      <button
        type="button"
        className="chat-pin-author"
        aria-label={`Open profile for ${author.name}`}
        aria-haspopup="dialog"
        onClick={(event) => actions.openAuthor(author, event.currentTarget)}
        onPointerEnter={(event) => {
          if (event.pointerType === "mouse" && !isTouchLayout()) actions.hoverAuthor(author, event.currentTarget, true);
        }}
        onPointerLeave={(event) => {
          if (event.pointerType === "mouse" && !isTouchLayout())
            actions.hoverAuthor(author, event.currentTarget, false);
        }}
        onPointerDown={(event) => {
          actions.cancelPress();
          if (event.pointerType === "mouse" || !event.isPrimary) return;
          actions.holdPress(event, (anchor) => actions.openAuthor(author, anchor));
        }}
        onPointerMove={actions.movePress}
        onPointerUp={actions.cancelPress}
        onPointerCancel={actions.cancelPress}
        onContextMenu={(event) => {
          if (isTouchLayout()) event.preventDefault();
        }}
      >
        Pinned by {author.id === viewerId ? "you" : author.name}
      </button>
    </small>
  );
}

export function AuthorAvatar({
  author,
  name,
  actions,
}: {
  author: ChatAuthor | undefined;
  name: string;
  actions: RowActions;
}) {
  const image = <Avatar person={author} name={author?.name ?? name} />;
  return author && !author.isGuest ? (
    <button
      type="button"
      className="chat-avatar chat-author-profile"
      aria-label={`Open profile for ${author.name}`}
      aria-haspopup="dialog"
      onClick={(event) => actions.openAuthor(author, event.currentTarget)}
    >
      {image}
    </button>
  ) : (
    <div className="chat-avatar">{image}</div>
  );
}

export function AuthorName({
  author,
  name,
  actions,
}: {
  author: ChatAuthor | undefined;
  name: string;
  actions: RowActions;
}) {
  return author && !author.isGuest ? (
    <button
      type="button"
      className="chat-author-name chat-author-profile"
      aria-label={`Open profile for ${author.name}`}
      aria-haspopup="dialog"
      onClick={(event) => actions.openAuthor(author, event.currentTarget)}
    >
      <strong>{author.name}</strong>
    </button>
  ) : (
    <strong>{author?.name ?? name}</strong>
  );
}

export function timeLabel(value: string, formatter: Formatter) {
  const parsed = parseTimestamp(value);
  return Number.isNaN(parsed.midnight) ? "" : formatter.format(parsed.date);
}

const COMPACT_TIME_CACHE = new WeakMap<Intl.DateTimeFormat, Map<string, string>>();

/** "8:28" for the narrow gutter beside compact rows (no AM/PM). */
const compactTime = (value: string, formatter: Intl.DateTimeFormat) => {
  let cache = COMPACT_TIME_CACHE.get(formatter);
  if (!cache) {
    cache = new Map();
    COMPACT_TIME_CACHE.set(formatter, cache);
  }
  const hit = cache.get(value);
  if (hit !== undefined) return hit;
  const parsed = parseTimestamp(value);
  const label = Number.isNaN(parsed.midnight)
    ? ""
    : formatter
        .formatToParts(parsed.date)
        .filter((part) => part.type !== "dayPeriod")
        .map((part) => part.value)
        .join("")
        .trim();
  if (cache.size >= 1024) cache.clear();
  cache.set(value, label);
  return label;
};

/**
 * Everything a row shows arrives as its own props: the conversation derives
 * each row's state (grouping, selection, unread, arrival) and passes values
 * that stay equal while that row is unchanged, so typing, presence and voice
 * activity elsewhere never re-render the rows.
 */
export interface MessageRowProps {
  message: ChatMessage | PendingChatMessage;
  inThread: boolean;
  /** A date divider above the row, already resolved. */
  divider?: string;
  /** The blocked run this message belongs to, by its first message. */
  runFirst?: string;
  runCount?: number;
  runShown: boolean;
  grouped: boolean;
  /** The row below joins this one. */
  continued: boolean;
  /** The channel's "New messages" divider sits above this row. */
  newMessages: boolean;
  /** Arrived while the reader watched the live end, so it animates in. */
  arriving: boolean;
  /** A jump (View original, a link or search) landed here at this performance.now(); its highlight fades from then. */
  jumpAt?: number;
  threadActive: boolean;
  threadUnread: boolean;
  /** Which of this message's menus is open. */
  actionMode?: "actions" | "emoji";
  reactionSave?: ReactionSave;
  replyHidden: boolean;
  hydrated: boolean;
  /** Names an author-less row (the viewer's pending send before identity). */
  name: string;
  viewerId?: string;
  /** The chat author, when the viewer has one. */
  ownId?: string;
  /** No replies from the composer. */
  readOnly: boolean;
  /** Reactions follow their own permission; defaults to `!readOnly`. */
  canReact?: boolean;
  channelId?: string;
  timeFormatter: Intl.DateTimeFormat;
  /** Dates headers older than yesterday. */
  dateTimeFormatter: Formatter;
  /** The divider's day, which the time's hover label leads with. */
  dayFormatter: Formatter;
  /** Profile-card display names by account, most specific first; omitted when the message has no user mentions. */
  mentionNames?: ReadonlyMap<string, string>;
  /** Pre-validated attachments from the caller, avoiding a second `attachmentsOf` pass per row. */
  validAttachments?: ChatAttachment[];
  /** Only rows with files receive these. */
  attachmentProgress?: Record<string, number>;
  freshUrls?: FreshUrls;
  localPreviews?: Record<string, LocalPreview>;
  /** Only the channel's pending row receives its send status. */
  sendError?: string;
  sendUploadFailed?: boolean;
  sendRejected?: boolean;
  /** A draft in the composer: a rejected send can't be edited over it. */
  editBlocked?: boolean;
  /** Currently being edited inline in the composer. */
  editing?: boolean;
  actions: RowActions;
}

function MessageRowView({
  message,
  inThread,
  divider,
  runFirst,
  runCount = 0,
  runShown,
  grouped,
  continued,
  newMessages,
  arriving,
  jumpAt,
  threadActive,
  threadUnread,
  actionMode,
  reactionSave,
  replyHidden,
  hydrated,
  name,
  viewerId,
  ownId,
  readOnly,
  canReact = !readOnly,
  channelId,
  timeFormatter,
  dateTimeFormatter,
  dayFormatter,
  mentionNames,
  validAttachments,
  attachmentProgress,
  freshUrls,
  localPreviews,
  sendError,
  sendUploadFailed,
  sendRejected,
  editBlocked,
  editing,
  actions,
}: MessageRowProps) {
  const pending = !("content" in message);
  const deleted = !pending && !!message.deletedAt;
  const author = message.author;
  const canAct = !!ownId;
  const toolsRef = useRef<MessageToolsHandle>(null);
  const row = useRef<HTMLElement>(null);
  // The jump highlight fades on the jump's clock: a new jump to this row
  // restarts it, and a row the list remounts mid-fade picks it up there.
  useLayoutEffect(() => {
    const element = row.current;
    if (!element || jumpAt === undefined) return;
    element.style.animation = "none";
    void element.offsetWidth;
    element.style.animation = "";
    element.style.animationDelay = `${jumpAt - performance.now()}ms`;
    return () => {
      element.style.removeProperty("animation-delay");
    };
  }, [jumpAt]);
  const messageId = "content" in message ? message.id : undefined;
  const latestMessage = useRef(message);
  latestMessage.current = message;
  const rawAttachments = "content" in message ? message.content.attachments : message.attachments;
  const attachments = useMemo(() => {
    if (validAttachments !== undefined) {
      if (!validAttachments.length) return EMPTY_ATTACHMENTS;
      return "content" in message ? withFreshUrls(validAttachments, freshUrls) : validAttachments;
    }
    if (!rawAttachments?.length) return EMPTY_ATTACHMENTS;
    if ("content" in message) {
      const valid = attachmentsOf(message);
      return valid.length ? withFreshUrls(valid, freshUrls) : EMPTY_ATTACHMENTS;
    }
    return rawAttachments;
  }, [validAttachments, rawAttachments, freshUrls, pending]);
  const rawEmbeds = "content" in message ? (message.content as { embeds?: unknown }).embeds : message.embeds;
  const embeds = useMemo(() => {
    if (deleted || !Array.isArray(rawEmbeds) || !rawEmbeds.length) return EMPTY_EMBEDS;
    if ("content" in message) {
      const valid = embedsOf(message);
      return valid.length ? valid : EMPTY_EMBEDS;
    }
    return rawEmbeds;
  }, [rawEmbeds, deleted, pending]);
  const onViewAttachment = useCallback<ViewAttachment>(
    (attachmentId, anchor, onHideSpoiler) => {
      if (messageId) actions.viewFile(messageId)(attachmentId, anchor, onHideSpoiler);
    },
    [actions, messageId],
  );
  const onViewForwardAttachment = useCallback<ViewAttachment>(
    (attachmentId, anchor, onHideSpoiler) => {
      if (messageId) actions.viewFile(messageId, true)(attachmentId, anchor, onHideSpoiler);
    },
    [actions, messageId],
  );
  const onOpenForward = useCallback(
    (anchor: HTMLElement) => {
      if ("content" in latestMessage.current) actions.openConversation(latestMessage.current, anchor);
    },
    [actions],
  );
  const onShowReactors = useCallback(
    (emoji: string, anchor: HTMLElement) => {
      if (messageId) actions.showReactors(messageId, emoji, anchor);
    },
    [actions, messageId],
  );
  const onAddReaction = useCallback(
    (anchor: HTMLElement) => {
      if (!messageId) return;
      preloadReactionPicker();
      actions.toggleReactionPicker(messageId, anchor, inThread);
    },
    [actions, messageId, inThread],
  );
  const onDismissReactionError = useCallback(() => {
    if (messageId) actions.dismissReactionError(messageId);
  }, [actions, messageId]);
  // The full date and time on hover, delegated to HoverTips via data-tip so
  // hovering never swaps DOM nodes or re-renders the message row.
  const fullTime = hydrated ? messageFullTime(message.createdAt, dayFormatter, timeFormatter) : "";
  // A grouped row's header is for screen readers; its gutter clock takes the hover.
  const headerTime = (
    <time dateTime={message.createdAt} data-tip={!grouped && fullTime ? fullTime : undefined}>
      {hydrated ? messageTime(message.createdAt, timeFormatter, dateTimeFormatter) : ""}
    </time>
  );
  const run = runFirst === undefined ? undefined : { first: runFirst, count: runCount };
  const edited =
    "content" in message && !message.forward && !message.deletedAt && (message.revision ?? 1) > 1 ? (
      <button
        type="button"
        className="chat-edited"
        title={message.editedAt ? `Edited ${fullTimestamp(message.editedAt)}` : undefined}
        aria-label={`Message history, version ${message.revision}`}
        onClick={() => actions.openHistory(message.id)}
      >
        edited
      </button>
    ) : undefined;
  if (run && !runShown) {
    // Every message stays one list item, so history paging is unchanged.
    if (run.first !== message.clientMessageId) return <div className="chat-blocked-hidden" />;
    return (
      <div>
        {divider && (
          <div className="chat-date-divider">
            <time dateTime={message.createdAt}>{divider}</time>
          </div>
        )}
        <div className="chat-blocked-run">
          <Ban size={16} aria-hidden="true" />
          <span>{blockedLabel(run.count)}</span>
          <span aria-hidden="true">—</span>
          <button
            type="button"
            onClick={() => actions.toggleRun(run.first, true)}
            aria-label={`Show ${blockedLabel(run.count)}`}
            aria-expanded={false}
          >
            Show
          </button>
        </div>
      </div>
    );
  }
  const join = "content" in message && !deleted && isJoin(message);
  const emojiOpen = actionMode === "emoji";
  const groupStart = !join && !grouped && !divider && !newMessages && run?.first !== message.clientMessageId;
  const call = "content" in message && !deleted ? callOf(message) : undefined;
  if (call && "content" in message) {
    // A call record is a system line: no avatar, actions or reactions.
    const line = callLine(message, call, viewerId);
    const when = hydrated ? timeLabel(message.createdAt, timeFormatter) : "";
    return (
      <div
        data-motion-key={message.clientMessageId}
        data-motion-arrive={arriving ? "" : undefined}
        className={groupStart ? "chat-message-group-start" : undefined}
      >
        {divider && (
          <div className="chat-date-divider">
            <time dateTime={message.createdAt}>{divider}</time>
          </div>
        )}
        {newMessages && (
          <div className="chat-date-divider chat-new-messages" role="separator" aria-label="New messages">
            <span>New messages</span>
          </div>
        )}
        <article
          ref={row}
          className={`chat-call-record${arriving ? " chat-message-arrive" : ""}${jumpAt !== undefined ? " chat-message-jump-target" : ""}`}
          data-tone={line.tone}
          data-message-key={message.clientMessageId}
          data-message-id={message.id}
          aria-label={`${line.before}${message.author.name}${line.after} ${when}`}
        >
          <Phone className="chat-call-record-icon" size={18} aria-hidden="true" />
          <p aria-hidden="true">
            {line.before}
            <strong>{message.author.name}</strong>
            {line.after} <time dateTime={message.createdAt}>{when}</time>
          </p>
        </article>
      </div>
    );
  }
  return (
    <div
      data-motion-key={message.clientMessageId}
      data-motion-arrive={arriving ? "" : undefined}
      data-motion-pending={pending ? "" : undefined}
      className={groupStart ? "chat-message-group-start" : undefined}
    >
      {divider && (!run || run.first === message.clientMessageId) && (
        <div className="chat-date-divider">
          <time dateTime={message.createdAt}>{divider}</time>
        </div>
      )}
      {newMessages && (
        <div className="chat-date-divider chat-new-messages" role="separator" aria-label="New messages">
          <span>New messages</span>
        </div>
      )}
      <div className={run ? "chat-blocked-revealed" : undefined}>
        {divider && run && run.first !== message.clientMessageId && (
          <div className="chat-date-divider">
            <time dateTime={message.createdAt}>{divider}</time>
          </div>
        )}
        {run?.first === message.clientMessageId && (
          <div className="chat-blocked-run">
            <Ban size={16} aria-hidden="true" />
            <span>{blockedLabel(run.count)}</span>
            <span aria-hidden="true">—</span>
            <button
              type="button"
              onClick={() => actions.toggleRun(run.first, false)}
              aria-label={`Hide ${blockedLabel(run.count)}`}
              aria-expanded={true}
            >
              Hide
            </button>
          </div>
        )}
        <article
          ref={row}
          className={`chat-message${join ? " chat-message-join" : ""}${grouped ? " chat-message-grouped" : ""}${continued ? " chat-message-continued" : ""}${pending ? " chat-message-pending" : ""}${!pending && message.pin ? ` chat-message-pinned${message.pin.author.id === viewerId ? " chat-message-pinned-own" : ""}` : ""}${arriving ? " chat-message-arrive" : ""}${jumpAt !== undefined ? " chat-message-jump-target" : ""}${!pending && !message.pin && mentionsAccount(message, ownId) ? " chat-message-mentioned" : ""}${threadActive ? " chat-message-thread-active" : ""}${editing ? " chat-message-editing" : ""}`}
          data-message-key={message.clientMessageId}
          data-message-id={"id" in message ? message.id : undefined}
          data-has-reply={message.replyTo && !deleted ? "" : undefined}
          data-menu-open={actionMode ? "" : undefined}
          data-reply-to-me={
            !pending && !deleted && !!viewerId && message.replyTo?.author.id === viewerId && author?.id !== viewerId
          }
          // Not onPointerEnter: React skips it when the row turns up under a
          // still pointer, as it does when a menu covering it closes.
          onPointerOver={() => toolsRef.current?.setEngaged(true)}
          onFocus={() => toolsRef.current?.setEngaged(true)}
          // :hover follows the mouse events, which outlast a finger's pointer
          // events: a tap on a touchscreen laptop leaves the row hovered.
          onMouseLeave={(event) => {
            if (!event.currentTarget.contains(document.activeElement)) toolsRef.current?.setEngaged(false);
          }}
          onBlur={(event) => {
            const row = event.currentTarget;
            // A blurred window keeps its focus here, and shows it again on return.
            if (row.contains(event.relatedTarget) || row.contains(document.activeElement)) return;
            if (!row.matches(":hover")) toolsRef.current?.setEngaged(false);
          }}
          onPointerDown={(event) => {
            actions.cancelPress();
            if (
              !("content" in message) ||
              message.deletedAt ||
              event.pointerType === "mouse" ||
              !event.isPrimary ||
              (event.target as HTMLElement).closest("button, a")
            )
              return;
            // Keep transient feedback on this exact row, without rerendering
            // the virtualized timeline (or highlighting its channel/thread copy).
            actions.holdPress(
              event,
              (anchor) => {
                window.getSelection()?.removeAllRanges();
                actions.openActions(message.id, anchor, inThread);
              },
              true,
            );
          }}
          onPointerMove={actions.movePress}
          onPointerUp={actions.cancelPress}
          onPointerCancel={actions.cancelPress}
          onContextMenu={(event) => {
            if (
              !("content" in message) ||
              message.deletedAt ||
              (event.target as HTMLElement).closest("button, a, input, textarea")
            )
              return;
            if (!isTouchLayout() && window.getSelection()?.toString().trim()) return;
            event.preventDefault();
            actions.cancelPress();
            actions.suppressNextClick();
            actions.openActions(message.id, event.currentTarget, inThread);
          }}
          tabIndex={pending ? undefined : -1}
        >
          {!pending && !deleted && message.pin && (
            <PinMarker author={message.pin.author} viewerId={viewerId} actions={actions} />
          )}
          {message.replyTo && !deleted && (
            <ReplyContext
              motionKey={message.clientMessageId}
              reference={message.replyTo}
              hidden={replyHidden}
              onOpen={actions.openReply}
            />
          )}
          {join ? (
            <div className="chat-join-icon" aria-hidden="true">
              <UserPlus size={16} />
            </div>
          ) : grouped ? (
            // The run's avatar is above; show the time here on hover instead.
            <div className="chat-grouped-time" aria-hidden="true">
              <span data-tip={fullTime || undefined}>{compactTime(message.createdAt, timeFormatter)}</span>
            </div>
          ) : (
            <AuthorAvatar author={author} name={name} actions={actions} />
          )}
          <div>
            {join && "content" in message ? (
              <div className="chat-join-line">
                <span className="chat-join-face" aria-hidden="true">
                  <Avatar person={message.author} name={message.author.name} />
                </span>
                <p>
                  <button
                    type="button"
                    className="chat-join-name"
                    onClick={(event) => actions.openAuthor(message.author, event.currentTarget)}
                  >
                    {message.author.name}
                  </button>{" "}
                  joined the space.
                </p>
                {headerTime}
              </div>
            ) : (
              <>
                <header className={grouped ? "sr-only" : undefined}>
                  {grouped ? (
                    <strong>{author?.name ?? name}</strong>
                  ) : (
                    <AuthorName author={author} name={name} actions={actions} />
                  )}
                  {author?.admin && <AdminBadge />}
                  {author?.isGuest && <span>Guest</span>}
                  {headerTime}
                  {!grouped && edited}
                  {!grouped && editing && (
                    <span className="chat-editing-badge">
                      <Pencil size={11} aria-hidden="true" />
                      Editing
                    </span>
                  )}
                </header>
                {grouped && editing && (
                  <div className="chat-editing-grouped-row">
                    <span className="chat-editing-badge">
                      <Pencil size={11} aria-hidden="true" />
                      Editing
                    </span>
                  </div>
                )}
                {!inThread && message.threadRootId && (
                  <button
                    type="button"
                    className="chat-thread-context"
                    onMouseEnter={() => actions.prefetchThread(message.threadRootId!)}
                    onFocus={() => actions.prefetchThread(message.threadRootId!)}
                    // Touch has no hover: start reading the thread as the finger lands.
                    onPointerDown={() => actions.prefetchThread(message.threadRootId!)}
                    onClick={() => actions.openThread(message.threadRootId!)}
                  >
                    Replied to a thread · View thread
                  </button>
                )}
                {deleted && <p className="chat-message-deleted">This message was deleted.</p>}
                {!("content" in message) || message.content.text ? (
                  <div className="chat-message-text">
                    {"content" in message ? (
                      <MessageText
                        text={message.content.text}
                        mentions={message.content.mentions}
                        mentionNames={mentionNames}
                        actions={actions}
                      />
                    ) : (
                      <MessageText text={message.text} mentionNames={mentionNames} actions={actions} />
                    )}
                    {/* Compact rows have no header, so the marker follows the text. */}
                    {grouped && edited && <> {edited}</>}
                  </div>
                ) : (
                  grouped && edited && <div className="chat-message-text">{edited}</div>
                )}
                {!deleted && <MessageGif content={"content" in message ? message.content : message} />}
                {attachments.length > 0 && (
                  <MessageAttachments
                    attachments={attachments}
                    progress={attachmentProgress}
                    localPreviews={localPreviews}
                    onExpired={pending ? undefined : actions.refreshUrls}
                    onView={messageId ? onViewAttachment : undefined}
                  />
                )}
                {embeds.length > 0 && <MessageEmbeds embeds={embeds} />}
                {"content" in message && !deleted && !pending && message.content.text.includes("/m/") && (
                  <MessageLinkCards text={message.content.text} />
                )}
                {"content" in message && reportsFeedback(message) && (
                  <p className="chat-feedback-note">Caper team has been notified 🫡</p>
                )}
                {"content" in message && !deleted && message.forward && (
                  <ForwardCard message={message} onOpen={onOpenForward} onView={onViewForwardAttachment} />
                )}
              </>
            )}
            {"content" in message && (
              <>
                {!editing && (
                  <MessageTools
                    ref={toolsRef}
                    message={message}
                    inThread={inThread}
                    viewerId={viewerId}
                    canReact={canReact}
                    canAct={canAct}
                    readOnly={readOnly}
                    deleted={deleted}
                    actionMode={actionMode}
                    actions={actions}
                  />
                )}
                {!deleted && (!!message.reactions?.length || !!reactionSave?.error) && (
                  <MessageReactions
                    message={message}
                    channelId={channelId}
                    authorId={viewerId}
                    readOnly={!canReact || !canAct}
                    save={reactionSave}
                    onReact={actions.react}
                    onShowReactors={onShowReactors}
                    pickerOpen={emojiOpen}
                    onAddReaction={onAddReaction}
                    onDismissError={onDismissReactionError}
                  />
                )}
                {!inThread && !message.threadRootId && !!message.thread?.replyCount && (
                  <button
                    type="button"
                    className="chat-thread-summary"
                    onMouseEnter={() => actions.prefetchThread(message.id)}
                    onFocus={() => actions.prefetchThread(message.id)}
                    onPointerDown={(event) => {
                      actions.prefetchThread(message.id);
                      if (event.pointerType === "mouse" || !event.isPrimary || event.button !== 0) return;
                      event.currentTarget.dataset.pressing = "true";
                      event.currentTarget.setPointerCapture(event.pointerId);
                    }}
                    onPointerUp={(event) => delete event.currentTarget.dataset.pressing}
                    onPointerCancel={(event) => delete event.currentTarget.dataset.pressing}
                    onLostPointerCapture={(event) => delete event.currentTarget.dataset.pressing}
                    onContextMenu={(event) => event.preventDefault()}
                    onClick={() => actions.openThread(message.id)}
                    aria-label={`View thread with ${message.thread.replyCount} ${message.thread.replyCount === 1 ? "reply" : "replies"}${threadUnread ? ", unread" : ""}`}
                  >
                    <span className="chat-thread-avatars">
                      {message.thread.participants.map((person) => (
                        <span key={person.id} title={person.name}>
                          <Avatar person={person} name={person.name} />
                        </span>
                      ))}
                    </span>
                    <strong>
                      {message.thread.replyCount} {message.thread.replyCount === 1 ? "reply" : "replies"}
                    </strong>
                    {threadUnread && <span className="chat-thread-unread">Unread</span>}
                    <span>View thread</span>
                  </button>
                )}
              </>
            )}
            {/* A pending thread reply shows its status beside the thread composer. */}
            {pending && !inThread && sendError && (
              <div className="chat-send-status chat-send-error" role="alert">
                <span>
                  {!sendUploadFailed && (sendRejected ? "Not sent. " : "May not have sent. ")}
                  {sendError}
                </span>
                {sendRejected ? (
                  <>
                    <button
                      type="button"
                      disabled={editBlocked}
                      title={editBlocked ? "Clear your current draft to edit this message." : undefined}
                      onClick={actions.editRejected}
                    >
                      Edit
                    </button>
                    <button type="button" onClick={actions.discardRejected}>
                      Dismiss
                    </button>
                  </>
                ) : (
                  <>
                    <button type="button" onClick={actions.retrySend}>
                      {sendUploadFailed ? "Retry" : "Retry send"}
                    </button>
                    <button type="button" onClick={actions.dismissPending}>
                      Dismiss
                    </button>
                  </>
                )}
              </div>
            )}
          </div>
        </article>
      </div>
    </div>
  );
}

interface MessageToolsHandle {
  setEngaged(engaged: boolean): void;
}

/**
 * Isolated hover/focus toolbar: toggling `engaged` when the pointer enters or
 * leaves a row re-renders only these buttons, never the message body,
 * attachments, embeds, or reactions.
 */
const MessageTools = memo(function MessageTools({
  ref,
  message,
  inThread,
  viewerId,
  canReact,
  canAct,
  readOnly,
  deleted,
  actionMode,
  actions,
}: {
  ref?: Ref<MessageToolsHandle>;
  message: ChatMessage;
  inThread: boolean;
  viewerId?: string;
  canReact: boolean;
  canAct: boolean;
  readOnly: boolean;
  deleted: boolean;
  actionMode?: "actions" | "emoji";
  actions: RowActions;
}) {
  // The action buttons are always in the row, for Tab and screen readers, but
  // hidden until the pointer or focus is in it. Their icons were a third of each
  // row's elements, so only a row that shows its buttons draws them.
  const [engaged, setEngaged] = useState(false);
  const engagedRef = useRef(false);
  useImperativeHandle(
    ref,
    () => ({
      setEngaged(next: boolean) {
        if (engagedRef.current === next) return;
        engagedRef.current = next;
        setEngaged(next);
      },
    }),
    [],
  );
  const tools = useSyncExternalStore(subscribeToolsShown, toolsAlwaysShown, () => false) || engaged || !!actionMode;
  const latestQuick = useQuickReactions();
  // A new quick-reaction list waits until the pointer and focus leave, so a
  // button never moves under them.
  const [quickReactions, setQuickReactions] = useState(latestQuick);
  if (!engaged && !actionMode && quickReactions.join() !== latestQuick.join()) setQuickReactions(latestQuick);
  const emojiOpen = actionMode === "emoji";
  return (
    <div className="chat-message-tools" role="group" aria-label={`Actions for ${message.author.name}'s message`}>
      {canReact &&
        canAct &&
        viewerId &&
        !deleted &&
        quickReactions.map((emoji) => {
          const mine = !!message.reactions?.some(
            (reaction) => reaction.emoji === emoji && reaction.authorIds.includes(viewerId),
          );
          return (
            <button
              type="button"
              key={emoji}
              className="chat-quick-reaction"
              aria-label={`React with ${emoji}`}
              title={`React with ${emoji}`}
              aria-pressed={mine}
              onClick={() => void actions.react(message.id, emoji, !mine)}
            >
              {tools && <img src={emojiAsset(emojiCode(emoji))} width={20} height={20} alt="" decoding="async" />}
            </button>
          );
        })}
      {!inThread && (
        <button
          type="button"
          className="chat-reply-thread"
          aria-label={`Reply in thread to ${message.author.name}`}
          title="Reply in thread"
          onMouseEnter={() => actions.prefetchThread(message.threadRootId ?? message.id)}
          onFocus={() => actions.prefetchThread(message.threadRootId ?? message.id)}
          onPointerDown={() => actions.prefetchThread(message.threadRootId ?? message.id)}
          onClick={() => actions.openThread(message.threadRootId ?? message.id, true)}
        >
          {tools && <Thread size={16} aria-hidden="true" />}
        </button>
      )}
      {!readOnly && canAct && !deleted && (
        <ReplyButton message={message} inThread={inThread} actions={actions} icon={tools} />
      )}
      {!deleted && (
        <>
          {canReact && (
            <button
              type="button"
              className="chat-add-reaction"
              onClick={(event) => actions.toggleReactionPicker(message.id, event.currentTarget, inThread)}
              onMouseEnter={() => {
                if (viewerId && canAct) preloadReactionPicker();
              }}
              onFocus={preloadReactionPicker}
              disabled={!viewerId || !canAct}
              aria-label="Add reaction"
              title="Add reaction"
              aria-haspopup="dialog"
              aria-expanded={emojiOpen}
            >
              {tools && <SmilePlus size={16} aria-hidden="true" />}
            </button>
          )}
          <button
            type="button"
            className="chat-message-actions-trigger"
            aria-label={`Message actions for ${message.author.name}`}
            title="More actions"
            aria-haspopup="dialog"
            aria-expanded={actionMode === "actions"}
            onClick={(event) => actions.toggleActions(message.id, event.currentTarget, inThread)}
          >
            <MoreHorizontal size={16} aria-hidden="true" />
          </button>
        </>
      )}
    </div>
  );
});

function ReplyButton({
  message,
  inThread,
  actions,
  icon,
}: {
  message: ChatMessage;
  inThread: boolean;
  actions: RowActions;
  icon: boolean;
}) {
  return (
    <button
      type="button"
      className="chat-reply-message"
      aria-label={`Reply to ${message.author.name}`}
      title="Reply"
      disabled={useContext(SendPendingContext)}
      onClick={() => actions.reply(message, inThread)}
    >
      {icon && <Reply size={16} aria-hidden="true" />}
    </button>
  );
}

/** One conversation row, re-rendered only when one of its own props changes. */
const MessageRow = memo(MessageRowView);
export default MessageRow;
