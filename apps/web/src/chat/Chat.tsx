import {
  lazy,
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import { LazyBoundary } from "../components/LazyBoundary.tsx";
import { flushSync } from "react-dom";
import { ArrowRight, ChevronDown, MoreHorizontal, Pin, UserPlus, X } from "lucide-react";
import {
  FloatingFocusManager,
  FloatingOverlay,
  FloatingPortal,
  useDismiss,
  useFloating,
  useInteractions,
  useRole,
} from "@floating-ui/react";
import { Virtuoso, type VirtuosoHandle, type ListProps, type ContextProp } from "react-virtuoso";
import {
  ChatClient,
  chatErrorMessage,
  initialChatView,
  prefetchThreadSubscription,
  rememberedAccountSession,
  type PendingChatMessage,
} from "./client.ts";
import { getRememberedAccount, subscribeAccount } from "../account/client.ts";
import { subscribeProfiles } from "../account/profiles.ts";
import { setConversationTitle } from "../account/app-badge.ts";
import { shellPoll, wakeGapMs } from "../account/shell-poll.ts";
import type { ReactionSave } from "./MessageReactions.tsx";
import MessageActions, {
  preloadReactionPicker,
  refreshQuickReactions,
  type MessageActionTarget,
} from "./MessageActions.tsx";
import type { ReactorsTarget } from "./ReactorsPanel.tsx";
import { lastEditableMessage } from "./edits.ts";
import MessageSkeleton from "./MessageSkeleton.tsx";
import MessageGif from "./MessageGif.tsx";
import { MessageEmbeds } from "./Embeds.tsx";
import { embedsOf } from "./embeds.ts";
import { gifOf } from "./klipy.ts";
import { ForwardCard, type ForwardTarget } from "./Forwarding.tsx";
import { Arrivals, useArrivalTap } from "./arrivals.ts";
import { haptics } from "../haptics.ts";
import { useTimelineMotion } from "./useTimelineMotion.ts";
import {
  clockOptions,
  dateDivider,
  dateFormatter,
  dayFormatter,
  messageDateTimeFormatter,
  useDateFormat,
  useTimeFormat,
} from "./dates.ts";
import { channelNewMessagesId, groupsWithPrevious, isJoin } from "./grouping.ts";
import { replyReference, ReplyContext, ReplyDraft } from "./Replies.tsx";
import MessageRow, {
  AuthorAvatar,
  AuthorName,
  isTouchLayout,
  MessageText,
  PinMarker,
  timeLabel,
  withFreshUrls,
  type FreshUrls,
  type RowActions,
} from "./MessageRow.tsx";
import {
  attachmentsOf,
  isChannelMessage,
  sequence,
  type ChatAttachment,
  type ChatAuthor,
  type ChatMessage,
  type ChatReplyReference,
  type GeneralChatHistory,
} from "./types.ts";
import { MessageAttachments, type DraftAttachment, type DraftEditing, type LocalPreview } from "./Attachments.tsx";
import type { ViewerTarget } from "./MediaViewer.tsx";
import { MediaPreviewContext } from "./MediaPreviewContext.ts";
import { SendPendingContext } from "./SendPendingContext.ts";
import JumpToLatest from "./JumpToLatest.tsx";
import DropOverlay from "./DropOverlay.tsx";
import { carriesFiles } from "./drop.ts";
import type { ChatEmbed } from "./embeds.ts";
import {
  MAX_ATTACHMENTS,
  REMOVAL_GRACE_MS,
  AttachmentUpload,
  fileSource,
  loadUploadSettings,
  refreshAttachmentUrls,
  rememberedUploadSettings,
  UploadError,
} from "./uploads.ts";
import {
  getVoiceSendOnStop,
  isVoiceAttachment,
  subscribeVoiceSendOnStop,
  VOICE_LABEL,
  type VoiceRecording,
} from "./voice.ts";
import type { VoiceComposer } from "./VoiceRecorder.tsx";
import { loadEditableKind, type CompressionSettings } from "./upload-settings.ts";
import { appGateway, type PresenceStatus } from "../gateway/client.ts";
import Avatar, { type AvatarPerson } from "../components/Avatar";
import GroupAvatar from "../components/GroupAvatar";
import SquishyCaper from "../components/SquishyCaper";
import Composer, { countCodePoints, type ComposerEdit, type ComposerHandle } from "./Composer.tsx";
import {
  deviceTimeZone,
  getScheduled,
  receiveScheduled,
  scheduleWhenInSentence,
  subscribeScheduled,
} from "./scheduled.ts";

type ThreadPanelComponent = typeof import("./ThreadPanel.tsx").default;
let loadedThreadPanel: ThreadPanelComponent | undefined;
let threadPanelPromise: Promise<{ default: ThreadPanelComponent }> | undefined;
const loadThreadPanel = () =>
  (threadPanelPromise ??= import("./ThreadPanel.tsx").then(
    (module) => {
      loadedThreadPanel = module.default;
      return module;
    },
    (error) => {
      threadPanelPromise = undefined;
      throw error;
    },
  ));
const LazyThreadPanel = lazy(loadThreadPanel);
const MediaViewer = lazy(() => import("./MediaViewer.tsx"));
const ReactorsPanel = lazy(() => import("./ReactorsPanel.tsx"));
const DeleteMessage = lazy(() => import("./DeleteMessage.tsx"));
const MessageHistory = lazy(() => import("./MessageHistory.tsx"));
const ForwardPicker = lazy(() => import("./ForwardModals.tsx").then((module) => ({ default: module.ForwardPicker })));
const ForwardConversation = lazy(() =>
  import("./ForwardModals.tsx").then((module) => ({ default: module.ForwardConversation })),
);
const LazyScheduledBar = lazy(() =>
  import("./ScheduleMessage.tsx").then((module) => ({ default: module.ScheduledBar })),
);

function ScheduledBarSlot({ channelId }: { channelId?: string }) {
  const all = useSyncExternalStore(subscribeScheduled, getScheduled, getScheduled);
  if (!channelId || !all.some((item) => item.channelId === channelId)) return null;
  return (
    <LazyBoundary resetKey={channelId}>
      <LazyScheduledBar channelId={channelId} />
    </LazyBoundary>
  );
}
import { useTimelineKeyboardDismiss } from "./useTimelineKeyboardDismiss.ts";
import {
  applyServerFiles,
  readDraft,
  reportStagedFiles,
  saveDraft,
  showDraftFiles,
  showStagedFiles,
  stagedFileChanged,
  stagedUrls,
  stashStagedFiles,
  takeStagedFiles,
} from "./drafts.ts";
import { mentionCardPerson, type MentionCandidate, type MentionCardPerson } from "./mentions.ts";
import MentionCard, { DirectPeerHeaderMenu, type MentionCardTarget } from "./MentionCard.tsx";
import { blockedAuthor, blockedRuns, type BlockedRun } from "./blocked.ts";
import { typingIndicator } from "./typing.ts";
import ReactionEmoji from "./ReactionEmoji.tsx";
import { unblock, useBlockedIds } from "../spaces/blocks.ts";
import { takeChannelUnread, type Space, type UnreadSpace } from "../spaces/client.ts";
import { klipyConfig, shareKlipy, type ChatGif } from "./klipy.ts";
import { useComposerOverlap, useTimelineViewportResize } from "./useComposerOverlap.ts";
import "./chat.css";

// Virtuoso's prepend index is local bookkeeping, never the bigint server cursor.
const INITIAL_ITEM_INDEX = 1_000_000_000;
/** How long an unconfirmed send waits before each automatic retry. */
const SEND_RETRY_DELAYS_MS = [3_000, 10_000, 30_000];
/** Older history starts loading this many rows before the reader reaches the top (a page is 50). */
const OLDER_PREFETCH_ROWS = 25;

const NO_CANDIDATES: MentionCandidate[] = [];

/** The channel permissions the conversation's controls follow. */
export interface MessageAccess {
  send: boolean;
  attach: boolean;
  react: boolean;
  pin: boolean;
  /** Delete other people's messages. */
  manageMessages: boolean;
}
const FULL_ACCESS: MessageAccess = { send: true, attach: true, react: true, pin: true, manageMessages: false };
const SEND_DENIED = "You don’t have permission to send messages in this channel.";
/** In place of [SEND_DENIED] for the app-review account, which only reads spaces it doesn’t own. */
const REVIEW_SEND_DENIED =
  "We got complaints from a few people, so this review account can only read spaces it doesn’t own. Create your own space to test sending messages.";

/** Whether keys at this element belong to something other than the composer:
 * another field, a dialog, an open menu, or a focused interactive control. */
function elsewhere(element: Element | null) {
  if (document.querySelector("dialog[open], [aria-modal='true']")) return true;
  if (!element || element === document.body) return false;
  return (
    element.matches(
      "input, textarea, select, button, a, summary, [role='button'], [role='tab'], [role='menuitem'], [contenteditable]:not([contenteditable='false'])",
    ) || !!element.closest("dialog, [role='dialog'], [role='menu'], [role='listbox'], details[open], nav, aside")
  );
}

const noSubscribe = () => () => {};

/** Where to open a conversation: a loaded message or just its identity (a notification, a feedback report). */
export type FocusTarget = Pick<GeneralChatHistory["messages"][number], "id" | "channelId" | "threadRootId">;

interface HistoryContext {
  hasMore: boolean;
  loadingOlder: boolean;
  olderError?: string;
  loadOlder: () => void;
  onListReady?: () => void;
  /** A jump's window that stops short of the live end; Jump to latest returns to it. */
  newer?: { loading?: boolean; error?: string; load: () => void };
}

function HistoryHeader({ context }: { context?: HistoryContext }) {
  return (
    <div className="chat-history" role="status">
      {context?.olderError ? (
        <>
          <span>Couldn’t load older messages.</span>
          <button type="button" onClick={context.loadOlder}>
            Retry
          </button>
        </>
      ) : context?.hasMore ? (
        <button type="button" disabled={context.loadingOlder} onClick={context.loadOlder}>
          {context.loadingOlder ? "Loading…" : "Load older messages"}
        </button>
      ) : (
        <span>Beginning of conversation</span>
      )}
    </div>
  );
}

function MessageList({ context, children, ...props }: ListProps & ContextProp<HistoryContext>) {
  // Virtuoso deliberately hides its items while finding the initial scroll
  // position. Hand over from the real-message preview before the next paint.
  useLayoutEffect(() => {
    if (Array.isArray(children) && children.length && props.style?.visibility !== "hidden") context?.onListReady?.();
  }, [children, props.style?.visibility, context?.onListReady]);
  // Bottom-aligned short histories keep the history header directly above the
  // first message (see .chat-scroller in chat.css), not at the top of the pane.
  const style = props.style?.marginTop === "auto" ? { ...props.style, marginTop: 0 } : props.style;
  return (
    <div {...props} style={style} className="chat-motion-clip">
      {children}
    </div>
  );
}

/** Pages a detached window toward the live end, clear of the Jump to latest toast over it. */
function HistoryFooter({ context }: { context?: HistoryContext }) {
  const newer = context?.newer;
  if (!newer) return <div className="chat-list-tail" aria-hidden="true" />;
  return (
    <div className="chat-history chat-history-newer" role="status">
      {newer.error && <span>{newer.error}</span>}
      <button type="button" disabled={newer.loading} onClick={newer.load}>
        {newer.loading ? "Loading…" : newer.error ? "Retry newer messages" : "Load newer messages"}
      </button>
    </div>
  );
}

const listComponents = { Header: HistoryHeader, List: MessageList, Footer: HistoryFooter };
const INCREASE_VIEWPORT_BY = { top: 250, bottom: 150 };
const EMPTY_BLOCKED_RUNS = new Map<string, BlockedRun>();
const computeMessageItemKey = (_index: number, message: ChatMessage | PendingChatMessage) =>
  `${message.author?.id ?? "pending"}:${message.clientMessageId}`;
// Computed border-box sizes retain subpixels without the homepage window's
// transform scale. In the unscaled app, getBoundingClientRect() matches
// offsetHeight/offsetWidth within 1px (subpixel-accurate) without forcing
// getComputedStyle() style resolution; fall back only when CSS-scaled.
const measureItem = (element: HTMLElement, field: "offsetHeight" | "offsetWidth") => {
  const rect = element.getBoundingClientRect();
  const size = field === "offsetHeight" ? rect.height : rect.width;
  const offset = element[field];
  if (offset > 0 && Math.abs(size - offset) <= 1) return size;
  return parseFloat(getComputedStyle(element)[field === "offsetHeight" ? "height" : "width"]);
};

/** Returns a stable per-row slice of `source` containing only entries for `attachments`, or undefined if none match. */
function pickForAttachments<V>(
  attachments: ChatAttachment[] | undefined,
  source: Record<string, V>,
  cache: Map<string, Record<string, V>>,
  cacheKey: string,
): Record<string, V> | undefined {
  if (!attachments?.length) {
    cache.delete(cacheKey);
    return undefined;
  }
  let matched = 0;
  for (const attachment of attachments) {
    if (source[attachment.id] !== undefined) matched++;
  }
  if (matched === 0) {
    cache.delete(cacheKey);
    return undefined;
  }
  const previous = cache.get(cacheKey);
  if (previous && Object.keys(previous).length === matched) {
    let same = true;
    for (const attachment of attachments) {
      const value = source[attachment.id];
      if (value !== undefined && previous[attachment.id] !== value) {
        same = false;
        break;
      }
    }
    if (same) return previous;
  }
  const next: Record<string, V> = {};
  for (const attachment of attachments) {
    const value = source[attachment.id];
    if (value !== undefined) next[attachment.id] = value;
  }
  cache.set(cacheKey, next);
  return next;
}
/** A message row's top below the scroller's top edge, in layout pixels (the homepage window is scaled). */
function messageOffset(scroller: HTMLElement, key: string, row?: Element | null) {
  row ??= scroller.querySelector(`.chat-message[data-message-key="${CSS.escape(key)}"]`);
  if (!row) return undefined;
  const bounds = scroller.getBoundingClientRect();
  return (row.getBoundingClientRect().top - bounds.top) / (bounds.height / scroller.offsetHeight || 1);
}
/** The first message row the reader can see, with its offset. */
function topMessage(scroller: HTMLElement | null) {
  if (!scroller) return undefined;
  const top = scroller.getBoundingClientRect().top;
  const row = [...scroller.querySelectorAll<HTMLElement>(".chat-message[data-message-key]")].find(
    (item) => item.getBoundingClientRect().bottom > top,
  );
  const key = row?.dataset.messageKey;
  const offset = key ? messageOffset(scroller, key, row) : undefined;
  return key && offset !== undefined ? { key, offset } : undefined;
}

/**
 * A stable object whose methods call the latest committed render's handlers,
 * so memoized rows can keep one `actions` prop for the conversation's lifetime.
 */
function useLatestActions<T extends object>(handlers: T): T {
  const latest = useRef(handlers);
  useLayoutEffect(() => {
    latest.current = handlers;
  });
  const [stable] = useState(
    () =>
      Object.fromEntries(
        Object.keys(handlers).map((key) => [
          key,
          (...args: unknown[]) => (latest.current[key as keyof T] as (...args: unknown[]) => unknown)(...args),
        ]),
      ) as T,
  );
  return stable;
}

function PinsDialog({
  children,
  onClose,
  actionsOpen,
}: {
  children: ReactNode;
  onClose: () => void;
  actionsOpen: boolean;
}) {
  const { refs, context } = useFloating({
    open: true,
    onOpenChange: (open) => {
      if (!open) onClose();
    },
  });
  const { getFloatingProps } = useInteractions([useDismiss(context, { enabled: !actionsOpen }), useRole(context)]);
  return (
    <FloatingPortal>
      <FloatingOverlay lockScroll className="chat-forward-overlay chat-pins-overlay">
        <FloatingFocusManager context={context} disabled={actionsOpen}>
          <section
            ref={refs.setFloating}
            className="chat-forward-dialog chat-pins-dialog"
            aria-label="Pinned messages"
            {...getFloatingProps()}
          >
            <header className="chat-reaction-picker-heading">
              <strong>Pins</strong>
              <button type="button" aria-label="Close pins" title="Close" onClick={onClose}>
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

const EMPTY_DRAFTS: DraftAttachment[] = [];

function Chat({
  name,
  signedIn,
  accountId,
  identityReady,
  channelId,
  spaceId,
  channelName: expectedChannelName,
  direct = false,
  directPeerId,
  directPeer,
  directGroup,
  initialDirectUnread,
  team = false,
  onReadCursor,
  onMarkUnread,
  readActive = true,
  initialHistory,
  initialHistoryError,
  showTitle = false,
  headerLeading,
  headerBelow,
  headerCenter,
  headerActions,
  headerMenu,
  headerSubtitle,
  readOnly = false,
  access = FULL_ACCESS,
  composerNotice,
  composerBanner,
  onBlockAuthor,
  onAuthorChange,
  onHistoryChange,
  onLocalPresenceChange,
  onOnlineChange,
  onThreadChange,
  mentionMembers,
  mentionDirectory = NO_CANDIDATES,
  onMessagePerson,
  profileSpaces,
  onOpenForward,
  focusMessage,
  focusThread = false,
  visitor = false,
  onSent,
  onInvitePeople,
}: {
  name: string;
  signedIn: boolean;
  /** Known viewer identity, independent of the chat sending capability. */
  accountId?: string;
  identityReady: boolean;
  channelId?: string;
  /** The channel's space; DMs have none. */
  spaceId?: string;
  channelName?: string;
  direct?: boolean;
  directPeerId?: string;
  directPeer?: AvatarPerson & {
    id?: string;
    username?: string;
    displayName?: string;
    admin?: boolean;
    team?: boolean;
  };
  /** A group DM's members, for its header picture and empty state. */
  directGroup?: { members: (AvatarPerson & { id: string; displayName: string })[] };
  initialDirectUnread?: { readSeq: string; lastSeq: string };
  /** A DM with the Caper account, which the feedback team answers. */
  team?: boolean;
  onReadCursor?: (seq: string) => void;
  /** Mark unread in the channel or DM: moves the read position back to `seq`. */
  onMarkUnread?: (seq: string) => Promise<void>;
  readActive?: boolean;
  initialHistory?: GeneralChatHistory;
  initialHistoryError?: string;
  showTitle?: boolean;
  headerLeading?: ReactNode;
  /** Phones: a strip under the header carrying voice (your call, or this channel's live room). */
  headerBelow?: ReactNode;
  /** Centered between the channel title and the right-hand actions (e.g. search bar). */
  headerCenter?: ReactNode;
  headerActions?: ReactNode;
  /** Phones fold Pins and these items into the menu their channel name opens. */
  headerMenu?: ReactNode;
  /** A line under the name on phones, such as member and voice counts. */
  headerSubtitle?: ReactNode;
  readOnly?: boolean;
  /** What the viewer's channel permissions allow; DMs and older servers allow everything. */
  access?: MessageAccess;
  composerNotice?: ReactNode;
  /** Shown above an active composer. */ composerBanner?: ReactNode;
  /** Offers Block in message actions; the caller confirms. */ onBlockAuthor?: (author: ChatAuthor) => void;
  onAuthorChange?: (author: ChatAuthor) => void;
  onHistoryChange?: (history: GeneralChatHistory) => void;
  onLocalPresenceChange?: (status: PresenceStatus) => void;
  onOnlineChange?: (online: boolean) => void;
  /** Whether a thread panel is open beside the conversation. */
  onThreadChange?: (open: boolean) => void;
  /** People `@` can suggest; undefined until loaded. */ mentionMembers?: MentionCandidate[];
  /** Profile-card lookup, most specific first. */ mentionDirectory?: MentionCandidate[];
  onMessagePerson?: (username: string) => Promise<void>;
  profileSpaces?: (personId: string) => Space[];
  onOpenForward?: (message: GeneralChatHistory["messages"][number]) => Promise<boolean>;
  focusMessage?: FocusTarget;
  /** Also open a focused channel message's own thread, where replies to it belong. */
  focusThread?: boolean;
  /** The Caper team, taking part without having joined: the header also names the space. */
  visitor?: boolean;
  /** After one of the viewer's messages (or thread replies) is accepted. */
  onSent?: () => void;
  /** Shown in a solo space's empty channel so creators can invite friends in one click. */
  onInvitePeople?: () => void;
}) {
  const [state, setState] = useState(() =>
    initialChatView(
      initialHistory,
      initialHistoryError,
      signedIn ? rememberedAccountSession(accountId, name)?.author : undefined,
    ),
  );
  useEffect(() => {
    // Start code/data and opening-grid artwork together, without waiting for a
    // sending session or a pointer hover (which touch clients never provide).
    // Idle time, so ~130 image decodes don't compete with the first chat paint.
    if (!signedIn || readOnly) return;
    if (typeof requestIdleCallback !== "function") {
      const timer = setTimeout(preloadReactionPicker, 2_000);
      return () => clearTimeout(timer);
    }
    const idle = requestIdleCallback(preloadReactionPicker, { timeout: 2_000 });
    return () => cancelIdleCallback(idle);
  }, [signedIn, readOnly]);
  const viewerId = accountId ?? state.author?.id;
  const canSend = !readOnly && access.send;
  const reviewAccount = useSyncExternalStore(
    subscribeAccount,
    () => !!getRememberedAccount()?.reviewAccount,
    () => false,
  );
  const sendDenied = reviewAccount ? REVIEW_SEND_DENIED : SEND_DENIED;
  const canReact = !readOnly && access.react;
  const [showConnectionStatus, setShowConnectionStatus] = useState(false);
  const [firstItemIndex, setFirstItemIndex] = useState(INITIAL_ITEM_INDEX);
  // The composer owns the draft; the conversation only needs to know one exists.
  const composerRef = useRef<ComposerHandle>(null);
  const keyboardDismiss = useTimelineKeyboardDismiss("chat-message");
  const [hasDraft, setHasDraft] = useState(false);
  const [replyTargets, setReplyTargets] = useState<Record<string, ChatReplyReference | undefined>>({});
  const replyTargetsRef = useRef(replyTargets);
  replyTargetsRef.current = replyTargets;
  const setReplyTarget = (root: string, reference?: ChatReplyReference) =>
    setReplyTargets((current) => ({ ...current, [root]: reference }));
  useLayoutEffect(() => {
    if (state.pendingSend) setReplyTarget(state.pendingSend.threadRootId ?? "channel", undefined);
  }, [state.pendingSend?.clientMessageId]);
  // Clear a reply target automatically if the referenced message is deleted while drafting.
  useEffect(() => {
    const current = replyTargetsRef.current;
    if (!Object.values(current).some(Boolean)) return;
    setReplyTargets((prev) => {
      let changed = false;
      const next = { ...prev };
      for (const [key, reference] of Object.entries(prev)) {
        if (!reference) continue;
        const message = state.messages.find((item) => item.id === reference.id);
        if (message?.deletedAt) {
          next[key] = undefined;
          changed = true;
        }
      }
      return changed ? next : prev;
    });
  }, [state.messages]);
  const clientRef = useRef<ChatClient | undefined>(undefined);
  const followUpdatedRows = useRef(false);
  const [actionTarget, setActionTarget] = useState<MessageActionTarget>();
  const [reactorsTarget, setReactorsTarget] = useState<ReactorsTarget>();
  const [forwardTarget, setForwardTarget] = useState<ForwardTarget>();
  const [conversationTarget, setConversationTarget] = useState<ForwardTarget>();
  const openingForward = useRef(false);
  const [editSession, setEditSession] = useState<{
    message: ChatMessage;
    target: string;
    focusKey: number;
    text: string;
    attachments: DraftAttachment[];
    gif?: ChatGif;
    gifQuery?: string;
    saving: boolean;
    waiting?: boolean;
    error?: string;
    attachError?: string;
  }>();
  const latestEdit = useRef(editSession);
  latestEdit.current = editSession;
  const editUploads = useRef(new Map<string, AttachmentUpload>());
  const editObjectUrls = useRef(new Set<string>());
  const clearEditUploads = useCallback((cancel: boolean) => {
    for (const upload of editUploads.current.values()) upload.release(cancel);
    editUploads.current.clear();
    for (const url of editObjectUrls.current) URL.revokeObjectURL(url);
    editObjectUrls.current.clear();
  }, []);
  const cancelEdit = useCallback(() => {
    clearEditUploads(true);
    setEditSession(undefined);
  }, [clearEditUploads]);
  useEffect(() => () => clearEditUploads(true), [clearEditUploads]);
  const [historyTarget, setHistoryTarget] = useState<string>();
  const [deleteTarget, setDeleteTarget] = useState<string>();
  const [viewerTarget, setViewerTarget] = useState<ViewerTarget>();
  // Confirmations such as "Text copied." show briefly; `key` restarts the timer when repeated.
  const [actionStatus, setActionStatusState] = useState<{
    text: string;
    key: number;
  }>();
  const setActionStatus = (text: string) =>
    setActionStatusState(text ? (current) => ({ text, key: (current?.key ?? 0) + 1 }) : undefined);
  useEffect(() => {
    if (!actionStatus) return;
    const timer = setTimeout(() => setActionStatusState(undefined), 3_000);
    return () => clearTimeout(timer);
  }, [actionStatus?.key]);
  const [reactionSaves, setReactionSaves] = useState<Record<string, ReactionSave | undefined>>({});
  const [mentionCard, setMentionCard] = useState<MentionCardTarget>();
  const hoverAuthorTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const cancelHoverAuthor = useCallback(() => {
    clearTimeout(hoverAuthorTimer.current);
    hoverAuthorTimer.current = undefined;
  }, []);
  useEffect(() => cancelHoverAuthor, [cancelHoverAuthor]);
  const [showPins, setShowPins] = useState(false);
  const [jumping, setJumping] = useState<string>();
  const [jumpError, setJumpError] = useState<string>();
  /** The message a jump landed on, and when (performance.now()), so its highlight fades on the same clock. */
  const [jumpMessage, setJumpMessage] = useState<{ id: string; at: number }>();
  // Mark unread, this visit: the New messages divider sits at that message and
  // the conversation (or thread) stops acknowledging until the reader leaves it.
  const [markedUnread, setMarkedUnread] = useState<{ channelId: string; rootId?: string; messageId: string }>();
  const firstVisibleRowRef = useRef(0);
  const [unreadAboveViewport, setUnreadAboveViewport] = useState(false);
  const editFocusSeq = useRef(0);
  const nextEditFocusKey = () => (editFocusSeq.current = Math.max(Date.now(), editFocusSeq.current + 1));
  const [dismissedUnreadKey, setDismissedUnreadKey] = useState<string>();
  const [scrollTarget, setScrollTarget] = useState<string>();
  const [listWindow, setListWindow] = useState(0);
  const closePins = useCallback(() => {
    cancelHoverAuthor();
    setMentionCard(undefined);
    setShowPins(false);
  }, [cancelHoverAuthor]);
  const [pinning, setPinning] = useState<Set<string>>(() => new Set());
  const [pinError, setPinError] = useState<{
    messageId: string;
    active: boolean;
    text: string;
  }>();
  // Runs of blocked messages the reader chose to show, by their first message.
  const [revealedRuns, setRevealedRuns] = useState<ReadonlySet<string>>(() => new Set());
  const blockedIds = useBlockedIds();
  const press = useRef<{
    timer: ReturnType<typeof setTimeout>;
    wash?: ReturnType<typeof setTimeout>;
    x: number;
    y: number;
    pointerId: number;
    row?: HTMLElement;
  }>(undefined);
  const suppressClick = useRef(false);
  const cancelPress = () => {
    clearTimeout(press.current?.timer);
    clearTimeout(press.current?.wash);
    press.current?.row?.removeAttribute("data-pressing");
    press.current = undefined;
  };
  useEffect(() => {
    cancelHoverAuthor();
    setActionTarget(undefined);
    setReactorsTarget(undefined);
    setMentionCard(undefined);
    setForwardTarget(undefined);
    setConversationTarget(undefined);
    cancelEdit();
    setHistoryTarget(undefined);
    setDeleteTarget(undefined);
    setViewerTarget(undefined);
    setActionStatus("");
    setReactionSaves({});
    setShowPins(false);
    setJumping(undefined);
    setJumpError(undefined);
    setJumpMessage(undefined);
    setDismissedUnreadKey(undefined);
    firstVisibleRowRef.current = 0;
    setUnreadAboveViewport(false);
    setScrollTarget(undefined);
    setPinning(new Set());
    setPinError(undefined);
    setRevealedRuns(new Set());
    // The drawer can appear under the held finger. Its release click must not
    // activate a newly rendered action, even though that action is in a portal.
    const resetClick = () => {
      cancelPress();
      suppressClick.current = false;
    };
    const suppressReleaseClick = (event: MouseEvent) => {
      if (!suppressClick.current) return;
      suppressClick.current = false;
      event.preventDefault();
      event.stopPropagation();
    };
    document.addEventListener("pointerdown", resetClick, true);
    document.addEventListener("keydown", resetClick, true);
    document.addEventListener("click", suppressReleaseClick, true);
    window.addEventListener("blur", cancelPress);
    window.addEventListener("scroll", cancelPress, { capture: true, passive: true });
    return () => {
      cancelPress();
      document.removeEventListener("pointerdown", resetClick, true);
      document.removeEventListener("keydown", resetClick, true);
      document.removeEventListener("click", suppressReleaseClick, true);
      window.removeEventListener("blur", cancelPress);
      window.removeEventListener("scroll", cancelPress, true);
    };
  }, [channelId]);
  useEffect(() => {
    setActionTarget(undefined);
    setReactorsTarget(undefined);
    setForwardTarget(undefined);
    setConversationTarget(undefined);
    cancelEdit();
    setHistoryTarget(undefined);
    setDeleteTarget(undefined);
    setReplyTargets({});
  }, [state.author?.id, state.channelId, cancelEdit]);
  useEffect(() => {
    if (!readOnly) return;
    cancelEdit();
    setDeleteTarget(undefined);
  }, [readOnly, cancelEdit]);
  useEffect(() => {
    if (state.phase === "error") {
      cancelEdit();
      setHistoryTarget(undefined);
      setDeleteTarget(undefined);
      // Pins close with the conversation rather than reopening after Try again.
      setShowPins(false);
    }
  }, [state.phase]);
  // Desktop: opening a conversation puts the cursor in its composer, and typing
  // anywhere that isn't another field (or a dialog) starts a message, as in
  // Discord and Slack. Touch layouts are left alone so the keyboard stays down.
  const composerReady = state.phase === "ready" && canSend && !!channelId;
  useEffect(() => {
    if (!composerReady || !matchMedia("(hover: hover) and (pointer: fine)").matches) return;
    if (!elsewhere(document.activeElement)) composerRef.current?.focus();
    const typeToFocus = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        event.isComposing ||
        event.ctrlKey ||
        event.metaKey ||
        event.altKey ||
        event.key.length !== 1 ||
        event.key === " " ||
        elsewhere(event.target as Element | null)
      )
        return;
      // Focus moves before the key's default action, so the character lands in the composer.
      composerRef.current?.focus();
    };
    window.addEventListener("keydown", typeToFocus);
    return () => window.removeEventListener("keydown", typeToFocus);
  }, [composerReady]);
  const openActions = (messageId: string, anchor: HTMLElement, inThread: boolean) =>
    setActionTarget({
      messageId,
      anchor,
      anchorRect: anchor.getBoundingClientRect(),
      mode: "actions",
      drawer: isTouchLayout(),
      inThread,
    });
  const openThread = (rootId: string, replying = false) => {
    const open = () => {
      setActionTarget(undefined);
      setReactorsTarget(undefined);
      clientRef.current?.setTyping(false);
      void clientRef.current?.openThread(rootId);
    };
    if (replying) {
      // Mount the editor and dismiss any focus trap within the tap. iOS
      // won't open its keyboard for focus deferred to a frame or a fetch.
      flushSync(() => {
        setShowPins(false);
        open();
      });
      document.getElementById("chat-thread-reply")?.focus();
    } else open();
  };
  const prefetchThread = (rootId: string) => {
    void loadThreadPanel().catch(() => undefined);
    void clientRef.current?.prefetchThread(rootId);
    if (accountId && state.channelId) void prefetchThreadSubscription(state.channelId, rootId);
  };
  // Warm the code-split ThreadPanel chunk after the timeline is ready so
  // tapping "Reply in thread" on touch devices can mount and focus synchronously
  // inside the tap gesture (required for iOS keyboard activation).
  useEffect(() => {
    if (state.phase === "ready") void loadThreadPanel().catch(() => undefined);
  }, [state.phase]);
  const closeThread = useCallback(() => clientRef.current?.closeThread(), []);
  // Keep the chosen ThreadPanel component type stable for the lifetime of an
  // open thread so a cold LazyThreadPanel never unmounts/remounts once its
  // chunk finishes loading, while a pre-warmed panel still mounts synchronously.
  const openThreadRootId = state.thread?.rootId;
  const ThreadPanelView = useMemo(
    () => (openThreadRootId ? (loadedThreadPanel ?? LazyThreadPanel) : LazyThreadPanel),
    [openThreadRootId],
  );
  const showReactors = (messageId: string, emoji: string, anchor: HTMLElement) => {
    const drawer = isTouchLayout();
    // Like the actions drawer, the sheet can open under a held finger.
    if (drawer) suppressClick.current = true;
    setActionTarget(undefined);
    setReactorsTarget({ messageId, emoji, anchor, drawer });
  };
  const closeReactors = useCallback(() => setReactorsTarget(undefined), []);
  const react = async (messageId: string, emoji: string, active: boolean) => {
    const client = clientRef.current;
    if (!canReact || !state.author || !client) return;
    haptics.tap();
    setReactionSaves((current) =>
      current[messageId] === undefined ? current : { ...current, [messageId]: undefined },
    );
    try {
      await client.setReaction(messageId, emoji, active);
      if (active) refreshQuickReactions();
    } catch (error) {
      if (clientRef.current === client)
        setReactionSaves((current) => ({
          ...current,
          [messageId]: {
            emoji,
            active,
            error: chatErrorMessage(error, "Reaction could not be saved."),
          },
        }));
    }
  };
  const findMessage = (id?: string) =>
    id === undefined
      ? undefined
      : (state.messages.find((message) => message.id === id) ??
        state.pinnedMessages.find((message) => message.id === id));
  const actionMessage = findMessage(actionTarget?.messageId);
  const reactorsMessage = findMessage(reactorsTarget?.messageId);
  const forwardMessage = findMessage(forwardTarget?.messageId);
  const conversationMessage = conversationTarget
    ? [...state.messages, ...state.pinnedMessages].find(
        (message) => message.id === conversationTarget.messageId && !message.deletedAt && message.forward?.message,
      )
    : undefined;
  const closeForward = useCallback(() => setForwardTarget(undefined), []);
  const closeConversation = useCallback(() => setConversationTarget(undefined), []);
  const openConversation = async (message: GeneralChatHistory["messages"][number], anchor: HTMLElement) => {
    if (openingForward.current) return;
    openingForward.current = true;
    const client = clientRef.current;
    try {
      const navigated = await onOpenForward?.(message);
      if (!navigated && clientRef.current === client) setConversationTarget({ messageId: message.id, anchor });
    } catch {
      if (clientRef.current === client) setActionStatus("Couldn’t open the conversation. Try again.");
    } finally {
      openingForward.current = false;
    }
  };
  // A message deleted meanwhile, here or elsewhere, closes its editor and history.
  const editMessage = findMessage(editSession?.message.id);
  useEffect(() => {
    if (editSession && (!editMessage || editMessage.deletedAt)) cancelEdit();
  }, [editSession, editMessage, cancelEdit]);
  const historyMessage = findMessage(historyTarget);
  const deleteMessage = findMessage(deleteTarget);
  // Forwarded originals live on the forwarding message; the viewer closes if either goes.
  const viewerMessage = findMessage(viewerTarget?.messageId);
  const viewerSource = viewerMessage?.deletedAt
    ? undefined
    : viewerTarget?.forwarded
      ? (viewerMessage?.forward?.message ?? undefined)
      : viewerMessage;
  const closeViewer = useCallback(() => setViewerTarget(undefined), []);
  const viewFile =
    (messageId: string, forwarded = false) =>
    (attachmentId: string, anchor: HTMLElement, onHideSpoiler?: ViewerTarget["onHideSpoiler"]) =>
      setViewerTarget({ messageId, attachmentId, anchor, forwarded, onHideSpoiler });
  const existingEditDraft = (file: ChatAttachment): DraftAttachment => ({
    key: `existing:${file.id}`,
    name: file.name,
    sourceSize: file.size,
    progress: 1,
    attachment: file,
    spoiler: file.spoiler || undefined,
    voice: isVoiceAttachment(file) ? { durationMs: file.durationMs ?? 0, waveform: file.waveform } : undefined,
  });
  const openEdit = (messageId: string, inThread = false) => {
    const target = findMessage(messageId);
    if (!target || target.forward || isJoin(target) || target.deletedAt || target.call) return;
    setActionTarget(undefined);
    setHistoryTarget(undefined);
    setShowPins(false);
    clearEditUploads(true);
    let destination = "channel";
    if (inThread && state.thread) {
      destination = state.thread.rootId;
    } else if (!isChannelMessage(target) && target.threadRootId) {
      destination = target.threadRootId;
      if (state.thread?.rootId !== target.threadRootId) openThread(target.threadRootId);
    }
    setEditSession({
      message: target,
      target: destination,
      focusKey: nextEditFocusKey(),
      text: target.content.text,
      attachments: attachmentsOf(target).map(existingEditDraft),
      gif: gifOf(target.content),
      saving: false,
    });
  };
  // Message actions offer Edit under the same conditions.
  const editLast = (threadRootId?: string) => {
    if (!canSend || state.phase !== "ready" || state.author?.isGuest) return false;
    const message = lastEditableMessage(state.messages, state.author?.id, threadRootId);
    if (!message) return false;
    openEdit(message.id, !!threadRootId);
    return true;
  };
  const openHistory = (messageId: string) => {
    if (findMessage(messageId)?.forward) return;
    setActionTarget(undefined);
    cancelEdit();
    setHistoryTarget(messageId);
  };
  const pin = async (messageId: string, active: boolean) => {
    const client = clientRef.current;
    if (!client || readOnly || !access.pin) return;
    setPinning((current) => new Set(current).add(messageId));
    setPinError(undefined);
    try {
      await client.setPin(messageId, active);
      if (clientRef.current === client) setActionStatus(active ? "Message pinned." : "Message unpinned.");
    } catch (error) {
      if (clientRef.current === client) {
        const message = chatErrorMessage(error, "Pin could not be saved.");
        setPinError({ messageId, active, text: message });
        setActionStatus(message);
      }
    } finally {
      if (clientRef.current === client)
        setPinning((current) => {
          const next = new Set(current);
          next.delete(messageId);
          return next;
        });
    }
  };
  const listRef = useRef<VirtuosoHandle>(null);
  const scrollerRef = useRef<HTMLElement>(null);
  const [scroller, setScroller] = useState<HTMLElement | null>(null);
  // Stable: the list detaches and re-attaches its scroll listener whenever this callback changes.
  const attachScroller = useCallback((element: HTMLElement | Window | null) => {
    scrollerRef.current = element instanceof HTMLElement ? element : null;
    setScroller(scrollerRef.current);
  }, []);
  const arrivals = useRef<Arrivals>(null);
  arrivals.current ??= new Arrivals();
  // Virtuoso shifts the list by the prepended rows' estimated heights, but the
  // old first row also changes as an older page lands above it: it can join
  // that page's last group (losing its name and time) and loses its date
  // divider. Remember the top visible message so it can be held in place.
  const prependAnchor = useRef<{ key: string; offset: number } | undefined>(undefined);
  const lastScroll = useRef(0);
  /** The reader has scrolled the history themselves (wheel, touch, scrollbar or keys). */
  const readerScrolled = useRef(false);
  useEffect(() => {
    if (!scroller) return;
    const scrolled = () => {
      lastScroll.current = performance.now();
    };
    scroller.addEventListener("scroll", scrolled, { passive: true });
    return () => scroller.removeEventListener("scroll", scrolled);
  }, [scroller]);
  const goToMessage = async (message: FocusTarget) => {
    const client = clientRef.current;
    if (!client || jumping) return false;
    // Pins shows its own error; elsewhere (a reply's original, a notification) a
    // failed jump must still say so instead of doing nothing.
    const fail = showPins ? setJumpError : setActionStatus;
    setJumpError(undefined);
    setActionTarget(undefined);
    setMentionCard(undefined);
    // A target already in the list (a reply's original a few rows up) only needs
    // a scroll: reloading its context would remount the list and blank it.
    if (!message.threadRootId && channelMessages.some((row) => row.id === message.id)) {
      setShowPins(false);
      setJumpMessage({ id: message.id, at: performance.now() });
      setScrollTarget(message.id);
      return true;
    }
    setJumping(message.id);
    try {
      if ((await client.loadMessageContext(message)) && clientRef.current === client) {
        setShowPins(false);
        setJumpMessage({ id: message.id, at: performance.now() });
        if (!message.threadRootId) {
          // Cancel the previous window's queued follow/measurement corrections.
          setListReady(false);
          setListWindow((window) => window + 1);
          setScrollTarget(message.id);
        }
        return true;
      } else if (clientRef.current === client) fail("Message could not be loaded. Try again.");
    } catch (error) {
      if (clientRef.current === client) fail(chatErrorMessage(error, "Message could not be loaded."));
    } finally {
      if (clientRef.current === client) setJumping(undefined);
    }
    return false;
  };
  const initialListRef = useRef<HTMLDivElement>(null);
  const [listReady, setListReady] = useState(false);
  // Virtuoso needs browser APIs; the server and initial hydration use the plain list,
  // while client-side channel and space switches start hydrated on the first render.
  const hydrated = useSyncExternalStore(
    noSubscribe,
    () => true,
    () => false,
  );
  const [drafts, setDrafts] = useState<DraftAttachment[]>([]);
  const [attachErrors, setAttachErrors] = useState<Record<string, string | undefined>>({});
  const channelDrafts = useMemo(() => {
    const list = drafts.filter((draft) => !draft.threadRootId);
    return list.length ? list : EMPTY_DRAFTS;
  }, [drafts]);
  const activeThreadRoot = state.thread?.rootId;
  const threadDrafts = useMemo(() => {
    if (!activeThreadRoot) return EMPTY_DRAFTS;
    const list = drafts.filter((draft) => draft.threadRootId === activeThreadRoot);
    return list.length ? list : EMPTY_DRAFTS;
  }, [drafts, activeThreadRoot]);
  /** Composers ("channel" or a thread root) whose send waits for its files to upload. */
  const uploadWaits = useRef(new Set<string>());
  const [uploadWaiting, setUploadWaiting] = useState<Record<string, boolean | undefined>>({});
  const setAttachError = (error: string | undefined, root?: string) =>
    setAttachErrors((current) => ({ ...current, [root ?? "channel"]: error }));
  const uploads = useRef(new Map<string, AttachmentUpload>());
  /** Removed files still uploading for `REMOVAL_GRACE_MS`, by thread root and `fileSource`. */
  const parked = useRef(
    new Map<
      string,
      { draft: DraftAttachment; upload: AttachmentUpload; timer: ReturnType<typeof setTimeout>; release: () => void }
    >(),
  );
  const abandonUpload = useCallback((key: string) => {
    uploads.current.get(key)?.release(true);
    uploads.current.delete(key);
  }, []);
  const objectUrls = useRef(new Set<string>());
  // undefined is checking; null means unavailable. Neither removes the attach button.
  const [compression, setCompression] = useState<CompressionSettings | null | undefined>(() =>
    signedIn ? rememberedUploadSettings(accountId) : undefined,
  );
  const uploadsEnabled = !!compression;
  const [freshUrls, setFreshUrls] = useState<FreshUrls>({});
  // Keep sender previews through processing and confirmation without reloading images.
  const [localPreviews, setLocalPreviews] = useState<Record<string, LocalPreview>>({});
  const freshUrlsCache = useRef(new Map<string, FreshUrls>());
  const localPreviewsCache = useRef(new Map<string, Record<string, LocalPreview>>());
  useEffect(() => {
    freshUrlsCache.current.clear();
    localPreviewsCache.current.clear();
  }, [channelId]);
  // The thread composer suggests the same people as the channel composer.
  const mentionPeople = useMemo(
    () => mentionMembers?.filter((member) => member.id !== state.author?.id),
    [mentionMembers, state.author?.id],
  );
  const allowFollow = useRef(false);
  allowFollow.current = !state.hasNewer && !scrollTarget && !jumping;
  const [composerFrame, setComposerFrame] = useState<HTMLDivElement | null>(null);
  useComposerOverlap(composerFrame, scroller, allowFollow);
  const latestChannelMessage = (state.channelMessages ?? state.messages).at(-1);
  const announcedBaseline = useRef<{ channelId?: string; initialized: boolean }>({
    channelId: undefined,
    initialized: false,
  });
  const [announcement, setAnnouncement] = useState("");
  useEffect(() => {
    if (announcedBaseline.current.channelId !== state.channelId) {
      announcedBaseline.current = { channelId: state.channelId, initialized: false };
    }
    if (state.phase !== "ready") return;
    // Do not read historical messages aloud when first opening or switching channels.
    if (!announcedBaseline.current.initialized) {
      announcedBaseline.current.initialized = true;
      return;
    }
    // A blocked person's message stays collapsed for screen readers too.
    if (latestChannelMessage && !blockedAuthor(latestChannelMessage.author, blockedIds, state.author?.id)) {
      const attached = attachmentsOf(latestChannelMessage);
      const files = attached.length;
      const gif = gifOf(latestChannelMessage.content);
      // A GIF or a forward has neither text nor files of its own.
      const said =
        latestChannelMessage.content.text ||
        (files
          ? attached.every(isVoiceAttachment)
            ? "sent a voice message"
            : `sent ${files === 1 ? "a file" : `${files} files`}`
          : gif
            ? `sent ${gif.kind === "sticker" ? "a sticker" : "a GIF"}`
            : latestChannelMessage.forward
              ? "forwarded a message"
              : "");
      if (said) setAnnouncement(`${latestChannelMessage.author.name}: ${said}`);
    }
  }, [latestChannelMessage?.id, state.phase, state.channelId]);
  // Reaction events advance the conversation stream without adding a message.
  // HTTP reaction snapshots do not advance this committed replay cursor.
  const readCursor = clientRef.current?.readCursor() ?? initialHistory?.cursor ?? state.messages.at(-1)?.seq ?? "0";
  const readCallback = useRef(onReadCursor);
  readCallback.current = onReadCursor;
  const trackChannelVisit = !!accountId && !!channelId && !!onReadCursor && !direct && !visitor;
  const [unreadVisit, setUnreadVisit] = useState<{
    accountId: string;
    channelId: string;
    entry?: UnreadSpace["channels"][number];
  }>();
  const [directVisitUnread, setDirectVisitUnread] = useState<{
    accountId: string;
    channelId: string;
    entry?: UnreadSpace["channels"][number];
  }>();
  useEffect(() => {
    if (!direct || !accountId || !channelId || !initialDirectUnread) {
      setDirectVisitUnread(undefined);
      return;
    }
    const read = BigInt(initialDirectUnread.readSeq || "0");
    const last = BigInt(initialDirectUnread.lastSeq || "0");
    setDirectVisitUnread({
      accountId,
      channelId,
      entry:
        last > read
          ? {
              id: channelId,
              readSeq: initialDirectUnread.readSeq,
              lastSeq: initialDirectUnread.lastSeq,
              unreadCount: 0,
              mentionCount: 0,
            }
          : undefined,
    });
    // Capture once per DM visit before live acknowledgements advance readSeq.
  }, [accountId, channelId, direct]);
  const visitReady =
    !trackChannelVisit || (unreadVisit?.accountId === accountId && unreadVisit?.channelId === channelId);
  useEffect(() => {
    if (!trackChannelVisit || !accountId || !channelId) return;
    let cancelled = false;
    // Resolve once per visit, before acknowledgements erase the saved read position.
    void takeChannelUnread(channelId)
      .then((snapshot) => {
        if (!cancelled)
          setUnreadVisit({
            accountId,
            channelId,
            entry: snapshot.spaces.flatMap((space) => space.channels).find((entry) => entry.id === channelId),
          });
      })
      .catch(() => {
        if (!cancelled) setUnreadVisit({ accountId, channelId });
      });
    return () => {
      cancelled = true;
    };
  }, [accountId, channelId, trackChannelVisit]);
  const atBottomRef = useRef(true);
  const readCursorRef = useRef(readCursor);
  readCursorRef.current = readCursor;
  const readNowRef = useRef<() => void>(() => {});
  useEffect(() => {
    const read = () => {
      const scroller = scrollerRef.current;
      const nearBottom = scroller
        ? scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight <= 80
        : atBottomRef.current;
      if (
        visitReady &&
        readActive &&
        nearBottom &&
        !(markedUnread && !markedUnread.rootId && markedUnread.channelId === channelId) &&
        state.phase === "ready" &&
        !state.hasNewer &&
        // As for thread replies and browser alerts: a window that is showing
        // but not focused is not being read.
        document.visibilityState === "visible" &&
        document.hasFocus()
      )
        readCallback.current?.(readCursorRef.current);
    };
    readNowRef.current = read;
    // Retry a failed acknowledgement while visible and focused, without ticking in background tabs.
    let timer: ReturnType<typeof setInterval> | undefined;
    const syncTimer = () => {
      const focused = document.visibilityState === "visible" && document.hasFocus();
      if (focused) {
        read();
        timer ??= setInterval(read, 15_000);
      } else if (timer !== undefined) {
        clearInterval(timer);
        timer = undefined;
      }
    };
    syncTimer();
    document.addEventListener("visibilitychange", syncTimer);
    window.addEventListener("focus", syncTimer);
    window.addEventListener("blur", syncTimer);
    // Clear unread banner and "New messages" divider when pressing Escape to mark read.
    const onEscape = (event: KeyboardEvent) => {
      if (
        event.key === "Escape" &&
        !event.defaultPrevented &&
        !event.isComposing &&
        !event.altKey &&
        !event.ctrlKey &&
        !event.metaKey &&
        !event.shiftKey &&
        !document.querySelector(
          ".chat-reaction-picker, .chat-message-actions, .chat-reactors, .chat-mention-card, .chat-forward-dialog, dialog[open], details[open], [popover]:popover-open, [role='listbox']",
        )
      ) {
        if (markedUnread && !markedUnread.rootId && markedUnread.channelId === channelId) {
          setMarkedUnread(undefined);
        }
        setUnreadVisit((prev) => (prev?.entry ? { ...prev, entry: undefined } : prev));
        setDirectVisitUnread((prev) => (prev?.entry ? { ...prev, entry: undefined } : prev));
      }
    };
    window.addEventListener("keydown", onEscape);
    return () => {
      if (timer !== undefined) clearInterval(timer);
      document.removeEventListener("visibilitychange", syncTimer);
      window.removeEventListener("focus", syncTimer);
      window.removeEventListener("blur", syncTimer);
      window.removeEventListener("keydown", onEscape);
    };
  }, [state.phase, state.hasNewer, channelId, readActive, visitReady, markedUnread]);
  useEffect(() => {
    readNowRef.current();
  }, [readCursor]);

  useEffect(() => {
    let lastAt = 0;
    const refresh = () => {
      if (!readActive || document.visibilityState !== "visible") return;
      lastAt = Date.now();
      void clientRef.current?.refreshUnreadThreads();
    };
    // Like the sidebar: with the live feed up, returning to the tab needs no
    // refresh within `wakeGapMs`.
    const wake = () => {
      if (Date.now() - lastAt >= wakeGapMs()) refresh();
    };
    refresh();
    document.addEventListener("visibilitychange", wake);
    const stopPoll = shellPoll(refresh);
    return () => {
      document.removeEventListener("visibilitychange", wake);
      stopPoll();
    };
  }, [channelId, readActive, signedIn]);

  // The composer resizes itself; keep the conversation pinned to the newest
  // message when it already was. Read the position before resizing, not a
  // delayed bottom callback, and correct only real height changes using the
  // new DOM extent rather than the virtualizer's previous measurements.
  const carryTimeline = useTimelineMotion(
    scrollerRef,
    state.channelId,
    state.phase === "ready" && !state.hasNewer && !state.loadingNewer,
    scroller,
  );
  const keepLatestInView = useCallback((resize: () => boolean) => {
    const scroller = scrollerRef.current;
    const atBottom = scroller && scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight <= 80;
    if (resize() && atBottom && allowFollow.current) scroller.scrollTop = scroller.scrollHeight;
  }, []);
  useTimelineViewportResize(scroller, allowFollow);
  const setTyping = useCallback((active: boolean) => {
    clientRef.current?.setTyping(active);
  }, []);
  // Someone's name or picture changed elsewhere: their messages here follow.
  useEffect(() => subscribeProfiles(() => clientRef.current?.refreshProfiles()), []);

  useEffect(() => {
    let firstMessageId: string | undefined;
    let previousRows = state.channelMessages;
    const client = new ChatClient(
      (next) => {
        if (next.channelMessages !== previousRows) {
          const scroller = scrollerRef.current;
          // Read BEFORE React grows the row. Virtuoso's 80px tolerance can
          // otherwise consider a newly clipped reaction bar still at bottom.
          followUpdatedRows.current =
            !!scroller &&
            allowFollow.current &&
            !next.hasNewer &&
            previousRows?.length === next.channelMessages?.length &&
            previousRows?.[0]?.id === next.channelMessages?.[0]?.id &&
            scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight <= 80;
          previousRows = next.channelMessages;
        }
        if (next.phase !== "ready") {
          firstMessageId = undefined;
          setListReady(false);
          setFirstItemIndex(INITIAL_ITEM_INDEX);
        } else if (next.channelMessages?.find((message) => !message.deletedAt)?.id !== firstMessageId) {
          const visible = next.channelMessages?.filter((message) => !message.deletedAt);
          const prepended = visible?.findIndex((message) => message.id === firstMessageId) ?? -1;
          if (prepended > 0) {
            // A reader still scrolling above the top (a flick's momentum sends no
            // input event to stop the hold) keeps moving: Virtuoso's own shift
            // keeps their place there, while the hold would stop them.
            const moving = !!scrollerRef.current?.scrollTop && performance.now() - lastScroll.current < 200;
            prependAnchor.current = moving ? undefined : topMessage(scrollerRef.current);
            setFirstItemIndex((index) => index - prepended);
          }
          firstMessageId = visible?.[0]?.id;
        }
        // The composer clears the draft a new local send came from.
        // Transfer ownership synchronously, before focus can renew an uncertain
        // send or a fast HTTP/gateway confirmation can hide the pending render.
        const sent = new Set(next.pendingSend?.attachments?.map((file) => file.id));
        for (const [key, upload] of uploads.current) {
          if (upload.state.attachment && sent.has(upload.state.attachment.id)) uploads.current.delete(key);
        }
        if (sent.size)
          setDrafts((current) => current.filter((item) => !item.attachment || !sent.has(item.attachment.id)));
        setState(next);
      },
      channelId,
      { initialSession: signedIn ? rememberedAccountSession(accountId, name) : undefined },
    );
    clientRef.current = client;
    client.start(initialHistory, initialHistoryError);
    return () => {
      const pending = client.pendingSend;
      // Preserve a failed channel draft when switching away, without resurrecting
      // an in-flight send or overwriting a newer draft already typed in the composer.
      if (
        pending &&
        client.pendingSendFailed &&
        !pending.threadRootId &&
        pending.text &&
        draftKey &&
        !readDraft(draftKey)
      ) {
        saveDraft(draftKey, pending.text);
      }
      const history = client.snapshotHistory();
      if (history) onHistoryChange?.(history);
      client.stop();
      clientRef.current = undefined;
    };
  }, [channelId]);

  // Leaving the page hands over the latest messages, so the next visit can draw them first.
  const historyChange = useRef(onHistoryChange);
  historyChange.current = onHistoryChange;
  useEffect(() => {
    const save = (event: Event) => {
      const leaving = event.type === "pagehide" || document.visibilityState === "hidden";
      const history = leaving ? clientRef.current?.snapshotHistory() : undefined;
      if (history) historyChange.current?.(history);
    };
    document.addEventListener("visibilitychange", save);
    window.addEventListener("pagehide", save);
    return () => {
      document.removeEventListener("visibilitychange", save);
      window.removeEventListener("pagehide", save);
    };
  }, []);

  const handledFocus = useRef<{ client: ChatClient; message: FocusTarget } | undefined>(undefined);
  useEffect(() => {
    if (!focusMessage) {
      handledFocus.current = undefined;
      return;
    }
    const client = clientRef.current;
    if (
      !client ||
      state.phase !== "ready" ||
      jumping ||
      focusMessage.channelId !== state.channelId ||
      (handledFocus.current?.message === focusMessage && handledFocus.current.client === client)
    )
      return;
    handledFocus.current = { client, message: focusMessage };
    void goToMessage(focusMessage).then((found) => {
      if (found && focusThread && !focusMessage.threadRootId && clientRef.current === client)
        openThread(focusMessage.id);
    });
  }, [focusMessage, state.phase, state.channelId, jumping]);

  const sentCallback = useRef(onSent);
  sentCallback.current = onSent;
  const lastPending = useRef(state.pendingSend);
  useEffect(() => {
    if (
      lastPending.current &&
      !state.pendingSend &&
      state.messages.some((message) => message.clientMessageId === lastPending.current?.clientMessageId)
    ) {
      sentCallback.current?.();
    }
    lastPending.current = state.pendingSend;
  }, [state.pendingSend, state.messages]);

  useEffect(() => {
    setShowConnectionStatus(false);
    if (state.online) return;
    const timer = setTimeout(() => setShowConnectionStatus(true), 1_000);
    return () => clearTimeout(timer);
  }, [state.online, channelId]);

  useEffect(() => {
    if (!onLocalPresenceChange) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const schedule = () => {
      clearTimeout(timer);
      timer = undefined;
      const gateway = appGateway();
      onLocalPresenceChange(gateway.localPresence(state.online));
      if (!state.online || (typeof document !== "undefined" && document.hidden)) return;
      const delay = gateway.localIdleDelay?.(state.online);
      if (delay !== undefined) timer = setTimeout(schedule, delay + 50);
    };
    schedule();
    const stopActivity = appGateway().onActivity?.(schedule);
    if (typeof document !== "undefined") document.addEventListener("visibilitychange", schedule);
    return () => {
      clearTimeout(timer);
      stopActivity?.();
      if (typeof document !== "undefined") document.removeEventListener("visibilitychange", schedule);
    };
  }, [state.online, onLocalPresenceChange]);

  useEffect(() => {
    if (!signedIn) {
      setCompression(undefined);
      return;
    }
    const remembered = rememberedUploadSettings(accountId);
    if (remembered) {
      setCompression((current) => (current === remembered ? current : remembered));
      return;
    }
    let active = true;
    void loadUploadSettings(accountId).then((settings) => {
      if (active) setCompression((current) => (current === settings ? current : settings));
    });
    return () => {
      active = false;
    };
  }, [signedIn, accountId]);

  const updateDraft = useCallback((key: string, change: Partial<DraftAttachment>) => {
    setDrafts((current) => current.map((item) => (item.key === key ? { ...item, ...change } : item)));
  }, []);
  const toggleSpoiler = (key: string) => {
    if (state.pendingSend) return;
    setDrafts((current) => current.map((item) => (item.key === key ? { ...item, spoiler: !item.spoiler } : item)));
  };
  useEffect(() => {
    showStagedFiles(updateDraft);
    return () => showStagedFiles(undefined);
  }, [updateDraft]);

  // Staged files belong to their conversation, like its text: switching away
  // keeps them (uploads carry on) and coming back restores them. Only Remove
  // or Send gives them up. Without an account key there is nowhere to keep them.
  const draftKey = accountId && channelId ? `${accountId}:${channelId}` : undefined;
  const latestDrafts = useRef(drafts);
  latestDrafts.current = drafts;
  useEffect(() => {
    const saved = draftKey ? takeStagedFiles(draftKey) : undefined;
    // The previous conversation's files were stashed by the cleanup below.
    if (!saved) latestDrafts.current = [];
    if (saved) {
      uploads.current = saved.uploads;
      // Also the ref: a cleanup before the next render must stash these again.
      latestDrafts.current = saved.drafts;
      setDrafts(saved.drafts);
      // This page now owns their previews, so leaving without them revokes them.
      for (const draft of saved.drafts)
        for (const url of [draft.localUrl, draft.thumbnailUrl]) if (url) objectUrls.current.add(url);
      // Renew anything that expired or failed while the conversation was closed.
      for (const upload of saved.uploads.values())
        if (upload.stale || upload.state.error) void upload.ensure().catch(() => {});
    }
    // Files synced from the account's other devices (docs/media.md, "Draft sync" rule 4).
    const hideFiles = draftKey
      ? showDraftFiles(draftKey, (server) => {
          const { dropped, arrange } = applyServerFiles(latestDrafts.current, uploads.current, server);
          // Not cancelled: the device that dropped it may be sending it.
          for (const { draft, upload } of dropped) {
            upload?.release();
            forgetLocalUrl(draft.localUrl);
            forgetLocalUrl(draft.thumbnailUrl);
          }
          latestDrafts.current = arrange(latestDrafts.current);
          setDrafts(arrange);
        })
      : undefined;
    return () => {
      hideFiles?.();
      // Removed files waiting out their grace period belong to this view only.
      for (const entry of parked.current.values()) {
        clearTimeout(entry.timer);
        entry.release();
      }
      parked.current.clear();
      if (draftKey) stashStagedFiles(draftKey, { drafts: latestDrafts.current, uploads: uploads.current });
      else for (const key of uploads.current.keys()) abandonUpload(key);
      uploads.current = new Map();
      setDrafts([]);
    };
  }, [draftKey, abandonUpload]);
  // An upload finishing, a removal or a spoiler mark is an edit of the synced draft.
  useEffect(() => {
    if (draftKey) reportStagedFiles(draftKey, latestDrafts.current);
  }, [draftKey, drafts]);
  useEffect(() => {
    // Reclaim blob URLs for sent files once they leave drafts and pendingSend,
    // and cap retained sender previews so long sessions don't pin raw files in RAM.
    const MAX_RETAINED_PREVIEWS = 8;
    const pinnedIds = new Set<string>();
    for (const draft of drafts) if (draft.attachment?.id) pinnedIds.add(draft.attachment.id);
    for (const entry of parked.current.values())
      if (entry.draft.attachment?.id) pinnedIds.add(entry.draft.attachment.id);
    for (const file of state.pendingSend?.attachments ?? []) pinnedIds.add(file.id);
    for (const id of Object.keys(state.attachmentProgress)) pinnedIds.add(id);

    const previewEntries = Object.entries(localPreviews);
    let activePreviews = localPreviews;
    if (previewEntries.length > MAX_RETAINED_PREVIEWS) {
      const evictable = previewEntries.filter(([id]) => !pinnedIds.has(id));
      const excess = previewEntries.length - MAX_RETAINED_PREVIEWS;
      if (evictable.length > 0 && excess > 0) {
        const drop = new Set(evictable.slice(0, excess).map(([id]) => id));
        const next: Record<string, LocalPreview> = {};
        for (const [id, preview] of previewEntries) if (!drop.has(id)) next[id] = preview;
        activePreviews = next;
        setLocalPreviews(next);
      }
    }

    const inUse = stagedUrls();
    for (const draft of drafts) {
      if (draft.localUrl) inUse.add(draft.localUrl);
      if (draft.thumbnailUrl) inUse.add(draft.thumbnailUrl);
    }
    for (const entry of parked.current.values()) {
      if (entry.draft.localUrl) inUse.add(entry.draft.localUrl);
      if (entry.draft.thumbnailUrl) inUse.add(entry.draft.thumbnailUrl);
    }
    for (const file of state.pendingSend?.attachments ?? []) {
      if (file.url) inUse.add(file.url);
      if (file.previewUrl) inUse.add(file.previewUrl);
    }
    for (const preview of Object.values(activePreviews)) inUse.add(preview.url);
    for (const url of objectUrls.current) {
      if (!inUse.has(url)) {
        URL.revokeObjectURL(url);
        objectUrls.current.delete(url);
      }
    }
  }, [drafts, state.pendingSend, localPreviews, state.attachmentProgress]);
  useEffect(
    () => () => {
      const kept = stagedUrls();
      for (const url of objectUrls.current) if (!kept.has(url)) URL.revokeObjectURL(url);
    },
    [],
  );

  const retryUpload = (key: string) => {
    const upload = uploads.current.get(key);
    // A synced file that failed to download for editing is still ready to send.
    if (upload?.synced) updateDraft(key, { error: undefined });
    void upload?.ensure().catch(() => {});
  };
  useEffect(() => {
    const refresh = () => {
      if (document.visibilityState !== "visible") return;
      for (const upload of uploads.current.values())
        if (upload.stale || upload.state.error) void upload.ensure().catch(() => {});
      if (state.sendUploadFailed && state.pendingSend)
        void clientRef.current
          ?.send(state.pendingSend.text, {
            threadRootId: state.pendingSend.threadRootId,
            broadcast: state.pendingSend.broadcast,
          })
          // The pending message keeps its own retry state; this is only a background nudge.
          .catch(() => {});
    };
    window.addEventListener("focus", refresh);
    document.addEventListener("visibilitychange", refresh);
    // A file that failed to upload for want of a network goes again when it returns.
    window.addEventListener("online", refresh);
    return () => {
      window.removeEventListener("focus", refresh);
      document.removeEventListener("visibilitychange", refresh);
      window.removeEventListener("online", refresh);
    };
  }, [state.sendUploadFailed, state.pendingSend]);
  // A send that failed while the connection was down goes out again when it
  // returns. It is the same command with the same id, so it cannot post twice.
  const wasOnline = useRef(state.online);
  useEffect(() => {
    const pending = state.pendingSend;
    const retry = () => {
      if (!pending || !state.sendError || state.sendRejected || state.sendUploadFailed) return;
      void clientRef.current
        ?.send(pending.text, { threadRootId: pending.threadRootId, broadcast: pending.broadcast })
        .catch(() => {});
    };
    const returned = state.online && !wasOnline.current;
    wasOnline.current = state.online;
    if (returned) retry();
    // The browser regaining its network can precede the live connection.
    window.addEventListener("online", retry);
    return () => window.removeEventListener("online", retry);
  }, [state.online, state.pendingSend, state.sendError, state.sendRejected, state.sendUploadFailed]);
  // It also goes again by itself while the connection holds, a server error
  // or a timeout being as unknown an outcome: three times, further apart, and
  // then it waits for Retry. A refusal never retries.
  const autoRetry = useRef({ id: "", attempts: 0 });
  const unconfirmed =
    state.pendingSend && state.sendError && !state.sendRejected && !state.sendUploadFailed
      ? state.pendingSend
      : undefined;
  useEffect(() => {
    if (!unconfirmed) return;
    if (autoRetry.current.id !== unconfirmed.clientMessageId)
      autoRetry.current = { id: unconfirmed.clientMessageId, attempts: 0 };
    const delay = SEND_RETRY_DELAYS_MS[autoRetry.current.attempts];
    if (delay === undefined) return;
    const timer = setTimeout(() => {
      if (typeof navigator !== "undefined" && navigator.onLine === false) return;
      autoRetry.current.attempts++;
      void clientRef.current
        ?.send(unconfirmed.text, { threadRootId: unconfirmed.threadRootId, broadcast: unconfirmed.broadcast })
        .catch(() => {});
    }, delay);
    return () => clearTimeout(timer);
  }, [unconfirmed?.clientMessageId, state.sendError]);

  const addFiles = (files: File[], threadRootId?: string) => {
    const channel = state.channelId;
    const settings = compression;
    if (!signedIn || !settings || !channel || !files.length) return;
    const room = MAX_ATTACHMENTS - drafts.filter((draft) => draft.threadRootId === threadRootId).length;
    if (room <= 0) {
      setAttachError(`You can attach up to ${MAX_ATTACHMENTS} files.`, threadRootId);
      return;
    }
    setAttachError(
      files.length > room ? `Only ${room} more file${room === 1 ? "" : "s"} can be attached.` : undefined,
      threadRootId,
    );
    for (const file of files.slice(0, room)) {
      const source = fileSource(file);
      const restored = parked.current.get(`${threadRootId ?? ""}|${source}`);
      if (restored) {
        // Removed moments ago: bring back its upload rather than start again.
        clearTimeout(restored.timer);
        parked.current.delete(`${threadRootId ?? ""}|${source}`);
        uploads.current.set(restored.draft.key, restored.upload);
        setDrafts((current) => [...current, { ...restored.draft, ...restored.upload.state, spoiler: undefined }]);
        if (restored.upload.stale || restored.upload.state.error) void restored.upload.ensure().catch(() => {});
        continue;
      }
      const key = crypto.randomUUID();
      const localKind =
        file.type.startsWith("image/") && file.type !== "image/svg+xml"
          ? ("image" as const)
          : file.type.startsWith("video/")
            ? ("video" as const)
            : undefined;
      // Keep active document formats from executing on the app's blob origin.
      const previewable =
        localKind || file.type.startsWith("audio/") || ["application/pdf", "text/plain"].includes(file.type);
      const localUrl = URL.createObjectURL(previewable ? file : new Blob([file], { type: "application/octet-stream" }));
      objectUrls.current.add(localUrl);
      const upload = new AttachmentUpload(channel, file, settings, (next) => {
        stagedFileChanged(key, next);
        // An edit replaces the local copy, so look it up rather than keep this one.
        const local = latestDrafts.current.find((item) => item.key === key);
        if (next.attachment && local?.localUrl && local.localKind)
          setLocalPreviews((current) => ({
            ...current,
            [next.attachment!.id]: { url: local.localUrl!, video: local.localKind === "video" },
          }));
      });
      uploads.current.set(key, upload);
      setDrafts((current) => [
        ...current,
        {
          key,
          threadRootId,
          source,
          name: file.name,
          localUrl,
          localKind,
          sourceSize: file.size,
          progress: 0,
        },
      ]);
      void upload.ensure().catch(() => {});
      void loadEditableKind(file)
        .then((editable) => {
          if (editable) stagedFileChanged(key, { editable });
        })
        .catch(() => undefined);
    }
  };

  /** Stages a recorded voice message with the conversation's files: it uploads
   * now (so transcription starts) and goes with the next Send. One per message. */
  const stageVoice = (recording: VoiceRecording, threadRootId?: string) => {
    const channel = state.channelId;
    if (!signedIn || !channel) return;
    const staged = drafts.filter((draft) => draft.threadRootId === threadRootId);
    if (staged.length >= MAX_ATTACHMENTS) {
      setAttachError(`You can attach up to ${MAX_ATTACHMENTS} files.`, threadRootId);
      return;
    }
    if (staged.some((draft) => draft.voice)) return;
    const key = crypto.randomUUID();
    const localUrl = URL.createObjectURL(recording.blob);
    objectUrls.current.add(localUrl);
    const upload = AttachmentUpload.voice(channel, recording, (next) => stagedFileChanged(key, next));
    uploads.current.set(key, upload);
    setDrafts((current) => [
      ...current,
      {
        key,
        threadRootId,
        name: VOICE_LABEL,
        localUrl,
        sourceSize: recording.blob.size,
        progress: 0,
        voice: { durationMs: recording.durationMs, waveform: recording.waveform },
      },
    ]);
    void upload.ensure().catch(() => {});
  };

  /** Revokes a draft's local copy once nothing can show it. */
  const forgetLocalUrl = (url: string | undefined) => {
    if (!url) return;
    URL.revokeObjectURL(url);
    objectUrls.current.delete(url);
    setLocalPreviews((current) =>
      Object.values(current).some((preview) => preview.url === url)
        ? Object.fromEntries(Object.entries(current).filter(([, preview]) => preview.url !== url))
        : current,
    );
  };

  const removeDraft = (key: string) => {
    const removed = latestDrafts.current.find((item) => item.key === key);
    const upload = uploads.current.get(key);
    uploads.current.delete(key);
    // A removed file is never sent, so its preview can go now rather than when the page closes.
    const release = () => {
      upload?.release(true);
      forgetLocalUrl(removed?.localUrl);
      forgetLocalUrl(removed?.thumbnailUrl);
    };
    // An unedited file keeps uploading for a while, in case it is added straight back.
    if (removed?.source && upload && !removed.edit && !removed.voice) {
      const park = `${removed.threadRootId ?? ""}|${removed.source}`;
      const previous = parked.current.get(park);
      if (previous) {
        clearTimeout(previous.timer);
        previous.release();
      }
      const timer = setTimeout(() => {
        parked.current.delete(park);
        release();
      }, REMOVAL_GRACE_MS);
      parked.current.set(park, { draft: removed, upload, timer, release });
    } else release();
    setDrafts((current) => current.filter((item) => item.key !== key));
  };

  // Saving an edit uploads the original again with it; the tile shows the result.
  const draftEditing = useLatestActions<DraftEditing>({
    source: (key) => uploads.current.get(key)?.source,
    // A file staged on another device: edit a downloaded copy of it.
    remote: (key) => !!uploads.current.get(key)?.synced,
    download: async (key) => {
      const upload = uploads.current.get(key);
      const attachment = upload?.state.attachment;
      if (!upload?.synced || !attachment?.url) return false;
      let file: File;
      try {
        const response = await fetch(attachment.url);
        if (!response.ok) throw new Error("Download failed");
        file = new File([await response.blob()], attachment.name, { type: attachment.contentType });
      } catch {
        if (uploads.current.get(key) === upload)
          updateDraft(key, { error: "This file couldn’t be downloaded to edit." });
        return false;
      }
      if (uploads.current.get(key) !== upload) return false;
      let editable: Awaited<ReturnType<typeof loadEditableKind>>;
      try {
        editable = await loadEditableKind(file);
      } catch {
        if (uploads.current.get(key) === upload)
          updateDraft(key, { error: "The editor couldn’t load. Try reloading Caper." });
        return false;
      }
      if (uploads.current.get(key) !== upload) return false;
      if (!editable) {
        updateDraft(key, { editable: undefined });
        return false;
      }
      upload.adopt(file);
      const localUrl = URL.createObjectURL(file);
      objectUrls.current.add(localUrl);
      updateDraft(key, { editable, localUrl, localKind: editable, error: undefined });
      return true;
    },
    save: (key, edit, preview) => {
      const upload = uploads.current.get(key);
      const draft = latestDrafts.current.find((item) => item.key === key);
      const source = upload?.source;
      if (!upload || !draft || !source) return;
      const own = (blob: Blob | undefined) => {
        if (!blob) return;
        const url = URL.createObjectURL(blob);
        objectUrls.current.add(url);
        return url;
      };
      forgetLocalUrl(draft.localUrl);
      forgetLocalUrl(draft.thumbnailUrl);
      // An edited image shows its render; an edited video shows its upload once it lands.
      const localUrl = !edit ? own(source) : draft.editable === "image" ? own(preview) : undefined;
      const thumbnailUrl = edit && draft.editable === "video" ? own(preview) : undefined;
      updateDraft(key, { edit, localUrl, thumbnailUrl, error: undefined });
      void upload.setEdit(edit).catch(() => {});
    },
  });

  const addEditFiles = (files: File[]) => {
    const session = latestEdit.current;
    const channel = state.channelId;
    const settings = compression;
    if (!session || !signedIn || !settings || !channel || !files.length) return;
    const room = MAX_ATTACHMENTS - session.attachments.length;
    if (room <= 0) {
      setEditSession((current) =>
        current ? { ...current, attachError: `You can attach up to ${MAX_ATTACHMENTS} files.` } : current,
      );
      return;
    }
    const attachError =
      files.length > room ? `Only ${room} more file${room === 1 ? "" : "s"} can be attached.` : undefined;
    const added: DraftAttachment[] = [];
    for (const file of files.slice(0, room)) {
      const key = crypto.randomUUID();
      const localKind =
        file.type.startsWith("image/") && file.type !== "image/svg+xml"
          ? ("image" as const)
          : file.type.startsWith("video/")
            ? ("video" as const)
            : undefined;
      const previewable =
        localKind || file.type.startsWith("audio/") || ["application/pdf", "text/plain"].includes(file.type);
      const localUrl = URL.createObjectURL(previewable ? file : new Blob([file], { type: "application/octet-stream" }));
      editObjectUrls.current.add(localUrl);
      const upload = new AttachmentUpload(channel, file, settings, (next) => {
        setEditSession((current) =>
          current
            ? {
                ...current,
                attachments: current.attachments.map((item) => (item.key === key ? { ...item, ...next } : item)),
              }
            : current,
        );
      });
      editUploads.current.set(key, upload);
      added.push({
        key,
        name: file.name,
        localUrl,
        localKind,
        sourceSize: file.size,
        progress: 0,
      });
      void upload.ensure().catch(() => {});
    }
    setEditSession((current) =>
      current ? { ...current, attachError, attachments: [...current.attachments, ...added] } : current,
    );
  };

  const addEditVoice = (recording: VoiceRecording) => {
    const session = latestEdit.current;
    const channel = state.channelId;
    if (!session || !signedIn || !channel || session.saving) return;
    if (session.attachments.length >= MAX_ATTACHMENTS) {
      setEditSession((current) =>
        current ? { ...current, attachError: `You can attach up to ${MAX_ATTACHMENTS} files.` } : current,
      );
      return;
    }
    if (session.attachments.some((item) => item.voice)) return;
    const key = crypto.randomUUID();
    const localUrl = URL.createObjectURL(recording.blob);
    editObjectUrls.current.add(localUrl);
    const upload = AttachmentUpload.voice(channel, recording, (next) => {
      setEditSession((current) =>
        current
          ? {
              ...current,
              attachments: current.attachments.map((item) => (item.key === key ? { ...item, ...next } : item)),
            }
          : current,
      );
    });
    editUploads.current.set(key, upload);
    const added: DraftAttachment = {
      key,
      name: VOICE_LABEL,
      localUrl,
      sourceSize: recording.blob.size,
      progress: 0,
      voice: { durationMs: recording.durationMs, waveform: recording.waveform },
    };
    setEditSession((current) =>
      current ? { ...current, attachError: undefined, attachments: [...current.attachments, added] } : current,
    );
    void upload.ensure().catch(() => {});
  };

  const removeEditAttachment = (key: string) => {
    const current = latestEdit.current;
    if (!current || current.saving) return;
    if (!key.startsWith("existing:")) {
      const removed = current.attachments.find((item) => item.key === key);
      const upload = editUploads.current.get(key);
      editUploads.current.delete(key);
      upload?.release(true);
      for (const url of [removed?.localUrl, removed?.thumbnailUrl]) {
        if (url && editObjectUrls.current.delete(url)) URL.revokeObjectURL(url);
      }
    }
    setEditSession((session) =>
      session
        ? {
            ...session,
            attachError: undefined,
            attachments: session.attachments.filter((item) => item.key !== key),
          }
        : session,
    );
  };

  const retryEditAttachment = (key: string) => {
    const upload = editUploads.current.get(key);
    if (!upload) return;
    setEditSession((session) =>
      session
        ? {
            ...session,
            error: undefined,
            attachments: session.attachments.map((item) => (item.key === key ? { ...item, error: undefined } : item)),
          }
        : session,
    );
    void upload.ensure().catch(() => {});
  };

  const toggleEditSpoiler = (key: string) => {
    setEditSession((session) =>
      session
        ? {
            ...session,
            attachments: session.attachments.map((item) =>
              item.key === key ? { ...item, spoiler: !item.spoiler } : item,
            ),
          }
        : session,
    );
  };

  const saveEdit = async (submittedText?: string) => {
    const session = latestEdit.current;
    const client = clientRef.current;
    if (!session || !client || session.saving) return;
    const text = submittedText ?? session.text;
    const hasGif = !!session.gif;
    if ((!text.trim() && session.attachments.length === 0 && !hasGif) || countCodePoints(text) > 4_000) return;
    const newItems = session.attachments.filter((item) => !item.key.startsWith("existing:"));
    if (newItems.some((item) => item.error)) {
      setEditSession((current) =>
        current ? { ...current, error: "Retry or remove the files that failed to upload." } : current,
      );
      return;
    }
    const pending = newItems
      .map((item) => ({ key: item.key, upload: editUploads.current.get(item.key) }))
      .filter((entry): entry is { key: string; upload: AttachmentUpload } => !!entry.upload);
    const needsUpload = pending.some((entry) => !entry.upload.state.attachment || entry.upload.stale);
    setEditSession((current) =>
      current ? { ...current, saving: true, waiting: needsUpload, error: undefined, attachError: undefined } : current,
    );
    try {
      const uploadedByKey = new Map<string, ChatAttachment>();
      if (pending.length) {
        const results = await Promise.all(pending.map((entry) => entry.upload.ensure()));
        pending.forEach((entry, index) => uploadedByKey.set(entry.key, results[index]));
      }
      const afterUpload = latestEdit.current;
      if (!afterUpload || afterUpload.message.id !== session.message.id || clientRef.current !== client) return;
      const nextAttachments = afterUpload.attachments.map((item) => {
        const resolved = item.key.startsWith("existing:")
          ? item.attachment!
          : (uploadedByKey.get(item.key) ?? item.attachment!);
        return { id: resolved.id, spoiler: !!item.spoiler };
      });
      const original = attachmentsOf(afterUpload.message).map((file) => ({
        id: file.id,
        spoiler: !!file.spoiler,
      }));
      const attachmentsChanged =
        nextAttachments.length !== original.length ||
        nextAttachments.some(
          (item, index) => item.id !== original[index].id || item.spoiler !== original[index].spoiler,
        );
      const originalGif = gifOf(afterUpload.message.content);
      const gifChanged =
        (afterUpload.gif?.slug ?? null) !== (originalGif?.slug ?? null) ||
        (afterUpload.gif?.kind ?? null) !== (originalGif?.kind ?? null) ||
        (afterUpload.gif?.gif ?? null) !== (originalGif?.gif ?? null) ||
        (afterUpload.gif?.webp ?? null) !== (originalGif?.webp ?? null);
      const gifPatch: ChatGif | null | undefined = gifChanged ? (afterUpload.gif ?? null) : undefined;
      await client.editMessage(
        afterUpload.message.id,
        text,
        afterUpload.message.revision ?? 1,
        attachmentsChanged ? nextAttachments : undefined,
        gifPatch,
      );
      if (gifChanged && afterUpload.gif && afterUpload.gifQuery !== undefined) {
        const key = await klipyConfig();
        if (key) shareKlipy(key, afterUpload.gif, afterUpload.gifQuery);
      }
      clearEditUploads(false);
      setEditSession(undefined);
    } catch (failure) {
      setEditSession((current) =>
        current && current.message.id === session.message.id
          ? {
              ...current,
              saving: false,
              waiting: false,
              error: failure instanceof Error ? failure.message : "Edit could not be saved. Your draft is kept.",
            }
          : current,
      );
    }
  };

  const reloadEdit = async () => {
    const session = latestEdit.current;
    const client = clientRef.current;
    if (!session || !client || session.saving) return;
    setEditSession((current) =>
      current ? { ...current, saving: true, error: undefined, attachError: undefined } : current,
    );
    try {
      const latest = await client.reloadMessage(session.message.id);
      if (latestEdit.current?.message.id !== session.message.id || clientRef.current !== client) return;
      clearEditUploads(true);
      setEditSession({
        message: latest,
        target: session.target,
        focusKey: nextEditFocusKey(),
        text: latest.content.text,
        attachments: attachmentsOf(latest).map(existingEditDraft),
        gif: gifOf(latest.content),
        saving: false,
      });
    } catch (failure) {
      setEditSession((current) =>
        current && current.message.id === session.message.id
          ? {
              ...current,
              saving: false,
              error: failure instanceof Error ? failure.message : "Couldn’t load the latest version.",
            }
          : current,
      );
    }
  };

  const refreshUrls = useCallback((ids: string[]) => {
    void refreshAttachmentUrls(ids).then((urls) => {
      if (Object.keys(urls).length) setFreshUrls((current) => ({ ...current, ...urls }));
    });
  }, []);
  useEffect(() => {
    onOnlineChange?.(state.online);
  }, [state.online, onOnlineChange]);
  const threadOpen = !!state.thread;
  useEffect(() => {
    onThreadChange?.(threadOpen);
  }, [threadOpen, onThreadChange]);

  useEffect(() => {
    if (identityReady && (!readOnly || signedIn)) clientRef.current?.identify(name, signedIn, accountId);
  }, [identityReady, name, signedIn, accountId, readOnly]);

  useEffect(() => {
    if (state.author) onAuthorChange?.(state.author);
  }, [state.author, onAuthorChange]);

  useEffect(() => {
    // Only local sends override the reader's position. Virtuoso follows incoming
    // messages using its immediate bottom state; atBottomStateChange is delayed.
    if (state.pendingSend && !state.pendingSend.threadRootId)
      listRef.current?.scrollToIndex({ index: "LAST", align: "end" });
  }, [state.pendingSend?.clientMessageId]);

  // An updated row that keeps the list height never reaches totalListHeightChanged.
  // Drop the follow intent after layout settles, so a later scrollbar drag
  // is not snapped back by an unrelated row resize.
  useLayoutEffect(() => {
    if (!followUpdatedRows.current) return;
    let frames = 3;
    let frame = requestAnimationFrame(function settle() {
      if (--frames) frame = requestAnimationFrame(settle);
      else followUpdatedRows.current = false;
    });
    return () => cancelAnimationFrame(frame);
  }, [state.channelMessages]);

  const loadOlder = useCallback(() => {
    void clientRef.current?.loadOlder();
  }, []);
  const loadNewer = useCallback(() => {
    void clientRef.current?.loadNewer();
  }, []);
  // After a prepend, keep the remembered message where the reader left it while
  // Virtuoso measures the new rows. Stops once it holds still, or as soon as the
  // reader scrolls themselves.
  useLayoutEffect(() => {
    const scroller = scrollerRef.current;
    const anchor = prependAnchor.current;
    prependAnchor.current = undefined;
    if (!scroller || !anchor) return;
    let frame = 0;
    let ticks = 0;
    let still = 0;
    let stopped = false;
    // Rendered rows' offsets from the anchor, from the last frame that showed it.
    let around = new Map<string, number>();
    // Virtuoso applies its measured-size corrections in animation frame
    // callbacks that run after one of ours would, so the reader saw each
    // half-corrected frame (the list jumped by up to a few hundred pixels).
    // Correct from a ResizeObserver callback instead: those run after every
    // animation frame callback and layout, just before paint. A hidden
    // sentinel resized each frame makes sure the callback runs every frame,
    // including frames where Virtuoso only changed scrollTop.
    const sentinel = document.createElement("div");
    sentinel.setAttribute("aria-hidden", "true");
    sentinel.style.cssText = "position:fixed;top:0;left:0;width:0;height:0;visibility:hidden;pointer-events:none";
    const anchorSelector = `.chat-message[data-message-key="${CSS.escape(anchor.key)}"]`;
    const anchorOffset = () => {
      const bounds = scroller.getBoundingClientRect();
      const scale = bounds.height / scroller.offsetHeight || 1;
      // Fast path after seeding `around`: query only the single anchor element
      // instead of calling getBoundingClientRect() on every mounted row per rAF.
      if (around.size > 0) {
        const direct = scroller.querySelector<HTMLElement>(anchorSelector);
        if (direct) return (direct.getBoundingClientRect().top - bounds.top) / scale;
      }
      const rows = new Map<string, number>();
      for (const row of scroller.querySelectorAll<HTMLElement>(".chat-message[data-message-key]")) {
        const key = row.dataset.messageKey;
        if (key) rows.set(key, (row.getBoundingClientRect().top - bounds.top) / scale);
      }
      const offset = rows.get(anchor.key);
      if (offset !== undefined) {
        around = new Map([...rows].map(([key, value]) => [key, value - offset]));
        return offset;
      }
      // Virtuoso can briefly render a range without the anchor while it
      // re-measures; place it from the nearest row seen beside it.
      let nearest: [string, number] | undefined;
      for (const [key, value] of around)
        if (rows.has(key) && (!nearest || Math.abs(value) < Math.abs(nearest[1]))) nearest = [key, value];
      return nearest && rows.get(nearest[0])! - nearest[1];
    };
    const hold = () => {
      if (stopped) return;
      const offset = anchorOffset();
      if (offset !== undefined && Math.abs(offset - anchor.offset) >= 1) {
        scroller.scrollTop += offset - anchor.offset;
        still = 0;
      } else if (++still >= 6) stop();
    };
    const observer = new ResizeObserver(hold);
    const tick = () => {
      if (++ticks > 60) return stop();
      sentinel.style.width = `${(ticks % 2) + 1}px`;
      frame = requestAnimationFrame(tick);
    };
    const inputs = ["wheel", "touchstart", "pointerdown", "keydown"] as const;
    const stop = () => {
      stopped = true;
      cancelAnimationFrame(frame);
      observer.disconnect();
      sentinel.remove();
      for (const type of inputs) scroller.removeEventListener(type, stop);
    };
    for (const type of inputs) scroller.addEventListener(type, stop, { passive: true });
    document.body.append(sentinel);
    observer.observe(sentinel);
    frame = requestAnimationFrame(tick);
    // Virtuoso re-renders the old first row (now without its date divider or
    // header) in a sync update right after this commit, before any paint.
    queueMicrotask(hold);
    return stop;
  }, [firstItemIndex]);

  const sending = !!state.pendingSend && !state.sendError;
  const channelName = direct
    ? (expectedChannelName ?? state.channelName)
    : (expectedChannelName ?? state.channelName).toLowerCase();
  // The space's name arrives with history; until then the title stays generic.
  const conversationTitle =
    !channelId || state.phase === "loading" ? undefined : direct ? channelName : `#${channelName} · ${state.spaceName}`;
  useEffect(() => {
    setConversationTitle(conversationTitle);
    return () => setConversationTitle(undefined);
  }, [conversationTitle]);
  // Kept between unrelated renders (typing, presence, the composer), like the rows built from them.
  const channelHistory = useMemo(
    () => state.channelMessages ?? state.messages.filter(isChannelMessage),
    [state.channelMessages, state.messages],
  );
  const channelMessages = useMemo(() => channelHistory.filter((message) => !message.deletedAt), [channelHistory]);
  const messages = useMemo(
    () =>
      state.pendingSend && !state.pendingSend.threadRootId ? [...channelMessages, state.pendingSend] : channelMessages,
    [channelMessages, state.pendingSend],
  );
  const markedHere = markedUnread?.channelId === channelId ? markedUnread : undefined;
  // Scans the whole history; typing, presence and send state re-render Chat
  // far more often than any of these change.
  const visitEntry = direct
    ? directVisitUnread && directVisitUnread.accountId === accountId && directVisitUnread.channelId === channelId
      ? directVisitUnread.entry
      : undefined
    : unreadVisit?.entry;
  const visitNewMessagesId = useMemo(
    () =>
      (trackChannelVisit && visitReady) || (direct && !!visitEntry)
        ? channelNewMessagesId(channelHistory, visitEntry, state.hasMore, viewerId, blockedIds)
        : undefined,
    [trackChannelVisit, visitReady, direct, channelHistory, visitEntry, state.hasMore, viewerId, blockedIds],
  );
  const newMessagesId = markedHere && !markedHere.rootId ? markedHere.messageId : visitNewMessagesId;
  const unreadIndex = useMemo(
    () => (newMessagesId ? messages.findIndex((message) => "id" in message && message.id === newMessagesId) : -1),
    [messages, newMessagesId],
  );
  const unreadIndexRef = useRef(unreadIndex);
  unreadIndexRef.current = unreadIndex;
  useEffect(() => {
    const above = unreadIndex >= 0 && firstVisibleRowRef.current > unreadIndex;
    setUnreadAboveViewport((prev) => (prev === above ? prev : above));
  }, [unreadIndex]);
  const threadNewMessagesId =
    markedHere?.rootId && markedHere.rootId === state.thread?.rootId ? markedHere.messageId : undefined;
  const messageIds = useMemo(() => messages.map((message) => message.clientMessageId), [messages]);
  arrivals.current.observe(
    "channel",
    state.channelId ?? "",
    messageIds,
    state.phase === "ready" && !state.hasNewer && !state.loadingNewer,
  );
  useArrivalTap(
    arrivals.current,
    channelMessages,
    useCallback((authorId: string) => authorId === viewerId || blockedIds.has(authorId), [viewerId, blockedIds]),
  );
  const scrollIndex =
    scrollTarget && scrollTarget !== "latest"
      ? messages.findIndex((message) => "id" in message && message.id === scrollTarget)
      : "LAST";
  // A jump's target can be deleted by the time its context loads. Deleted rows
  // are not shown, so there is nothing to scroll to; holding the target would
  // keep the conversation from following new messages for good.
  const scrollTargetGone = scrollIndex === -1 && !jumping;
  useEffect(() => {
    if (!scrollTargetGone) return;
    setScrollTarget(undefined);
    setJumpMessage(undefined);
    setActionStatus("That message was deleted.");
  }, [scrollTargetGone]);
  useEffect(() => {
    if (!scrollTarget || !listReady) return;
    if (scrollTarget === "latest" && state.hasNewer) return;
    if (scrollIndex === -1) return;
    const frame = requestAnimationFrame(() => {
      const targetId = scrollTarget;
      listRef.current?.scrollToIndex({
        index: scrollIndex,
        align: targetId === "latest" ? "end" : "center",
      });
      if (targetId !== "latest" && typeof scrollIndex === "number") {
        // Move focus onto the landed message so keyboard and screen-reader users
        // arrive directly at the jumped pin, reply, or notification target.
        requestAnimationFrame(() => {
          const target = messages[scrollIndex];
          if (!target) return;
          const article = scrollerRef.current?.querySelector<HTMLElement>(
            `article[data-message-id="${CSS.escape(target.clientMessageId)}"]`,
          );
          article?.focus({ preventScroll: true });
        });
      }
      setScrollTarget(undefined);
    });
    return () => cancelAnimationFrame(frame);
  }, [scrollTarget, scrollIndex, messages, firstItemIndex, listReady, state.hasNewer]);
  const previewStart = Math.max(
    0,
    messages.length - Math.max(20, Math.ceil((typeof window === "undefined" ? 800 : window.innerHeight) / 50)),
  );
  useLayoutEffect(() => {
    const list = initialListRef.current;
    if (list) list.scrollTop = list.scrollHeight;
  }, [messages, listReady]);
  const typing = typingIndicator(state.typingAuthors.filter((author) => !blockedIds.has(author.id)));
  const ownId = state.author?.id;
  const channelRuns = useMemo(() => blockedRuns(messages, blockedIds, ownId), [messages, blockedIds, ownId]);
  const threadRootId = state.thread?.rootId;
  const threadRuns = useMemo(() => {
    if (!threadRootId || !blockedIds.size) return EMPTY_BLOCKED_RUNS;
    const root = state.messages.find((message) => message.id === threadRootId);
    return new Map([
      ...blockedRuns(root ? [root] : [], blockedIds, ownId),
      ...blockedRuns(
        state.messages.filter((message) => message.threadRootId === threadRootId),
        blockedIds,
        ownId,
      ),
    ]);
  }, [state.messages, threadRootId, blockedIds, ownId]);
  useLayoutEffect(() => {
    if (!jumpMessage) return;
    const target = state.messages.find((message) => message.id === jumpMessage.id);
    const run = target && (target.threadRootId ? threadRuns : channelRuns).get(target.clientMessageId);
    if (run) setRevealedRuns((current) => (current.has(run.first) ? current : new Set([...current, run.first])));
  }, [jumpMessage, state.messages, threadRuns, channelRuns]);
  const toggleRun = (first: string, shown: boolean) => {
    if (!shown) setJumpMessage(undefined);
    setRevealedRuns((current) => {
      const next = new Set(current);
      if (shown) next.add(first);
      else next.delete(first);
      return next;
    });
  };
  const typingLabel = typing.label;
  const sendDraft = async (
    text: string,
    threadRootId?: string,
    broadcast = false,
    preview: { suppressEmbeds?: boolean; embeds?: ChatEmbed[] } = {},
  ) => {
    const client = clientRef.current;
    const target = threadRootId ?? "channel";
    // One send per composer waits for its files, as in the native apps: a
    // second Enter meanwhile would send the message twice.
    if (uploadWaits.current.has(target)) return;
    haptics.tap();
    const files = drafts.filter((draft) => draft.threadRootId === threadRootId);
    const sources = !state.pendingSend ? files.map((draft) => uploads.current.get(draft.key)!) : [];
    setAttachError(undefined, threadRootId);
    let attachments: ChatAttachment[];
    const waits = sources.some((upload) => !upload.state.attachment || upload.stale);
    if (waits) {
      uploadWaits.current.add(target);
      setUploadWaiting((current) => ({ ...current, [target]: true }));
    }
    try {
      attachments = (await Promise.all(sources.map((upload) => upload.ensure()))).map((attachment, index) => ({
        ...attachment,
        spoiler: latestDrafts.current.find((draft) => draft.key === files[index].key)?.spoiler,
      }));
    } catch {
      return; // The file chip owns the upload error and its Retry action.
    } finally {
      if (waits) {
        uploadWaits.current.delete(target);
        setUploadWaiting((current) => ({ ...current, [target]: false }));
      }
    }
    if (client !== clientRef.current || sources.some((upload) => ![...uploads.current.values()].includes(upload)))
      return;
    // Retain local previews after Send; the viewer still uses the server's final files.
    const local = Object.fromEntries(
      files.flatMap((item) =>
        item.attachment && item.localUrl && item.localKind
          ? [[item.attachment.id, { url: item.localUrl, video: item.localKind === "video" }] as const]
          : [],
      ),
    );
    if (Object.keys(local).length) setLocalPreviews((current) => ({ ...current, ...local }));
    const sent = await client?.send(text, {
      attachments,
      uploads: sources,
      threadRootId,
      broadcast,
      replyTo: replyTargets[threadRootId ?? "channel"],
      ...preview,
    });
    if (sent && !threadRootId && state.hasNewer) {
      setJumpMessage(undefined);
      setScrollTarget("latest");
    }
    return sent;
  };

  // One retry key per scheduled message, so a retried request returns the first.
  const scheduleKey = useRef<{ fingerprint: string; key: string } | undefined>(undefined);
  /** Schedules the channel composer's text and files; its files then belong
   * to the scheduled message, so they leave the composer without being cancelled. */
  const scheduleDraft = async (text: string, at: number, timeZone: string, options: { suppressEmbeds?: boolean }) => {
    const client = clientRef.current;
    if (!client || state.pendingSend) throw new Error("Wait for the last message to send.");
    if (uploadWaits.current.has("channel")) throw new Error("Wait for your files to finish uploading.");
    const files = drafts.filter((draft) => !draft.threadRootId);
    const sources = files.map((draft) => uploads.current.get(draft.key)!);
    const waits = sources.some((upload) => !upload.state.attachment || upload.stale);
    if (waits) {
      uploadWaits.current.add("channel");
      setUploadWaiting((current) => ({ ...current, channel: true }));
    }
    let attachments: ChatAttachment[];
    try {
      attachments = (await Promise.all(sources.map((upload) => upload.ensure()))).map((attachment, index) => ({
        ...attachment,
        spoiler: latestDrafts.current.find((draft) => draft.key === files[index].key)?.spoiler,
      }));
    } catch {
      throw new Error("A file didn’t upload. Retry it, then schedule again.");
    } finally {
      if (waits) {
        uploadWaits.current.delete("channel");
        setUploadWaiting((current) => ({ ...current, channel: false }));
      }
    }
    if (client !== clientRef.current) return;
    const replyTo = replyTargets.channel;
    const fingerprint = JSON.stringify([
      channelId,
      text,
      at,
      timeZone,
      attachments.map((file) => file.id),
      replyTo?.id,
    ]);
    if (scheduleKey.current?.fingerprint !== fingerprint)
      scheduleKey.current = { fingerprint, key: crypto.randomUUID() };
    const scheduled = await client.schedule({
      clientMessageId: scheduleKey.current.key,
      text,
      attachments,
      suppressEmbeds: options.suppressEmbeds,
      replyToId: replyTo?.id,
      sendAt: at,
      timeZone,
    });
    if (client !== clientRef.current) return;
    scheduleKey.current = undefined;
    receiveScheduled(scheduled);
    // The reply goes with it, as after a send; one chosen meanwhile stays.
    setReplyTargets((current) => (current.channel === replyTo ? { ...current, channel: undefined } : current));
    const keys = new Set(files.map((draft) => draft.key));
    for (const key of keys) uploads.current.delete(key);
    setDrafts((current) => current.filter((item) => !keys.has(item.key)));
    // It shows in the scheduled list above the composer, so no confirmation.
    haptics.tap();
  };

  // Voice messages upload as recorded, then send on their own: the composer's
  // text and staged files stay where they are. One per composer at a time.
  const voiceUploads = useRef(new Map<string, { upload: AttachmentUpload; broadcast: boolean }>());
  const [voiceSends, setVoiceSends] = useState<Record<string, { error?: string } | undefined>>({});
  const latestState = useRef(state);
  latestState.current = state;
  const setVoiceSend = (key: string, value: { error?: string } | undefined) =>
    setVoiceSends((current) => ({ ...current, [key]: value }));
  const sendVoice = async (key: string) => {
    const entry = voiceUploads.current.get(key);
    const client = clientRef.current;
    if (!entry || !client) return;
    setVoiceSend(key, {});
    let attachment: ChatAttachment;
    try {
      attachment = await entry.upload.ensure();
    } catch (error) {
      if (voiceUploads.current.get(key) === entry)
        setVoiceSend(key, { error: error instanceof UploadError ? error.message : "Failed to upload." });
      return;
    }
    if (voiceUploads.current.get(key) !== entry || client !== clientRef.current) return;
    // The client sends one message at a time and would retry the pending one instead.
    if (latestState.current.pendingSend) {
      setVoiceSend(key, { error: "Wait for your last message to send, then retry." });
      return;
    }
    // From here the pending row owns the file, with its own retry and errors.
    voiceUploads.current.delete(key);
    setVoiceSend(key, undefined);
    const threadRootId = key === "channel" ? undefined : key;
    if (!threadRootId && latestState.current.hasNewer) {
      setJumpMessage(undefined);
      setScrollTarget("latest");
    }
    await client
      .send("", {
        attachments: [attachment],
        uploads: [entry.upload],
        threadRootId,
        broadcast: entry.broadcast,
        replyTo: replyTargets[key],
      })
      .catch(() => false);
  };
  const discardVoice = (key: string) => {
    voiceUploads.current.get(key)?.upload.release(true);
    voiceUploads.current.delete(key);
    setVoiceSend(key, undefined);
  };
  const recordVoice = (recording: VoiceRecording, threadRootId?: string, broadcast = false) => {
    const channel = state.channelId;
    if (!signedIn || !channel) return;
    const key = threadRootId ?? "channel";
    voiceUploads.current.get(key)?.upload.release(true);
    voiceUploads.current.set(key, { upload: AttachmentUpload.voice(channel, recording), broadcast });
    void sendVoice(key);
  };
  useEffect(
    () => () => {
      for (const entry of voiceUploads.current.values()) entry.upload.release(true);
      voiceUploads.current.clear();
      setVoiceSends({});
    },
    [channelId],
  );
  const sendOnStop = useSyncExternalStore(subscribeVoiceSendOnStop, getVoiceSendOnStop, () => false);

  /** A KLIPY GIF goes on its own, replying where the composer would; drafts stay. */
  const sendGif = async (gif: ChatGif, query: string, threadRootId?: string, broadcast = false) => {
    const client = clientRef.current;
    if (!client || state.pendingSend) throw new Error("Wait for the last message to send.");
    haptics.tap();
    const sent = await client.send("", {
      gif,
      threadRootId,
      broadcast,
      replyTo: replyTargets[threadRootId ?? "channel"],
    });
    if (sent) {
      const key = await klipyConfig();
      if (key) shareKlipy(key, gif, query);
      if (!threadRootId && state.hasNewer) {
        setJumpMessage(undefined);
        setScrollTarget("latest");
      }
    }
    return sent;
  };

  // Share the formatters across visible rows (memoized rows compare them), but
  // follow a locale, timezone or date format change.
  const { locale, timeZone } = useMemo(() => new Intl.DateTimeFormat().resolvedOptions(), []);
  const dateFormat = useDateFormat();
  const timeFormat = useTimeFormat();
  const timeFormatter = useMemo(
    () => new Intl.DateTimeFormat(undefined, clockOptions({ hour: "numeric", minute: "2-digit" }, timeFormat)),
    [locale, timeZone, timeFormat],
  );
  const dateTimeFormatter = useMemo(
    () => messageDateTimeFormatter(dateFormat, timeFormat),
    [locale, timeZone, dateFormat, timeFormat],
  );
  const dividerFormatter = useMemo(() => dayFormatter(dateFormat), [locale, timeZone, dateFormat]);
  const pinTimeFormatter = useMemo(
    () => dateFormatter({ dateStyle: "medium", timeStyle: "short" }, dateFormat, undefined, timeFormat),
    [locale, timeZone, dateFormat, timeFormat],
  );
  // Mention labels name people from the directory; callers rebuild it on every
  // render, so rows get a lookup that only changes when the names do.
  const directoryNames = useMemo(
    () => mentionDirectory.map((candidate) => `${candidate.id}\u0000${candidate.displayName}`).join("\u0001"),
    [mentionDirectory],
  );
  const mentionNames = useMemo(() => {
    const names = new Map<string, string>();
    for (const candidate of mentionDirectory)
      if (!names.has(candidate.id)) names.set(candidate.id, candidate.displayName);
    return names;
  }, [directoryNames]);
  // Same person, within five minutes, same day, and no blocked-run bar in between.
  const joinsPrevious = useCallback(
    (
      previous: (typeof messages)[number] | undefined,
      message: (typeof messages)[number] | undefined,
      inThread: boolean,
    ) => {
      if (!hydrated || !previous || !message) return false;
      if ("id" in message && message.id === (inThread ? threadNewMessagesId : newMessagesId)) return false;
      const runs = inThread ? threadRuns : channelRuns;
      const run = "content" in message ? runs.get(message.clientMessageId) : undefined;
      if (run && (run.first === message.clientMessageId || !revealedRuns.has(run.first))) return false;
      const previousRun = "content" in previous ? runs.get(previous.clientMessageId) : undefined;
      if (previousRun && !revealedRuns.has(previousRun.first)) return false;
      return groupsWithPrevious(previous, message, { inThread });
    },
    [hydrated, threadNewMessagesId, newMessagesId, threadRuns, channelRuns, revealedRuns],
  );
  const replyToMessage = (message: ChatMessage, inThread: boolean) => {
    const root = inThread
      ? state.thread?.rootId
      : message.threadRootId && !message.broadcast
        ? message.threadRootId
        : "channel";
    if (!root) return;
    flushSync(() => {
      setReplyTarget(root, replyReference(message));
      setActionTarget(undefined);
      setShowPins(false);
      if (root === "channel") closeThread();
      else if (!inThread) openThread(root);
    });
    if (root !== "channel") document.getElementById("chat-thread-reply")?.focus();
    else composerRef.current?.focus();
  };
  const threadRoot = state.thread && state.messages.find((message) => message.id === state.thread?.rootId);
  /**
   * Mark unread moves the read position to just before `message`. Threads keep
   * unread state only for people who started or replied in them, so a thread
   * offers it only then.
   */
  const markUnreadAction = (message: ChatMessage, inThread: boolean) => {
    if (!signedIn || !channelId || visitor || isJoin(message)) return undefined;
    const rootId = inThread ? state.thread?.rootId : undefined;
    if (inThread) {
      const mine = (author?: { id: string }) => !!author && author.id === state.author?.id;
      if (
        !rootId ||
        !(mine(threadRoot?.author) || state.messages.some((item) => item.threadRootId === rootId && mine(item.author)))
      )
        return undefined;
    } else if (!onMarkUnread) return undefined;
    return () => {
      const seq = sequence(message.seq) > 0n ? (sequence(message.seq) - 1n).toString() : "0";
      const marked = { channelId, rootId, messageId: message.id };
      setMarkedUnread(marked);
      const request = rootId ? clientRef.current?.markThreadUnread(rootId, seq) : onMarkUnread?.(seq);
      void Promise.resolve(request)
        .then(() => setActionStatus("Marked unread."))
        .catch(() => {
          setMarkedUnread((current) => (current === marked ? undefined : current));
          setActionStatus("Couldn’t mark unread. Try again.");
        });
    };
  };
  const shownThreadRoot = threadRoot?.deletedAt ? undefined : threadRoot;

  const canAttach =
    signedIn && uploadsEnabled && canSend && access.attach && state.phase === "ready" && !!state.channelId;
  // Child elements fire their own enter/leave pairs; the overlay stays up until the last leave.
  const dragDepth = useRef(0);
  const [dropping, setDropping] = useState(false);
  const endDrop = () => {
    dragDepth.current = 0;
    setDropping(false);
  };
  useEffect(() => {
    // A file dropped beside the conversation would otherwise replace the app with it.
    const refuse = (event: DragEvent) => {
      if (event.defaultPrevented || !carriesFiles(event.dataTransfer)) return;
      event.preventDefault();
      if (event.type === "dragover" && event.dataTransfer) event.dataTransfer.dropEffect = "none";
      if (event.type === "drop") endDrop();
    };
    window.addEventListener("dragover", refuse);
    window.addEventListener("drop", refuse);
    return () => {
      window.removeEventListener("dragover", refuse);
      window.removeEventListener("drop", refuse);
    };
  }, []);
  const pinsToggle = state.phase === "ready" && (
    <button
      type="button"
      className="chat-pins-toggle"
      onClick={() => setShowPins(true)}
      aria-label="Pins"
      title="Pins"
      aria-haspopup="dialog"
    >
      <Pin size={18} aria-hidden="true" />
    </button>
  );
  const openAuthor = (author: ChatAuthor, anchor: HTMLElement, focusOnOpen = true) => {
    cancelHoverAuthor();
    setActionTarget(undefined);
    setMentionCard({
      person: mentionCardPerson(author, mentionDirectory, viewerId),
      anchor,
      drawer: isTouchLayout(),
      focusOnOpen,
      hoverOpened: false,
    });
  };
  const hoverAuthor = (author: ChatAuthor, anchor: HTMLElement, entered: boolean) => {
    cancelHoverAuthor();
    if (!entered) return;
    hoverAuthorTimer.current = setTimeout(() => {
      hoverAuthorTimer.current = undefined;
      if (!anchor.isConnected) return;
      const person = mentionCardPerson(author, mentionDirectory, viewerId);
      setMentionCard((current) => {
        if (current && !current.hoverOpened) return current;
        if (current && current.anchor === anchor && current.person.id === person.id) return current;
        return {
          person,
          anchor,
          drawer: false,
          focusOnOpen: false,
          hoverOpened: true,
        };
      });
    }, 150);
  };
  const rowActions = useLatestActions<RowActions>({
    cancelPress,
    holdPress: (event, onHold, row = false) => {
      const anchor = event.currentTarget;
      press.current = {
        row: row ? anchor : undefined,
        // A finger that starts a scroll moves or is cancelled before the wash
        // shows, so swiping through the list never flashes a row as held.
        wash: row ? setTimeout(() => (anchor.dataset.pressing = "true"), 150) : undefined,
        x: event.clientX,
        y: event.clientY,
        pointerId: event.pointerId,
        timer: setTimeout(() => {
          suppressClick.current = true;
          haptics.hold();
          onHold(anchor);
        }, 500),
      };
    },
    movePress: (event) => {
      const current = press.current;
      if (
        current &&
        (event.pointerId !== current.pointerId || Math.hypot(event.clientX - current.x, event.clientY - current.y) > 10)
      )
        cancelPress();
    },
    suppressNextClick: () => {
      suppressClick.current = true;
    },
    openAuthor,
    hoverAuthor,
    openMention: (user, anchor) => {
      cancelHoverAuthor();
      setActionTarget(undefined);
      setMentionCard({
        person: mentionCardPerson(user, mentionDirectory, state.author?.id),
        anchor,
        drawer: isTouchLayout(),
      });
    },
    openActions,
    toggleActions: (messageId, anchor, inThread) =>
      actionTarget?.messageId === messageId && actionTarget.mode === "actions"
        ? setActionTarget(undefined)
        : openActions(messageId, anchor, inThread),
    toggleReactionPicker: (messageId, anchor, inThread) =>
      setActionTarget(
        actionTarget?.messageId === messageId && actionTarget.mode === "emoji"
          ? undefined
          : {
              messageId,
              anchor,
              anchorRect: anchor.getBoundingClientRect(),
              mode: "emoji",
              drawer: isTouchLayout(),
              inThread,
            },
      ),
    openThread,
    prefetchThread,
    openHistory,
    openReply: (reference) => void goToMessage({ ...reference, channelId: state.channelId! }),
    toggleRun,
    reply: replyToMessage,
    react,
    showReactors,
    dismissReactionError: (messageId) => setReactionSaves((current) => ({ ...current, [messageId]: undefined })),
    viewFile,
    openConversation: (message, anchor) => void openConversation(message, anchor),
    refreshUrls,
    editRejected: () => {
      setReplyTarget("channel", state.pendingSend?.replyTo);
      const text = clientRef.current?.discardRejected();
      if (text !== undefined) composerRef.current?.restore(text);
    },
    discardRejected: () => {
      clientRef.current?.discardRejected();
    },
    dismissPending: () => {
      const text = clientRef.current?.dismissPending();
      if (text && !hasDraft) composerRef.current?.restore(text);
    },
    retrySend: () => composerRef.current?.submit(),
  });
  const rejectedEditBlocked = state.sendRejected ? hasDraft : undefined;
  const activeThreadRootId = state.thread?.rootId;
  const editingMessageId = editSession?.message.id;
  const renderMessage = useCallback(
    (
      index: number,
      message: (typeof messages)[number],
      inThread = false,
      previousInThread?: (typeof messages)[number],
      nextInThread?: (typeof messages)[number],
    ) => {
      const pending = !("content" in message);
      const run = pending ? undefined : (inThread ? threadRuns : channelRuns).get(message.clientMessageId);
      const attachments = "content" in message ? attachmentsOf(message) : message.attachments;
      const hasUserMentions = !pending && !!message.content.mentions?.some((mention) => mention.type === "user");
      // The percentages change on every tick; only a row still processing a file shows them.
      const processing = !!attachments?.some((attachment) => attachment.status === "processing");
      // A pending thread reply shows its status beside the thread composer.
      const channelPending = pending && !inThread;
      // A thread dates its own rows: the root, then each reply against the row above it.
      const above = !inThread
        ? messages[index - 1]
        : (previousInThread ?? ("id" in message && message.id === activeThreadRootId ? undefined : shownThreadRoot));
      const rowKey = `${inThread ? "t" : "c"}:${message.clientMessageId}`;
      const rowFreshUrls = pickForAttachments(attachments, freshUrls, freshUrlsCache.current, rowKey);
      const rowLocalPreviews = pickForAttachments(attachments, localPreviews, localPreviewsCache.current, rowKey);
      // Every row is built here, so this reaches the channel, its preview and the thread.
      return (
        <MessageRow
          key={message.clientMessageId}
          message={message}
          inThread={inThread}
          divider={hydrated ? dateDivider(message.createdAt, above?.createdAt, dividerFormatter) : undefined}
          runFirst={run?.first}
          runCount={run?.count}
          runShown={!!run && revealedRuns.has(run.first)}
          grouped={joinsPrevious(inThread ? previousInThread : messages[index - 1], message, inThread)}
          // The row above a follow-up gives up its bottom padding so the run reads as one block.
          continued={joinsPrevious(message, inThread ? nextInThread : messages[index + 1], inThread)}
          newMessages={!pending && message.id === (inThread ? threadNewMessagesId : newMessagesId)}
          arriving={!!arrivals.current?.has(message.clientMessageId)}
          jumpAt={!pending && jumpMessage?.id === message.id ? jumpMessage.at : undefined}
          threadActive={!inThread && !pending && activeThreadRootId === message.id}
          threadUnread={!pending && !!state.unreadThreads?.[message.id]}
          actionMode={!pending && actionTarget?.messageId === message.id ? actionTarget.mode : undefined}
          reactionSave={pending ? undefined : reactionSaves[message.id]}
          replyHidden={
            !!message.replyTo && blockedIds.has(message.replyTo.author.id) && message.replyTo.author.id !== viewerId
          }
          hydrated={hydrated}
          name={name}
          viewerId={viewerId}
          ownId={ownId}
          readOnly={!canSend}
          canReact={canReact}
          channelId={state.channelId}
          timeFormatter={timeFormatter}
          dateTimeFormatter={dateTimeFormatter}
          dayFormatter={dividerFormatter}
          mentionNames={hasUserMentions ? mentionNames : undefined}
          validAttachments={attachments}
          attachmentProgress={processing ? state.attachmentProgress : undefined}
          freshUrls={rowFreshUrls}
          localPreviews={rowLocalPreviews}
          sendError={channelPending ? state.sendError : undefined}
          sendUploadFailed={channelPending ? state.sendUploadFailed : undefined}
          sendRejected={channelPending ? state.sendRejected : undefined}
          editBlocked={channelPending ? rejectedEditBlocked : undefined}
          editing={!pending && editingMessageId === message.id}
          actions={rowActions}
        />
      );
    },
    [
      threadRuns,
      channelRuns,
      messages,
      activeThreadRootId,
      shownThreadRoot,
      freshUrls,
      localPreviews,
      hydrated,
      dividerFormatter,
      revealedRuns,
      joinsPrevious,
      threadNewMessagesId,
      newMessagesId,
      jumpMessage,
      state.unreadThreads,
      actionTarget,
      reactionSaves,
      blockedIds,
      viewerId,
      name,
      ownId,
      canSend,
      canReact,
      state.channelId,
      timeFormatter,
      dateTimeFormatter,
      mentionNames,
      state.attachmentProgress,
      state.sendError,
      state.sendUploadFailed,
      state.sendRejected,
      rejectedEditBlocked,
      editingMessageId,
      rowActions,
    ],
  );
  const composerCallbacks = useLatestActions({
    onSend: (text: string, preview?: { suppressEmbeds?: boolean; embeds?: ChatEmbed[] }) =>
      sendDraft(text, undefined, false, preview),
    onSendGif: (gif: ChatGif, query: string) => sendGif(gif, query),
    onSchedule: (text: string, at: number, timeZone: string, options: { suppressEmbeds?: boolean }) =>
      scheduleDraft(text, at, timeZone, options),
    onPreviewChange: () => {
      if (allowFollow.current) carryTimeline();
    },
    onEditLast: () => editLast(),
    onCancelReply: () => setReplyTarget("channel", undefined),
    onAdd: (files: File[]) => addFiles(files),
    onRemove: (key: string) => removeDraft(key),
    onRetry: (key: string) => retryUpload(key),
    onToggleSpoiler: (key: string) => toggleSpoiler(key),
    onVoiceRecorded: (recording: VoiceRecording, options?: { broadcast?: boolean }) =>
      getVoiceSendOnStop() ? recordVoice(recording, undefined, options?.broadcast) : stageVoice(recording, undefined),
    onSendVoice: (recording: VoiceRecording, options?: { broadcast?: boolean }) =>
      recordVoice(recording, undefined, options?.broadcast),
    onVoiceRetry: () => void sendVoice("channel"),
    onVoiceDiscard: () => discardVoice("channel"),
  });
  const channelReplyTarget = replyTargets.channel;
  const channelReplyHidden =
    !!channelReplyTarget && blockedIds.has(channelReplyTarget.author.id) && channelReplyTarget.author.id !== viewerId;
  const channelReplyDraft = useMemo(
    () =>
      channelReplyTarget ? (
        <ReplyDraft
          reference={channelReplyTarget}
          hidden={channelReplyHidden}
          onCancel={composerCallbacks.onCancelReply}
        />
      ) : undefined,
    [channelReplyTarget, channelReplyHidden, composerCallbacks],
  );
  const channelVoiceStatus = voiceSends.channel;
  const channelVoiceBlockedReason = useMemo(
    () =>
      channelDrafts.some((draft) => draft.voice)
        ? "Remove the voice message to record another"
        : channelDrafts.length >= MAX_ATTACHMENTS
          ? `You can attach up to ${MAX_ATTACHMENTS} files.`
          : undefined,
    [channelDrafts],
  );
  const channelVoice = useMemo<VoiceComposer | undefined>(() => {
    if (!signedIn || readOnly) return undefined;
    return {
      onRecorded: composerCallbacks.onVoiceRecorded,
      onSendVoice: composerCallbacks.onSendVoice,
      sendOnStop,
      blockedReason: channelVoiceBlockedReason,
      sending: !!channelVoiceStatus && !channelVoiceStatus.error,
      error: channelVoiceStatus?.error,
      onRetry: composerCallbacks.onVoiceRetry,
      onDiscard: composerCallbacks.onVoiceDiscard,
    };
  }, [signedIn, readOnly, composerCallbacks, sendOnStop, channelVoiceBlockedReason, channelVoiceStatus]);
  const channelEditing = editSession?.target === "channel" ? editSession : undefined;
  const threadEditing = state.thread && editSession?.target === state.thread.rootId ? editSession : undefined;
  const editVoiceFor = (session: typeof editSession): VoiceComposer | undefined => {
    if (!session || !signedIn || readOnly) return undefined;
    const blockedReason = session.attachments.some((draft) => draft.voice)
      ? "Remove the voice message to record another"
      : session.attachments.length >= MAX_ATTACHMENTS
        ? `You can attach up to ${MAX_ATTACHMENTS} files.`
        : undefined;
    return {
      onRecorded: addEditVoice,
      blockedReason,
    };
  };
  const editActions = useLatestActions({
    onSave: saveEdit,
    onReload: reloadEdit,
    onCancel: cancelEdit,
    onJumpToMessage: (message: ChatMessage) => {
      void goToMessage({
        id: message.id,
        channelId: message.channelId,
        threadRootId: message.threadRootId,
      });
    },
    onJumpToReply: (channelId: string, reference: ChatReplyReference) => {
      void goToMessage({
        id: reference.id,
        channelId,
        threadRootId: reference.threadRootId,
      });
    },
  });
  const buildComposerEdit = useCallback(
    (session: typeof editSession): ComposerEdit | undefined => {
      if (!session) return undefined;
      const hasMedia = session.attachments.length > 0 || !!session.gif;
      const hasFailedUpload = session.attachments.some((item) => !item.key.startsWith("existing:") && !!item.error);
      const replyTo = session.message.replyTo;
      const replyHidden = !!replyTo && blockedIds.has(replyTo.author.id) && replyTo.author.id !== viewerId;
      return {
        messageId: session.message.id,
        focusKey: session.focusKey,
        text: session.text,
        saving: session.saving,
        error: session.error,
        hasFailedUpload,
        hasMedia,
        replyTo,
        replyHidden,
        gif: session.gif,
        onSelectGif:
          signedIn && canSend && access.attach
            ? (gif, query) =>
                setEditSession((current) =>
                  current && current.message.id === session.message.id
                    ? { ...current, gif, gifQuery: query, error: undefined }
                    : current,
                )
            : undefined,
        onRemoveGif: () =>
          setEditSession((current) =>
            current && current.message.id === session.message.id
              ? { ...current, gif: undefined, gifQuery: undefined }
              : current,
          ),
        onJumpToMessage: () => editActions.onJumpToMessage(session.message),
        onJumpToReply: (reference) => editActions.onJumpToReply(session.message.channelId, reference),
        onSave: editActions.onSave,
        onReload: editActions.onReload,
        onCancel: editActions.onCancel,
      };
    },
    [blockedIds, viewerId, signedIn, canSend, access.attach, editActions],
  );
  const channelEdit = useMemo(() => buildComposerEdit(channelEditing), [buildComposerEdit, channelEditing]);
  const threadEdit = useMemo(() => buildComposerEdit(threadEditing), [buildComposerEdit, threadEditing]);
  const channelAttachmentsActive =
    (signedIn && access.attach) || (channelEditing ? channelEditing.attachments.length > 0 : channelDrafts.length > 0);
  const channelAttachmentsDisabledReason = !access.attach
    ? "You can’t attach files in this channel."
    : compression === null || state.phase === "error" || readOnly || !signedIn
      ? "File uploads are unavailable"
      : "Checking file uploads…";
  const channelAttachmentsError = channelEditing ? channelEditing.attachError : attachErrors.channel;
  const channelSendWaiting = channelEditing ? !!channelEditing.waiting : !!uploadWaiting.channel;
  const channelHasPendingSend = !!state.pendingSend;
  const channelEditVoice = useMemo(
    () => editVoiceFor(channelEditing),
    [channelEditing, signedIn, readOnly, addEditVoice],
  );
  const channelAttachments = useMemo(
    () =>
      channelAttachmentsActive
        ? channelEditing
          ? {
              enabled: canAttach,
              disabledReason: channelAttachmentsDisabledReason,
              drafts: channelEditing.attachments,
              error: channelAttachmentsError,
              sendWaiting: channelSendWaiting,
              onAdd: addEditFiles,
              onRemove: removeEditAttachment,
              onRetry: retryEditAttachment,
              onToggleSpoiler: toggleEditSpoiler,
              voice: channelEditVoice,
            }
          : {
              enabled: canAttach,
              // Like every client: checking while settings or the conversation load, else unavailable.
              disabledReason: channelAttachmentsDisabledReason,
              drafts: channelDrafts,
              error: channelAttachmentsError,
              sendWaiting: channelSendWaiting,
              onAdd: composerCallbacks.onAdd,
              onRemove: composerCallbacks.onRemove,
              onRetry: composerCallbacks.onRetry,
              onToggleSpoiler: composerCallbacks.onToggleSpoiler,
              // A pending send carries these files; editing would cancel them under it.
              editing: channelHasPendingSend ? undefined : draftEditing,
              voice: channelVoice,
            }
        : undefined,
    [
      channelAttachmentsActive,
      channelEditing,
      canAttach,
      channelAttachmentsDisabledReason,
      channelDrafts,
      channelAttachmentsError,
      channelSendWaiting,
      composerCallbacks,
      channelHasPendingSend,
      draftEditing,
      channelVoice,
      channelEditVoice,
    ],
  );
  const threadLoading = !!state.thread?.loading;
  const threadCallbacks = useLatestActions({
    onEditLast: () => (threadRootId ? editLast(threadRootId) : false),
    onSend: (text: string, broadcast?: boolean, preview?: { suppressEmbeds?: boolean; embeds?: ChatEmbed[] }) =>
      sendDraft(text, threadRootId, broadcast, preview),
    onSendGif: (gif: Parameters<typeof sendGif>[0], query: string, broadcast?: boolean) =>
      sendGif(gif, query, threadRootId, broadcast),
    onAdd: (files: File[]) => addFiles(files, threadRootId),
    onReplyChange: (reference?: ChatReplyReference) => {
      if (threadRootId) setReplyTarget(threadRootId, reference);
    },
    onVoiceRecorded: (recording: Parameters<typeof recordVoice>[0], options?: { broadcast?: boolean }) =>
      getVoiceSendOnStop()
        ? recordVoice(recording, threadRootId, options?.broadcast)
        : stageVoice(recording, threadRootId),
    onSendVoice: (recording: Parameters<typeof recordVoice>[0], options?: { broadcast?: boolean }) =>
      recordVoice(recording, threadRootId, options?.broadcast),
    onVoiceRetry: () => {
      if (threadRootId) void sendVoice(threadRootId);
    },
    onVoiceDiscard: () => {
      if (threadRootId) discardVoice(threadRootId);
    },
  });
  const threadVoiceStatus = threadRootId ? voiceSends[threadRootId] : undefined;
  const threadVoiceBlockedReason = useMemo(
    () =>
      threadDrafts.some((draft) => draft.voice)
        ? "Remove the voice message to record another"
        : threadDrafts.length >= MAX_ATTACHMENTS
          ? `You can attach up to ${MAX_ATTACHMENTS} files.`
          : undefined,
    [threadDrafts],
  );
  const threadVoice = useMemo<VoiceComposer | undefined>(() => {
    if (!threadRootId || !signedIn || readOnly) return undefined;
    return {
      onRecorded: threadCallbacks.onVoiceRecorded,
      onSendVoice: threadCallbacks.onSendVoice,
      sendOnStop,
      blockedReason: threadVoiceBlockedReason,
      sending: !!threadVoiceStatus && !threadVoiceStatus.error,
      error: threadVoiceStatus?.error,
      onRetry: threadCallbacks.onVoiceRetry,
      onDiscard: threadCallbacks.onVoiceDiscard,
    };
  }, [threadRootId, signedIn, readOnly, threadCallbacks, sendOnStop, threadVoiceBlockedReason, threadVoiceStatus]);
  const threadEditVoice = useMemo(() => editVoiceFor(threadEditing), [threadEditing, signedIn, readOnly, addEditVoice]);
  const threadAttachmentsActive =
    (signedIn && access.attach) || (threadEditing ? threadEditing.attachments.length > 0 : threadDrafts.length > 0);
  const threadAttachmentsError = threadEditing
    ? threadEditing.attachError
    : threadRootId
      ? attachErrors[threadRootId]
      : undefined;
  const threadSendWaiting = threadEditing ? !!threadEditing.waiting : !!(threadRootId && uploadWaiting[threadRootId]);
  const threadAttachments = useMemo(
    () =>
      threadAttachmentsActive
        ? threadEditing
          ? {
              enabled: canAttach && !threadLoading,
              disabledReason: channelAttachmentsDisabledReason,
              drafts: threadEditing.attachments,
              error: threadAttachmentsError,
              sendWaiting: threadSendWaiting,
              onAdd: addEditFiles,
              onRemove: removeEditAttachment,
              onRetry: retryEditAttachment,
              onToggleSpoiler: toggleEditSpoiler,
              voice: threadEditVoice,
            }
          : {
              enabled: canAttach && !threadLoading,
              disabledReason: channelAttachmentsDisabledReason,
              drafts: threadDrafts,
              error: threadAttachmentsError,
              sendWaiting: threadSendWaiting,
              onAdd: threadCallbacks.onAdd,
              onRemove: removeDraft,
              onRetry: retryUpload,
              onToggleSpoiler: toggleSpoiler,
              editing: channelHasPendingSend ? undefined : draftEditing,
              voice: threadVoice,
            }
        : undefined,
    [
      threadAttachmentsActive,
      threadEditing,
      canAttach,
      threadLoading,
      channelAttachmentsDisabledReason,
      threadDrafts,
      threadAttachmentsError,
      threadSendWaiting,
      threadCallbacks,
      channelHasPendingSend,
      draftEditing,
      threadVoice,
      threadEditVoice,
    ],
  );
  const markListReady = useCallback(() => setListReady(true), []);
  const virtuosoContext = useMemo<HistoryContext>(
    () => ({
      hasMore: state.hasMore,
      loadingOlder: state.loadingOlder,
      olderError: state.olderError,
      loadOlder,
      onListReady: listReady ? undefined : markListReady,
      newer: state.hasNewer
        ? {
            loading: state.loadingNewer,
            error: state.newerError,
            load: loadNewer,
          }
        : undefined,
    }),
    [
      state.hasMore,
      state.loadingOlder,
      state.olderError,
      loadOlder,
      listReady,
      markListReady,
      state.hasNewer,
      state.loadingNewer,
      state.newerError,
      loadNewer,
    ],
  );
  const initialTopMostItemIndex = useMemo(
    () => ({
      index: scrollIndex === -1 ? ("LAST" as const) : scrollIndex,
      align: (scrollTarget && scrollTarget !== "latest" ? "center" : "end") as "center" | "end",
    }),
    [scrollIndex, scrollTarget],
  );
  const virtuosoTotalListHeightChanged = useCallback(() => {
    if (followUpdatedRows.current && allowFollow.current)
      listRef.current?.scrollToIndex({ index: "LAST", align: "end" });
    followUpdatedRows.current = false;
  }, []);
  const virtuosoStartReached = useCallback(() => {
    if (!state.olderError) loadOlder();
  }, [state.olderError, loadOlder]);
  const lastVisibleRowRef = useRef(-1);
  const virtuosoRangeChanged = useCallback(
    ({ startIndex, endIndex }: { startIndex: number; endIndex: number }) => {
      const localStart = Math.max(0, startIndex - firstItemIndex);
      firstVisibleRowRef.current = localStart;
      lastVisibleRowRef.current = Math.max(0, endIndex - firstItemIndex);
      const idx = unreadIndexRef.current;
      const above = idx >= 0 && localStart > idx;
      setUnreadAboveViewport((prev) => (prev === above ? prev : above));
      if (readerScrolled.current && localStart < OLDER_PREFETCH_ROWS && !state.olderError) loadOlder();
    },
    [firstItemIndex, state.olderError, loadOlder],
  );
  const virtuosoAtBottomStateChange = useCallback((atBottom: boolean) => {
    atBottomRef.current = atBottom;
    if (atBottom) readNowRef.current();
  }, []);
  const markReaderScrolled = useCallback(() => {
    followUpdatedRows.current = false;
    readerScrolled.current = true;
  }, []);
  const virtuosoKeyDown = useCallback((event: React.KeyboardEvent<HTMLDivElement>) => {
    followUpdatedRows.current = false;
    readerScrolled.current = true;
    if (event.target === event.currentTarget && event.key === "End") {
      event.preventDefault();
      listRef.current?.scrollToIndex({
        index: "LAST",
        align: "end",
      });
      return;
    }
    if (event.target === event.currentTarget && event.key === "Home") {
      event.preventDefault();
      listRef.current?.scrollToIndex({
        index: 0,
        align: "start",
      });
      return;
    }
    if (
      (event.key === "ArrowUp" || event.key === "ArrowDown") &&
      !event.altKey &&
      !event.ctrlKey &&
      !event.metaKey &&
      !(event.target as HTMLElement).closest("input, textarea, [contenteditable='true']")
    ) {
      const scrollerEl = scrollerRef.current;
      if (!scrollerEl) return;
      const articles = Array.from(scrollerEl.querySelectorAll<HTMLElement>("article[tabindex='-1']"));
      if (!articles.length) return;
      const activeArticle = (event.target as HTMLElement).closest<HTMLElement>("article[tabindex='-1']");
      const currentIdx = activeArticle ? articles.indexOf(activeArticle) : -1;
      const nextIdx =
        currentIdx === -1
          ? event.key === "ArrowUp"
            ? articles.length - 1
            : 0
          : event.key === "ArrowUp"
            ? Math.max(0, currentIdx - 1)
            : Math.min(articles.length - 1, currentIdx + 1);
      if (articles[nextIdx] && articles[nextIdx] !== activeArticle) {
        event.preventDefault();
        articles[nextIdx].focus();
      }
    }
  }, []);
  const jumpToLatest = useCallback(
    (smooth: boolean) => {
      if (state.hasNewer) {
        setJumpMessage(undefined);
        setScrollTarget("latest");
        clientRef.current?.retryLoad();
        return;
      }
      followUpdatedRows.current = false;
      listRef.current?.scrollToIndex({
        index: "LAST",
        align: "end",
        behavior: smooth ? "smooth" : "auto",
      });
    },
    [state.hasNewer],
  );
  const virtuosoItemContent = useCallback(
    (index: number, message: (typeof messages)[number]) => renderMessage(index - firstItemIndex, message),
    [renderMessage, firstItemIndex],
  );

  const pinsOpen = showPins && state.phase === "ready";
  // Opened from pins, the viewer renders inside that dialog, which then treats it as its own layer.
  const viewer = viewerTarget && viewerSource && (
    <LazyBoundary resetKey={`${viewerSource.id}:${viewerTarget.attachmentId}`}>
      <MediaViewer
        // Forwarded originals have no URL refresh, like their inline previews.
        attachments={
          viewerTarget.forwarded ? attachmentsOf(viewerSource) : withFreshUrls(attachmentsOf(viewerSource), freshUrls)
        }
        attachmentId={viewerTarget.attachmentId}
        anchor={viewerTarget.anchor}
        author={viewerSource.author.name}
        sentAt={viewerSource.createdAt}
        onClose={closeViewer}
        onExpired={viewerTarget.forwarded ? undefined : refreshUrls}
        onHideSpoiler={viewerTarget.onHideSpoiler}
      />
    </LazyBoundary>
  );

  const headingAlerts = (state.phase === "ready" && !!state.error) || !!pinError;
  const offlineStatus = (
    <span className="chat-offline" role="status">
      {state.phase === "error" ? "Offline" : "Connecting…"}
    </span>
  );
  return (
    <SendPendingContext value={!!state.pendingSend}>
      <div className="chat-layout" data-thread-open={!!state.thread}>
        <section
          className="chat-panel"
          aria-labelledby="chat-heading"
          onDragEnter={(event) => {
            if (
              !canAttach ||
              (channelEditing && gifOf(channelEditing.message.content)) ||
              !carriesFiles(event.dataTransfer)
            )
              return;
            dragDepth.current += 1;
            setDropping(true);
          }}
          onDragLeave={() => {
            if (!dragDepth.current) return;
            dragDepth.current -= 1;
            if (!dragDepth.current) setDropping(false);
          }}
          onDragOver={(event) => {
            if (
              !canAttach ||
              (channelEditing && gifOf(channelEditing.message.content)) ||
              !carriesFiles(event.dataTransfer)
            )
              return;
            event.preventDefault();
            event.dataTransfer.dropEffect = "copy";
          }}
          onDrop={(event) => {
            endDrop();
            if (
              !canAttach ||
              (channelEditing && gifOf(channelEditing.message.content)) ||
              !event.dataTransfer.files.length
            )
              return;
            event.preventDefault();
            if (channelEditing) addEditFiles([...event.dataTransfer.files]);
            else addFiles([...event.dataTransfer.files]);
          }}
        >
          {dropping && canAttach && !(channelEditing && gifOf(channelEditing.message.content)) && (
            <DropOverlay
              channelName={channelName}
              direct={direct}
              attached={channelEditing ? channelEditing.attachments.length : channelDrafts.length}
            />
          )}
          <header className="chat-heading">
            {headerLeading}
            {(() => {
              const peerProfile: MentionCardPerson | undefined =
                direct && !directGroup && !visitor && directPeerId && directPeerId !== viewerId
                  ? {
                      id: directPeerId,
                      username: directPeer?.username,
                      displayName: directPeer?.displayName ?? channelName,
                      avatarId: directPeer?.avatarId,
                      avatarAsset: directPeer?.avatarAsset,
                      avatarUrl: directPeer?.avatarUrl,
                      admin: directPeer?.admin,
                      team: directPeer?.team ?? team,
                      self: false,
                    }
                  : undefined;
              const peerSpaces = peerProfile ? (profileSpaces?.(peerProfile.id) ?? []) : [];
              const peerBlocked = peerProfile ? blockedIds.has(peerProfile.id) : false;
              const peerCanInvite = !!peerProfile && !peerBlocked && !!peerProfile.username && peerSpaces.length > 0;
              const peerCanBlock =
                !!peerProfile && !!onBlockAuthor && (peerBlocked || (!peerProfile.admin && !peerProfile.team));
              const peerAvatar = directPeer ? (
                <span className="chat-peer-avatar">
                  <Avatar person={directPeer} name={channelName} />
                </span>
              ) : undefined;
              return (
                <>
                  <h2 id="chat-heading" className={showTitle ? "chat-channel-title" : "sr-only"}>
                    {showTitle && peerProfile && (peerCanInvite || peerCanBlock) ? (
                      <DirectPeerHeaderMenu
                        person={peerProfile}
                        title={channelName}
                        avatar={peerAvatar}
                        spaces={peerSpaces}
                        onBlock={onBlockAuthor}
                      />
                    ) : (
                      <>
                        {direct && directGroup ? (
                          <span className="chat-peer-avatar">
                            <GroupAvatar members={directGroup.members} accountId={viewerId} />
                          </span>
                        ) : (
                          direct && peerAvatar
                        )}
                        <span className="chat-title-text">
                          {direct ? "" : "# "}
                          {channelName}
                          {visitor && !direct && <span className="chat-channel-space"> · {state.spaceName}</span>}
                        </span>
                      </>
                    )}
                  </h2>
                  {/* Phones: the name opens the channel's menu, as in Slack; Pins and Members move there. */}
                  {showTitle && state.phase === "ready" && (
                    <details
                      className="chat-title-menu"
                      onClick={(event) => {
                        // Choosing an item closes the menu. Focus its visible summary first, so a
                        // dialog opened from the item (Pins) returns focus there, not to the hidden item.
                        if ((event.target as HTMLElement).closest(".chat-header-menu button")) {
                          event.currentTarget.open = false;
                          event.currentTarget.querySelector("summary")?.focus();
                        }
                      }}
                      onKeyDown={(event) => {
                        if (event.key === "Escape" && event.currentTarget.open) {
                          event.preventDefault();
                          event.currentTarget.open = false;
                          event.currentTarget.querySelector("summary")?.focus();
                        }
                      }}
                      onBlur={(event) => {
                        // Safari can blur the summary without focusing a tapped menu button.
                        // Keep the item mounted until its click; outside taps close the menu
                        // through Spaces' pointer handler. A known focus destination still
                        // closes it when keyboard navigation leaves the menu.
                        if (event.relatedTarget && !event.currentTarget.contains(event.relatedTarget))
                          event.currentTarget.open = false;
                      }}
                    >
                      <summary aria-label={`${direct ? "" : "#"}${channelName} options`}>
                        <span className="chat-title-name">
                          {direct && directGroup ? (
                            <span className="chat-peer-avatar">
                              <GroupAvatar members={directGroup.members} accountId={viewerId} />
                            </span>
                          ) : (
                            direct && peerAvatar
                          )}
                          <span className="chat-title-text">
                            {direct ? "" : "# "}
                            {channelName}
                          </span>
                          <ChevronDown size={16} aria-hidden="true" />
                        </span>
                        {headerSubtitle && <small className="chat-title-subtitle">{headerSubtitle}</small>}
                      </summary>
                      <div className="chat-header-menu">
                        <button type="button" aria-haspopup="dialog" onClick={() => setShowPins(true)}>
                          <Pin size={16} aria-hidden="true" />
                          Pins
                        </button>
                        {peerProfile && peerCanInvite && (
                          <button
                            type="button"
                            aria-haspopup="dialog"
                            onClick={(event) => {
                              setMentionCard({
                                person: peerProfile,
                                anchor: event.currentTarget,
                                drawer: true,
                                initialChoosingSpace: true,
                              });
                            }}
                          >
                            <UserPlus size={16} aria-hidden="true" />
                            Invite to space
                          </button>
                        )}
                        {headerMenu}
                      </div>
                    </details>
                  )}
                </>
              );
            })()}
            {headerCenter}
            {pinsToggle}
            {headerActions}

            {!state.online && showConnectionStatus && !headingAlerts && offlineStatus}
            {headingAlerts && (
              <div className="chat-heading-alerts">
                {/* Stacked with the alerts rather than drawn underneath them. */}
                {!state.online && showConnectionStatus && offlineStatus}
                {state.phase === "ready" && state.error && (
                  <div className="chat-refresh-error" role="alert">
                    {state.error}{" "}
                    <button type="button" onClick={() => clientRef.current?.retryLoad()}>
                      Retry
                    </button>
                  </div>
                )}
                {pinError && (
                  <div className="chat-refresh-error" role="alert">
                    {pinError.text}{" "}
                    <button
                      type="button"
                      disabled={pinning.has(pinError.messageId)}
                      onClick={() => void pin(pinError.messageId, pinError.active)}
                    >
                      Retry
                    </button>{" "}
                    <button type="button" onClick={() => setPinError(undefined)}>
                      Dismiss
                    </button>
                  </div>
                )}
              </div>
            )}
          </header>
          {headerBelow}

          <div className="chat-messages" aria-busy={state.phase === "loading"}>
            {(() => {
              if (state.phase !== "ready" || pinsOpen) return null;
              const unreadOlder =
                unreadIndex === -1 &&
                !!visitEntry &&
                state.hasMore &&
                ((visitEntry.unreadCount ?? 0) > 0 ||
                  BigInt(visitEntry.lastSeq || "0") > BigInt(visitEntry.readSeq || "0"));
              const unreadKey = newMessagesId ?? (unreadOlder ? `older:${visitEntry.readSeq}` : undefined);
              if (!unreadKey || dismissedUnreadKey === unreadKey) return null;
              const aboveViewport = unreadIndex >= 0 && unreadAboveViewport;
              if (!aboveViewport && !unreadOlder) return null;
              const count = unreadIndex >= 0 ? messages.length - unreadIndex : (visitEntry?.unreadCount ?? 0);
              const label = count > 0 ? `${count} unread ${count === 1 ? "message" : "messages"}` : "Unread messages";
              return (
                <div className="chat-unread-banner" role="region" aria-label="Unread messages">
                  <span>{label}</span>
                  <div className="chat-unread-banner-actions">
                    <button
                      type="button"
                      className="chat-unread-jump"
                      disabled={unreadIndex < 0 && state.loadingOlder}
                      onClick={() => {
                        if (unreadIndex >= 0) {
                          setDismissedUnreadKey(unreadKey);
                          listRef.current?.scrollToIndex({
                            index: unreadIndex,
                            align: "start",
                            behavior: "smooth",
                          });
                        } else {
                          loadOlder();
                        }
                      }}
                    >
                      {unreadIndex >= 0 ? "Jump to unread" : state.loadingOlder ? "Loading…" : "Load unread"}
                    </button>
                    <button
                      type="button"
                      className="chat-unread-dismiss"
                      onClick={() => {
                        setDismissedUnreadKey(unreadKey);
                        setMarkedUnread(undefined);
                        setUnreadVisit((prev) => (prev ? { ...prev, entry: undefined } : undefined));
                        setDirectVisitUnread((prev) => (prev ? { ...prev, entry: undefined } : undefined));
                        readCallback.current?.(readCursor);
                      }}
                    >
                      Mark as read
                    </button>
                  </div>
                </div>
              );
            })()}
            {pinsOpen && (
              <PinsDialog
                onClose={closePins}
                actionsOpen={
                  !!(
                    actionTarget ||
                    reactorsTarget ||
                    forwardTarget ||
                    conversationTarget ||
                    historyTarget ||
                    deleteTarget ||
                    mentionCard
                  )
                }
              >
                <div className="chat-pins">
                  {jumpError && (
                    <p className="chat-inline-error" role="alert">
                      {jumpError}
                    </p>
                  )}
                  {!state.pinnedMessages.length ? (
                    <div className="chat-state chat-pins-empty">
                      <SquishyCaper size={116} showCaption={false} reportClient="web" />
                      <p>No pinned messages.</p>
                    </div>
                  ) : (
                    state.pinnedMessages.map((message) => (
                      <article
                        className={`chat-message chat-pinned-message chat-message-pinned${message.pin?.author.id === viewerId ? " chat-message-pinned-own" : ""}`}
                        key={message.id}
                        aria-busy={jumping === message.id}
                        onClick={(event) => {
                          // The Go button is the keyboard action. Plain card clicks do
                          // the same; links, media, profiles and text selection keep theirs.
                          if (
                            event.defaultPrevented ||
                            (event.target as Element).closest(
                              "button, a, input, textarea, audio, video, [role=button]",
                            ) ||
                            window.getSelection()?.isCollapsed === false
                          )
                            return;
                          void goToMessage(message);
                        }}
                      >
                        {message.replyTo && (
                          <ReplyContext
                            motionKey={message.clientMessageId}
                            reference={message.replyTo}
                            hidden={blockedIds.has(message.replyTo.author.id) && message.replyTo.author.id !== viewerId}
                            onOpen={() => void goToMessage({ ...message.replyTo!, channelId: state.channelId! })}
                          />
                        )}
                        {message.pin && (
                          <PinMarker author={message.pin.author} viewerId={viewerId} actions={rowActions} />
                        )}
                        <AuthorAvatar author={message.author} name={name} actions={rowActions} />
                        <header>
                          <AuthorName author={message.author} name={name} actions={rowActions} />
                          <time dateTime={message.createdAt}>
                            {hydrated ? timeLabel(message.createdAt, pinTimeFormatter) : ""}
                          </time>
                        </header>
                        {message.content.text && (
                          <div className="chat-message-text">
                            <MessageText
                              text={message.content.text}
                              mentions={message.content.mentions}
                              mentionNames={
                                "content" in message &&
                                message.content.mentions?.some((mention) => mention.type === "user")
                                  ? mentionNames
                                  : undefined
                              }
                              actions={rowActions}
                            />
                          </div>
                        )}
                        <MessageGif content={message.content} />
                        <MessageAttachments
                          attachments={withFreshUrls(attachmentsOf(message), freshUrls)}
                          progress={state.attachmentProgress}
                          localPreviews={localPreviews}
                          onExpired={refreshUrls}
                          onView={viewFile(message.id)}
                        />
                        <MessageEmbeds embeds={embedsOf(message)} />
                        <ForwardCard
                          message={message}
                          onOpen={(anchor) => void openConversation(message, anchor)}
                          onView={viewFile(message.id, true)}
                        />
                        <div className="chat-pinned-navigation">
                          <button type="button" disabled={!!jumping} onClick={() => void goToMessage(message)}>
                            {jumping === message.id ? "Loading message…" : "Go to message"}
                            <ArrowRight size={14} aria-hidden="true" />
                          </button>
                        </div>
                        <button
                          type="button"
                          className="chat-message-actions-trigger"
                          aria-label={`Message actions for ${message.author.name}`}
                          title="More actions"
                          aria-haspopup="dialog"
                          aria-expanded={actionTarget?.messageId === message.id && actionTarget.mode === "actions"}
                          onClick={(event) =>
                            actionTarget?.messageId === message.id && actionTarget.mode === "actions"
                              ? setActionTarget(undefined)
                              : openActions(message.id, event.currentTarget, false)
                          }
                        >
                          <MoreHorizontal size={14} aria-hidden="true" />
                        </button>
                      </article>
                    ))
                  )}
                </div>
                {viewer}
              </PinsDialog>
            )}
            <div className="chat-timeline" inert={pinsOpen} aria-hidden={pinsOpen} {...keyboardDismiss}>
              {state.phase === "loading" && (
                <div className="chat-loading">
                  <div className="chat-loading-skeleton">
                    <MessageSkeleton />
                  </div>
                  <div className="chat-loading-mascot">
                    <SquishyCaper size={140} reportClient="web" />
                  </div>
                </div>
              )}
              {state.phase === "error" && (
                <div className="chat-state chat-error" role="alert">
                  <SquishyCaper size={132} error showCaption={false} reportClient="web" />
                  <p>{state.error}</p>
                  <button type="button" onClick={() => clientRef.current?.retryLoad()}>
                    Try again
                  </button>
                </div>
              )}
              {state.phase === "ready" && !messages.length && state.hasMore && (
                <HistoryHeader
                  context={{ hasMore: true, loadingOlder: state.loadingOlder, olderError: state.olderError, loadOlder }}
                />
              )}
              {state.phase === "ready" && !messages.length && !state.hasMore && !state.hasNewer && (
                <div className="chat-state chat-empty">
                  <SquishyCaper
                    key={state.channelId || channelId || "empty"}
                    size={148}
                    showCaption={false}
                    reportClient="web"
                    className="chat-empty-squishy"
                  />
                  {direct && viewerId && directPeerId === viewerId ? (
                    <p>You can message yourself here to keep notes, reminders, and ideas.</p>
                  ) : (
                    <>
                      <p>No messages yet.</p>
                      <small>
                        {team
                          ? "Messages here go to the Caper team."
                          : direct && directGroup
                            ? "Only the people in this group can read it."
                            : direct
                              ? `Only you and ${channelName} can read this conversation.`
                              : `Start the conversation in #${channelName}.`}
                      </small>
                      {!direct && !team && onInvitePeople && (
                        <button type="button" className="chat-empty-invite" onClick={onInvitePeople}>
                          <UserPlus aria-hidden="true" />
                          Invite people
                        </button>
                      )}
                    </>
                  )}
                </div>
              )}
              {state.phase === "ready" && messages.length > 0 && hydrated && (
                <Virtuoso
                  key={listWindow}
                  ref={listRef}
                  scrollerRef={attachScroller}
                  data={messages}
                  firstItemIndex={firstItemIndex}
                  alignToBottom
                  initialTopMostItemIndex={initialTopMostItemIndex}
                  computeItemKey={computeMessageItemKey}
                  defaultItemHeight={70}
                  itemSize={measureItem}
                  // Measure before paint so the preview handoff and live follow
                  // do not use the previous frame's estimated row heights.
                  skipAnimationFrameInResizeObserver
                  increaseViewportBy={INCREASE_VIEWPORT_BY}
                  followOutput={allowFollow.current ? "auto" : false}
                  atBottomThreshold={80}
                  atBottomStateChange={virtuosoAtBottomStateChange}
                  totalListHeightChanged={virtuosoTotalListHeightChanged}
                  startReached={virtuosoStartReached}
                  // Fetch the next page while the reader still has rows above them,
                  // so scrolling back through history doesn't stall at the top. Only
                  // once they scroll: the list's first ranges, before it settles at
                  // its opening position, start at the top, and opening a channel
                  // must not fetch a page nobody asked for.
                  rangeChanged={virtuosoRangeChanged}
                  components={listComponents}
                  context={virtuosoContext}
                  className="chat-scroller"
                  aria-hidden={!listReady}
                  tabIndex={listReady ? 0 : -1}
                  role="region"
                  aria-label={`Messages in ${channelName}`}
                  onWheel={markReaderScrolled}
                  onTouchMove={markReaderScrolled}
                  // Covers scrollbar drags, which send no wheel or touch events.
                  onPointerDown={markReaderScrolled}
                  onKeyDown={virtuosoKeyDown}
                  itemContent={virtuosoItemContent}
                />
              )}
              {state.phase === "ready" && messages.length > 0 && !listReady && (
                <div
                  ref={initialListRef}
                  className="chat-initial-messages"
                  role="region"
                  aria-label={`Messages in ${channelName}`}
                >
                  <HistoryHeader
                    context={{
                      hasMore: state.hasMore,
                      loadingOlder: false,
                      loadOlder,
                    }}
                  />
                  <div className="chat-initial-rows">
                    <MediaPreviewContext value={true}>
                      {messages
                        .slice(previewStart)
                        .map((message, index) => renderMessage(previewStart + index, message))}
                    </MediaPreviewContext>
                  </div>
                </div>
              )}
              <p className="sr-only" aria-live="polite" aria-atomic="true">
                {state.phase === "ready" && announcement}
              </p>
              <p className="sr-only" role="status">
                {actionStatus?.text}
              </p>
              <p className="chat-action-status" aria-hidden="true" key={actionStatus?.key}>
                {actionStatus?.text}
              </p>
              {state.phase === "ready" && listReady && (
                <JumpToLatest
                  scroller={scroller}
                  messages={messages}
                  viewerId={viewerId}
                  blockedIds={blockedIds}
                  detached={state.hasNewer}
                  lastVisibleIndexRef={lastVisibleRowRef}
                  onJump={jumpToLatest}
                />
              )}
            </div>
          </div>

          {mentionCard && (
            <MentionCard
              key={mentionCard.person.id}
              target={mentionCard}
              onClose={() => setMentionCard(undefined)}
              onMessage={
                direct && !directGroup && !visitor && directPeerId && mentionCard.person.id === directPeerId
                  ? undefined
                  : onMessagePerson
              }
              spaces={profileSpaces?.(mentionCard.person.id)}
              onBlock={
                onBlockAuthor &&
                ((author) => {
                  setMentionCard(undefined);
                  setShowPins(false);
                  onBlockAuthor(author);
                })
              }
            />
          )}

          {actionTarget && actionMessage && !actionMessage.deletedAt && (
            <MessageActions
              key={actionMessage.id}
              message={actionMessage}
              target={actionTarget}
              spaceId={spaceId}
              authorId={viewerId}
              canReact={canReact && !!state.author}
              canPin={!readOnly && access.pin && !!state.author}
              pinning={pinning.has(actionMessage.id)}
              onReact={react}
              onPin={pin}
              canForward={
                signedIn && !!state.author && !state.author.isGuest && actionMessage.forward?.message !== null
              }
              onForward={() => {
                setForwardTarget({
                  messageId: actionMessage.id,
                  anchor: actionTarget.anchor,
                });
                setActionTarget(undefined);
              }}
              canEdit={
                !actionMessage.forward &&
                !isJoin(actionMessage) &&
                canSend &&
                !state.author?.isGuest &&
                state.author?.id === actionMessage.author.id
              }
              canDelete={
                !actionMessage.deletedAt &&
                !readOnly &&
                !state.author?.isGuest &&
                (state.author?.id === actionMessage.author.id || (access.manageMessages && !!state.author))
              }
              onDelete={() => {
                actionTarget.anchor.focus({ preventScroll: true });
                setActionTarget(undefined);
                cancelEdit();
                setHistoryTarget(undefined);
                setDeleteTarget(actionMessage.id);
              }}
              onClose={() => setActionTarget(undefined)}
              onCopied={setActionStatus}
              onReply={
                actionTarget.inThread
                  ? undefined
                  : () => openThread(actionMessage.threadRootId ?? actionMessage.id, true)
              }
              onPrefetchThread={
                actionTarget.inThread ? undefined : () => prefetchThread(actionMessage.threadRootId ?? actionMessage.id)
              }
              onReplyMessage={
                canSend && state.author && !state.pendingSend
                  ? () => replyToMessage(actionMessage, actionTarget.inThread)
                  : undefined
              }
              onEdit={() => {
                openEdit(actionMessage.id, actionTarget.inThread);
              }}
              onHistory={() => {
                actionTarget.anchor.focus({ preventScroll: true });
                openHistory(actionMessage.id);
              }}
              onViewReactions={(emoji) => showReactors(actionMessage.id, emoji, actionTarget.anchor)}
              onMarkUnread={markUnreadAction(actionMessage, actionTarget.inThread)}
              block={
                onBlockAuthor &&
                !actionMessage.author.isGuest &&
                actionMessage.author.id !== state.author?.id &&
                (!actionMessage.author.admin || blockedIds.has(actionMessage.author.id))
                  ? {
                      blocked: blockedIds.has(actionMessage.author.id),
                      name: actionMessage.author.name,
                      onBlock: () => onBlockAuthor(actionMessage.author),
                      onUnblock: () => unblock(actionMessage.author.id),
                    }
                  : undefined
              }
            />
          )}
          {reactorsTarget && reactorsMessage && state.channelId && (
            <LazyBoundary resetKey={reactorsMessage.id}>
              <ReactorsPanel
                key={reactorsMessage.id}
                channelId={state.channelId}
                message={reactorsMessage}
                target={reactorsTarget}
                onClose={closeReactors}
              />
            </LazyBoundary>
          )}
          {forwardTarget && forwardMessage && !forwardMessage.deletedAt && (
            <LazyBoundary resetKey={forwardMessage.id}>
              <ForwardPicker
                key={forwardMessage.id}
                message={forwardMessage}
                target={forwardTarget}
                onClose={closeForward}
                onForward={(destination, messageId, key, text) => {
                  if (!clientRef.current) return Promise.reject(new Error("Not connected to chat."));
                  return clientRef.current.forward(destination, messageId, key, text);
                }}
                onSent={(count) => {
                  setActionStatus(`Forwarded to ${count} ${count === 1 ? "destination" : "destinations"}.`);
                  setForwardTarget(undefined);
                }}
                onSchedule={
                  signedIn
                    ? async (destination, messageId, key, text, at, timeZone) => {
                        if (!clientRef.current) throw new Error("Not connected to chat.");
                        receiveScheduled(
                          await clientRef.current.schedule({
                            clientMessageId: key,
                            channelId: destination,
                            text,
                            attachments: [],
                            forward: { sourceChannelId: forwardMessage.channelId, sourceMessageId: messageId },
                            sendAt: at,
                            timeZone,
                          }),
                        );
                      }
                    : undefined
                }
                onScheduled={(at, timeZone) => {
                  setActionStatus(`Scheduled for ${scheduleWhenInSentence(at, deviceTimeZone() ?? timeZone)}.`);
                  haptics.tap();
                  setForwardTarget(undefined);
                }}
              />
            </LazyBoundary>
          )}
          {conversationTarget && conversationMessage && (
            <LazyBoundary resetKey={conversationMessage.id}>
              <ForwardConversation
                key={conversationMessage.id}
                message={conversationMessage}
                target={conversationTarget}
                onClose={closeConversation}
              />
            </LazyBoundary>
          )}
          <p className="chat-typing" role="status" aria-atomic="true" data-visible={!!typingLabel}>
            {typingLabel && (
              <span className="chat-typing-content">
                {typing.emojis.length ? (
                  // A personal typing status: their emoji stand in for the dots.
                  <span className="chat-typing-emojis" aria-hidden="true">
                    {typing.emojis.map((emoji, index) => (
                      <ReactionEmoji key={index} emoji={emoji} size={14} />
                    ))}
                  </span>
                ) : (
                  <span className="chat-typing-dots" aria-hidden="true">
                    <i />
                    <i />
                    <i />
                  </span>
                )}
                <span>{typingLabel}</span>
              </span>
            )}
          </p>
          {readOnly ? (
            <div className="chat-composer channel-preview" ref={setComposerFrame}>
              {composerNotice}
            </div>
          ) : !canSend ? (
            <div className="chat-composer chat-composer-denied" ref={setComposerFrame}>
              <p role="status">{sendDenied}</p>
            </div>
          ) : (
            <div className="chat-composer" ref={setComposerFrame}>
              {composerBanner}
              {state.pendingSend?.threadRootId &&
                state.sendError &&
                state.thread?.rootId !== state.pendingSend.threadRootId && (
                  <p className="chat-inline-error" role="alert">
                    {state.sendRejected ? "A thread reply wasn’t sent." : "A thread reply may not have sent."}{" "}
                    <button type="button" onClick={() => openThread(state.pendingSend!.threadRootId!)}>
                      Review reply
                    </button>
                  </p>
                )}
              {signedIn && <ScheduledBarSlot channelId={channelId} />}
              {state.sessionError && (
                <p className="chat-inline-error" role="alert">
                  {state.sessionError}{" "}
                  <button type="button" onClick={() => clientRef.current?.retrySession()}>
                    Reconnect
                  </button>
                </p>
              )}
              <Composer
                ref={composerRef}
                channelName={channelName}
                draftKey={draftKey}
                replyDraft={channelReplyDraft}
                onCancelReply={replyTargets.channel ? composerCallbacks.onCancelReply : undefined}
                direct={direct}
                disabled={state.phase !== "ready"}
                identityReady={identityReady}
                sending={sending}
                sendRejected={!!state.sendRejected}
                pendingSend={state.pendingSend}
                authorId={state.author?.id}
                mentionMembers={mentionMembers}
                onSend={composerCallbacks.onSend}
                linkPreviews={signedIn}
                onSendGif={signedIn && canSend && access.attach ? composerCallbacks.onSendGif : undefined}
                onSchedule={signedIn && canSend ? composerCallbacks.onSchedule : undefined}
                channelId={channelId}
                onTyping={setTyping}
                onResize={keepLatestInView}
                onPreviewChange={composerCallbacks.onPreviewChange}
                onDraftPresence={setHasDraft}
                onEditLast={composerCallbacks.onEditLast}
                edit={channelEdit}
                attachments={channelAttachments}
              />
            </div>
          )}
        </section>
        {state.thread && (
          <LazyBoundary resetKey={state.thread.rootId}>
            <ThreadPanelView
              accountId={accountId}
              state={state}
              onEditLast={threadCallbacks.onEditLast}
              edit={threadEdit}
              client={clientRef.current}
              channelName={channelName}
              direct={direct}
              readOnly={!canSend}
              readOnlyNotice={readOnly ? undefined : sendDenied}
              readActive={readActive}
              mentionPeople={mentionPeople}
              specialMentions={!direct}
              replyTo={replyTargets[state.thread.rootId]}
              onSend={threadCallbacks.onSend}
              linkPreviews={signedIn}
              onSendGif={signedIn && canSend && access.attach ? threadCallbacks.onSendGif : undefined}
              attachments={threadAttachments}
              onReplyChange={threadCallbacks.onReplyChange}
              blockedIds={blockedIds}
              renderMessage={renderMessage}
              arrivals={arrivals.current}
              onClose={closeThread}
            />
          </LazyBoundary>
        )}
        {state.phase === "ready" && !readOnly && deleteMessage && !deleteMessage.deletedAt && clientRef.current && (
          <LazyBoundary resetKey={deleteMessage.id}>
            <DeleteMessage
              key={deleteMessage.id}
              message={deleteMessage}
              onDelete={() => clientRef.current!.deleteMessage(deleteMessage.id)}
              onClose={() => setDeleteTarget(undefined)}
            />
          </LazyBoundary>
        )}
        {state.phase === "ready" && historyMessage && !historyMessage.deletedAt && (
          <LazyBoundary resetKey={`${historyMessage.id}:${historyMessage.revision ?? 1}`}>
            <MessageHistory
              key={`${historyMessage.id}:${historyMessage.revision ?? 1}`}
              message={historyMessage}
              onClose={() => setHistoryTarget(undefined)}
            />
          </LazyBoundary>
        )}
        {!pinsOpen && viewer}
      </div>
    </SendPendingContext>
  );
}

export default memo(Chat);
