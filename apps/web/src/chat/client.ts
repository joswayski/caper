import { CHAT_SESSION_KEY } from "../account/client.ts";
import { customOf } from "./custom-emoji.ts";
import { unreadChanged } from "../account/app-badge";
import { getProfiles, withAuthorProfile, withMessageAuthors, type Profiles } from "../account/profiles.ts";
import { ChatConnection } from "./connection.ts";
import { cancelUpload, type AttachmentUpload } from "./uploads.ts";
import type { ChatGif } from "./klipy.ts";
import { directMessageErrors } from "../spaces/direct-errors.ts";
import { appGateway } from "../gateway/client.ts";
import { ChatTimeline, type ChatTimelineEvent } from "./timeline.ts";
import { withEmbeds, type ChatEmbed } from "./embeds.ts";
import { scheduledMessage, type ScheduledMessage } from "./scheduled.ts";
import {
  attachmentsOf,
  isChannelMessage,
  isChatMessage,
  isChatPinEvent,
  isChatReactionEvent,
  sequence,
  type ChatAttachment,
  type ChatAttachmentProgressEvent,
  type ChatAuthor,
  type ChatHistory,
  type ChatMessage,
  type ChatReplyReference,
  type ChatSession,
  type ChatThreadHistory,
  type ChatTypingEvent,
  type GeneralChatHistory,
  type MessageVersion,
} from "./types.ts";

const SESSION_KEY = CHAT_SESSION_KEY;

export interface PendingChatMessage {
  clientMessageId: string;
  text: string;
  /** Uploaded files; URLs may be local object URLs until the server confirms. */
  attachments?: ChatAttachment[];
  /** A KLIPY GIF or sticker, sent on its own. */
  gif?: ChatGif;
  author?: ChatAuthor;
  createdAt: string;
  threadRootId?: string;
  broadcast?: boolean;
  replyTo?: ChatReplyReference;
  /** The author removed the link previews before sending. */
  suppressEmbeds?: boolean;
  /** The composer's loaded preview card, shown until the server's cards arrive. */
  embeds?: ChatEmbed[];
}

export interface ThreadViewState {
  rootId: string;
  loading: boolean;
  loadingOlder: boolean;
  hasMore: boolean;
  hasNewer?: boolean;
  loadingNewer?: boolean;
  after?: string;
  windowStart?: string;
  windowEnd?: string;
  focusMessageId?: string;
  before?: string;
  error?: string;
  /** The page `error` belongs to, so Retry repeats it; undefined reloads the thread. */
  failedPage?: "older" | "newer";
}

export interface ChatViewState {
  phase: "loading" | "ready" | "error";
  online: boolean;
  spaceName: string;
  channelId?: string;
  channelName: string;
  messages: ChatMessage[];
  pinnedMessages: ChatMessage[];
  channelMessages?: ChatMessage[];
  typingAuthors: ChatAuthor[];
  hasMore: boolean;
  hasNewer?: boolean;
  loadingNewer?: boolean;
  newerError?: string;
  loadingOlder: boolean;
  olderError?: string;
  author?: ChatAuthor;
  sessionError?: string;
  sendError?: string;
  sendRejected?: boolean;
  sendUploadFailed?: boolean;
  pendingSend?: PendingChatMessage;
  /** Latest `attachment.progress` percent per still-processing attachment id. */
  attachmentProgress: Record<string, number>;
  error?: string;
  thread?: ThreadViewState;
  /** Personalized state stays outside shared/cached message payloads. */
  unreadThreads?: Record<string, string>;
}

const initialState: ChatViewState = {
  phase: "loading",
  online: false,
  spaceName: "Caper",
  channelName: "general",
  messages: [],
  pinnedMessages: [],
  typingAuthors: [],
  hasMore: false,
  loadingOlder: false,
  attachmentProgress: {},
};

/** Ids of attachments the server is still processing. */
/** The same list when `map` keeps every item, so unchanged timelines keep their identity without allocating. */
function sameOrMapped<T>(items: T[], map: (item: T) => T) {
  let mapped: T[] | undefined;
  for (let i = 0; i < items.length; i++) {
    const item = items[i];
    const next = map(item);
    if (mapped) {
      mapped[i] = next;
    } else if (next !== item) {
      mapped = items.slice();
      mapped[i] = next;
    }
  }
  return mapped ?? items;
}

function processingIds(messages: ChatMessage[]) {
  const ids = new Set<string>();
  for (const message of messages)
    for (const attachment of attachmentsOf(message)) if (attachment.status === "processing") ids.add(attachment.id);
  return ids;
}

const projectedMessages = new WeakMap<
  ChatMessage,
  { profiles: Profiles; selfId?: string; selfName?: string; projected: ChatMessage }
>();

/** Authors with their live profile updates (`refreshProfiles` keeps them current). */
function withLatestAuthors(messages: ChatMessage[]) {
  const profiles = getProfiles();
  if (!profiles.size) return messages;
  const author = (value: ChatAuthor) => withAuthorProfile(value, profiles.get(value.id));
  return sameOrMapped(messages, (message) => {
    const cached = projectedMessages.get(message);
    if (cached && cached.profiles === profiles && cached.selfId === undefined && cached.selfName === undefined)
      return cached.projected;
    const projected = withMessageAuthors(message, author);
    projectedMessages.set(message, { profiles, selfId: undefined, selfName: undefined, projected });
    return projected;
  });
}

export function initialChatView(history?: GeneralChatHistory, error?: string, author?: ChatAuthor): ChatViewState {
  if (error) return { ...initialState, ...(author ? { author } : {}), phase: "error", error };
  return history
    ? {
        ...initialState,
        ...(author ? { author } : {}),
        phase: "ready",
        spaceName: history.space.name,
        channelId: history.channel.id,
        channelName: history.channel.name,
        messages: withLatestAuthors(history.messages),
        pinnedMessages: withLatestAuthors(history.pinnedMessages ?? []),
        hasMore: history.hasMore,
        hasNewer: history.hasNewer,
      }
    : author
      ? { ...initialState, author }
      : initialState;
}

const knownChatErrors: Record<string, string> = {
  "missing permission": "You don’t have permission to do that.",
  unauthorized: "You’re signed out. Sign in again to continue.",
};

/** Readable text for network, timeout, or API failures in chat flows. */
export function chatErrorMessage(error: unknown, fallback: string) {
  const name = typeof error === "object" && error ? (error as { name?: unknown }).name : undefined;
  if (name === "TimeoutError" || name === "AbortError") return "That took too long. Try again.";
  if (error instanceof TypeError) return "Couldn’t reach Caper. Check your connection.";
  if (!(error instanceof Error) || !error.message.trim()) return fallback;
  return knownChatErrors[error.message] ?? error.message;
}

export function apiError(response: Response, fallback: string) {
  return response
    .json()
    .catch(() => undefined)
    .then((body: { error?: unknown; code?: unknown } | undefined) =>
      Object.assign(
        new Error(
          typeof body?.code === "string" && directMessageErrors[body.code]
            ? directMessageErrors[body.code]
            : typeof body?.error === "string"
              ? (knownChatErrors[body.error] ?? body.error)
              : fallback,
        ),
        { code: typeof body?.code === "string" ? body.code : undefined, status: response.status },
      ),
    );
}

function validHistory(value: unknown, general: true): value is GeneralChatHistory;
function validHistory(value: unknown, general: false): value is ChatHistory;
function validHistory(value: unknown, general: boolean): value is ChatHistory | GeneralChatHistory {
  if (!value || typeof value !== "object") return false;
  const history = value as Partial<GeneralChatHistory>;
  try {
    if (typeof history.cursor !== "string") return false;
    sequence(history.cursor);
  } catch {
    return false;
  }
  return (
    Array.isArray(history.messages) &&
    history.messages.every(isChatMessage) &&
    (history.pinnedMessages === undefined ||
      (Array.isArray(history.pinnedMessages) &&
        history.pinnedMessages.length <= 100 &&
        history.pinnedMessages.every(isChatMessage))) &&
    typeof history.hasMore === "boolean" &&
    (history.hasNewer === undefined || typeof history.hasNewer === "boolean") &&
    (!general ||
      (!!history.space &&
        typeof history.space.id === "string" &&
        typeof history.space.name === "string" &&
        !!history.channel &&
        typeof history.channel.id === "string" &&
        typeof history.channel.name === "string"))
  );
}

export class ChatHistoryError extends Error {
  readonly status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

export async function loadChatHistory(
  channelId?: string,
  signal?: AbortSignal,
  around?: string,
): Promise<GeneralChatHistory> {
  const path = channelId
    ? `/api/chat/channels/${encodeURIComponent(channelId)}/messages${around ? `?around=${encodeURIComponent(around)}` : ""}`
    : "/api/chat/general";
  const response = await fetch(path, {
    cache: "no-store",
    signal: AbortSignal.any([...(signal ? [signal] : []), AbortSignal.timeout(10_000)]),
  });
  if (!response.ok)
    throw new ChatHistoryError(response.status, (await apiError(response, "Messages are unavailable.")).message);
  const history: unknown = await response.json();
  if (!validHistory(history, true)) throw new Error("Couldn’t load messages. Try again.");
  if (channelId && history.channel.id !== channelId) throw new Error("Couldn’t load messages. Try again.");
  if (history.messages.some((message) => message.channelId !== history.channel.id))
    throw new Error("Couldn’t load messages. Try again.");
  if (history.pinnedMessages?.some((message) => message.channelId !== history.channel.id))
    throw new Error("Couldn’t load messages. Try again.");
  if (around && !history.messages.some((message) => message.id === around))
    throw new Error("Couldn’t load messages. Try again.");
  return history;
}

export type ThreadSubscriptionState = "following" | "muted" | "default";
export type ThreadSubscriptionInfo = { state: ThreadSubscriptionState; participating: boolean };

const MAX_CACHED_THREAD_SUBSCRIPTIONS = 64;
const threadSubscriptionCache = new Map<string, ThreadSubscriptionInfo>();
const threadSubscriptionRequests = new Map<string, Promise<ThreadSubscriptionInfo>>();

function threadSubscriptionKey(channelId: string, rootId: string) {
  return `${channelId}:${rootId}`;
}

function cacheThreadSubscription(channelId: string, rootId: string, value: ThreadSubscriptionInfo) {
  const key = threadSubscriptionKey(channelId, rootId);
  threadSubscriptionCache.delete(key);
  threadSubscriptionCache.set(key, value);
  if (threadSubscriptionCache.size > MAX_CACHED_THREAD_SUBSCRIPTIONS) {
    const oldest = threadSubscriptionCache.keys().next().value;
    if (oldest !== undefined) threadSubscriptionCache.delete(oldest);
  }
}

export function cachedThreadSubscription(channelId?: string, rootId?: string): ThreadSubscriptionInfo | undefined {
  if (!channelId || !rootId) return undefined;
  return threadSubscriptionCache.get(threadSubscriptionKey(channelId, rootId));
}

export function prefetchThreadSubscription(channelId: string, rootId: string): Promise<ThreadSubscriptionInfo | void> {
  const key = threadSubscriptionKey(channelId, rootId);
  const cached = threadSubscriptionCache.get(key);
  if (cached) return Promise.resolve(cached);
  const pending = threadSubscriptionRequests.get(key);
  if (pending) return pending.catch(() => undefined);
  return getThreadSubscription(channelId, rootId).catch(() => undefined);
}

export async function getThreadSubscription(
  channelId: string,
  rootId: string,
  signal?: AbortSignal,
): Promise<ThreadSubscriptionInfo> {
  const key = threadSubscriptionKey(channelId, rootId);
  let pending = threadSubscriptionRequests.get(key);
  if (!pending) {
    pending = (async () => {
      const response = await fetch(
        `/api/chat/channels/${encodeURIComponent(channelId)}/messages/${encodeURIComponent(rootId)}/thread/subscription`,
        {
          cache: "no-store",
          signal: AbortSignal.timeout(10_000),
        },
      );
      if (!response.ok) throw await apiError(response, "Couldn’t load thread notification state.");
      const value = (await response.json()) as ThreadSubscriptionInfo;
      cacheThreadSubscription(channelId, rootId, value);
      return value;
    })();
    const tracked = pending;
    threadSubscriptionRequests.set(key, tracked);
    void tracked.finally(() => {
      if (threadSubscriptionRequests.get(key) === tracked) threadSubscriptionRequests.delete(key);
    });
  }
  if (!signal) return pending;
  if (signal.aborted) throw signal.reason ?? new DOMException("Aborted", "AbortError");
  return new Promise<ThreadSubscriptionInfo>((resolve, reject) => {
    const onAbort = () => reject(signal.reason ?? new DOMException("Aborted", "AbortError"));
    signal.addEventListener("abort", onAbort, { once: true });
    pending.then(
      (value) => {
        signal.removeEventListener("abort", onAbort);
        resolve(value);
      },
      (error) => {
        signal.removeEventListener("abort", onAbort);
        reject(error);
      },
    );
  });
}

export async function setThreadSubscription(
  channelId: string,
  rootId: string,
  state: ThreadSubscriptionState,
): Promise<ThreadSubscriptionInfo> {
  const response = await fetch(
    `/api/chat/channels/${encodeURIComponent(channelId)}/messages/${encodeURIComponent(rootId)}/thread/subscription`,
    {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ state }),
      signal: AbortSignal.timeout(10_000),
    },
  );
  if (!response.ok) throw await apiError(response, "Couldn’t update thread notifications.");
  const value = (await response.json()) as ThreadSubscriptionInfo;
  cacheThreadSubscription(channelId, rootId, value);
  return value;
}

export async function loadMessageVersions(
  channelId: string,
  messageId: string,
  before?: number,
  signal?: AbortSignal,
): Promise<{ versions: MessageVersion[]; hasMore: boolean }> {
  const response = await fetch(
    `/api/chat/channels/${encodeURIComponent(channelId)}/messages/${encodeURIComponent(messageId)}/versions${before ? `?before=${before}` : ""}`,
    {
      cache: "no-store",
      signal: AbortSignal.any([...(signal ? [signal] : []), AbortSignal.timeout(10_000)]),
    },
  );
  if (!response.ok) throw await apiError(response, "Message history could not be loaded.");
  const page = (await response.json()) as {
    messageId?: string;
    versions?: MessageVersion[];
    hasMore?: boolean;
  };
  if (
    page.messageId !== messageId ||
    typeof page.hasMore !== "boolean" ||
    !Array.isArray(page.versions) ||
    page.versions.length > 50 ||
    !page.versions.every(
      (version, index, all) =>
        version &&
        Number.isSafeInteger(version.revision) &&
        version.revision >= 1 &&
        (!before || version.revision < before) &&
        (!index || version.revision < all[index - 1].revision) &&
        typeof version.createdAt === "string" &&
        version.content?.version === 1 &&
        version.content.type === "text" &&
        typeof version.content.text === "string",
    )
  )
    throw new Error("Couldn’t load messages. Try again.");
  return { versions: page.versions, hasMore: page.hasMore };
}

function storedSession(): ChatSession | undefined {
  try {
    const value = JSON.parse(localStorage.getItem(SESSION_KEY) ?? "null") as Partial<ChatSession> | null;
    if (
      value &&
      typeof value.token === "string" &&
      value.token &&
      value.author &&
      typeof value.author.id === "string" &&
      typeof value.author.name === "string" &&
      typeof value.author.isGuest === "boolean"
    )
      return value as ChatSession;
  } catch {
    /* Storage is optional. */
  }
  return undefined;
}

async function mintSession(name: string, signal: AbortSignal): Promise<ChatSession> {
  const response = await fetch("/api/chat/session", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ name }),
    signal,
  });
  if (!response.ok) throw await apiError(response, "Couldn’t connect to chat.");
  const session = (await response.json()) as Partial<ChatSession>;
  if (
    typeof session.token !== "string" ||
    !session.token ||
    !session.author ||
    typeof session.author.id !== "string" ||
    typeof session.author.name !== "string" ||
    typeof session.author.isGuest !== "boolean"
  )
    throw new Error("Couldn’t connect to chat. Try again.");
  return session as ChatSession;
}

// A signed-in capability is bound to the account session, not a conversation:
// mint one per account for this page and share it across channel switches,
// like the native clients. Logout reloads the page, which drops it.
// A rename mints a fresh one, so its author name stays current.
let accountSession:
  | {
      accountId: string;
      name: string;
      session: Promise<ChatSession>;
      resolved?: ChatSession;
      token?: string;
    }
  | undefined;

/** The already-minted capability for this account in this tab, so switched conversations start interactive without a disabled flash. */
export function rememberedAccountSession(accountId?: string, name?: string): ChatSession | undefined {
  if (typeof window === "undefined" || !accountId || !name) return undefined;
  return accountSession?.accountId === accountId && accountSession.name === name ? accountSession.resolved : undefined;
}

export function sharedAccountSession(accountId: string, name: string): Promise<ChatSession> {
  if (accountSession?.accountId === accountId && accountSession.name === name) return accountSession.session;
  const entry: NonNullable<typeof accountSession> = {
    accountId,
    name,
    // Not tied to one client's lifetime: another conversation may be waiting.
    session: mintSession(name, AbortSignal.timeout(10_000)).then((minted) => {
      if (minted.author.id !== accountId || minted.author.isGuest)
        throw new Error("Couldn’t connect to chat. Try again.");
      entry.token = minted.token;
      entry.resolved = minted;
      return minted;
    }),
  };
  accountSession = entry;
  void entry.session.catch(() => {
    if (accountSession === entry) accountSession = undefined;
  });
  return entry.session;
}

/** The server refused this capability; the next conversation mints a new one. */
export function forgetAccountSession(token: string) {
  if (accountSession?.token === token) accountSession = undefined;
}

/** For tests: each starts with no shared capability. */
export function resetChatSessionsForTests() {
  accountSession = undefined;
}

export class ChatClient {
  private state = initialState;
  private readonly timeline = new ChatTimeline();
  private connection?: ChatConnection;
  private readonly controller = new AbortController();
  private generation = 0;
  private sessionGeneration = 0;
  private loadingHistory = false;
  private resyncTimer?: ReturnType<typeof setTimeout>;
  private resyncFailures = 0;
  private name = "Guest";
  private accountId?: string;
  private session?: ChatSession;
  private sending = false;
  private pendingUploads: AttachmentUpload[] = [];
  private uploadsNeedRefresh = false;
  private confirmSend?: (message: ChatMessage) => void;
  private typingActive = false;
  private typingSent = false;
  private typingSentAt = 0;
  private typingRequest?: Promise<void>;
  private typingIdleTimer?: ReturnType<typeof setTimeout>;
  private typingExpiryTimer?: ReturnType<typeof setTimeout>;
  private readonly typers = new Map<
    string,
    { author: ChatAuthor; typing: boolean; revision: bigint; expires: number }
  >();
  private readonly changed: (state: ChatViewState) => void;
  private readonly channelId?: string;
  private spaceId?: string;
  private channel?: GeneralChatHistory["channel"];
  private readonly reactionIntents = new Map<
    string,
    Map<string, { active: boolean; authorId: string; generation: number }>
  >();
  private readonly reactionRequests = new Map<string, Promise<void>>();
  private readonly pinIntents = new Map<string, { pin: ChatMessage["pin"]; message?: ChatMessage }>();
  private readonly editIntents = new Map<string, { text: string; expectedRevision: number }>();
  private readonly deleteIntents = new Set<string>();
  private historyAnchorGeneration = 0;
  private contextWindow?: { start: bigint; end?: bigint };
  private readonly threadPages = new Map<string, ThreadViewState>();
  private readonly threadRequests = new Map<string, { promise: Promise<void>; controller: AbortController }>();
  private threadUnreadRequest?: Promise<void>;
  private threadUnreadDirty = false;
  private threadUnreadRevision = 0;
  private threadUnreadTimer?: ReturnType<typeof setTimeout>;
  private readonly threadReadsPending = new Set<string>();
  /** Threads marked unread this visit: they stay unread until the thread is left. */
  private readonly threadReadsPaused = new Set<string>();
  // Fetching a thread's older rows must not insert them into the channel page
  // or move the channel's exclusive pagination boundary past a history gap.
  private readonly threadOnlyRows = new Set<string>();

  constructor(
    changed: (state: ChatViewState) => void,
    channelId?: string,
    options: { initialSession?: ChatSession } = {},
  ) {
    this.changed = changed;
    this.channelId = channelId;
    if (options.initialSession) {
      this.session = options.initialSession;
      this.state = { ...initialState, author: options.initialSession.author };
    }
  }

  start(history?: GeneralChatHistory, error?: string) {
    if (error) this.update({ phase: "error", error });
    else void this.loadInitial(history);
  }

  /** The committed replay cursor, without building a whole history snapshot. */
  readCursor(): string | undefined {
    if (this.state.phase !== "ready" || this.spaceId === undefined || !this.channel) return;
    return this.timeline.cursor;
  }

  snapshotHistory(): GeneralChatHistory | undefined {
    if (this.state.phase !== "ready" || this.spaceId === undefined || !this.channel) return;
    const pinnedMessages = this.timeline.pinnedMessages;
    const visible = new Set(this.state.channelMessages?.map((message) => message.id));
    const all = this.timeline.messages.filter((message) => visible.has(message.id));
    const MAX_SNAPSHOT_MESSAGES = 100;
    const trimmed = all.length > MAX_SNAPSHOT_MESSAGES;
    const messages = trimmed ? all.slice(-MAX_SNAPSHOT_MESSAGES) : all;
    return {
      space: { id: this.spaceId, name: this.state.spaceName },
      channel: this.channel,
      messages,
      cursor: this.timeline.cursor,
      hasMore: this.state.hasMore || trimmed,
      ...(this.state.hasNewer ? { hasNewer: true } : {}),
      ...(pinnedMessages.length ? { pinnedMessages } : {}),
    };
  }

  identify(name: string, signedIn = false, accountId?: string) {
    this.name = name;
    const nextAccountId = signedIn ? accountId : undefined;
    if (this.accountId !== nextAccountId) {
      ++this.threadUnreadRevision;
      if (this.state.unreadThreads && Object.keys(this.state.unreadThreads).length) this.update({ unreadThreads: {} });
    }
    this.accountId = nextAccountId;
    this.scheduleThreadUnread();
    if (signedIn && accountId) {
      const remembered = rememberedAccountSession(accountId, name);
      if (remembered) {
        this.session = remembered;
        if (
          this.state.author?.id !== remembered.author.id ||
          this.state.author?.name !== remembered.author.name ||
          this.state.sessionError !== undefined
        )
          this.update({ author: remembered.author, sessionError: undefined });
        return;
      }
      if (this.state.author?.id === accountId && this.state.author.name !== name)
        this.update({ author: { ...this.state.author, name } });
    }
    const saved = storedSession();
    // Guest identity may persist. Account names are not unique: mint a fresh
    // capability from the current account cookie rather than matching by name.
    if (saved?.author.isGuest && !signedIn) {
      this.session = saved;
      this.update({ author: saved.author });
    } else void this.createSession();
  }

  get pendingSend() {
    return this.state.pendingSend;
  }

  get pendingSendFailed() {
    return Boolean(this.state.pendingSend && this.state.sendError);
  }

  stop() {
    this.generation++;
    this.controller.abort();
    for (const request of this.threadRequests.values()) request.controller.abort();
    this.threadRequests.clear();
    this.releaseUploads();
    clearTimeout(this.typingIdleTimer);
    clearTimeout(this.typingExpiryTimer);
    clearTimeout(this.threadUnreadTimer);
    clearTimeout(this.resyncTimer);
    this.clearOnlineResync?.();
    this.connection?.stop();
  }

  private clearOnlineResync?: () => void;

  private maybeRecoverSession(response: Response, session: ChatSession) {
    if (response.status !== 401 || this.controller.signal.aborted) return;
    try {
      localStorage.removeItem(SESSION_KEY);
    } catch {
      /* Storage is optional. */
    }
    this.replaceSession(session);
  }

  setTyping(active: boolean) {
    if (this.controller.signal.aborted) return;
    clearTimeout(this.typingIdleTimer);
    this.typingActive = active;
    if (active) this.typingIdleTimer = setTimeout(() => this.setTyping(false), 500);
    this.flushTyping();
  }

  private flushTyping() {
    const channel = this.state.channelId;
    const session = this.session;
    if (this.typingRequest || !channel || !session || this.controller.signal.aborted) return;
    const active = this.typingActive;
    if (!active && !this.typingSent) return;
    // Others show typing for 6s after each start, so re-announcing every 2s
    // keeps it up; stopping still goes out 500ms after the last keystroke.
    if (active && this.typingSent && Date.now() - this.typingSentAt < 2_000) return;
    this.typingSent = active;
    this.typingSentAt = Date.now();
    // Serialize start/stop so a delayed start request cannot overtake its stop.
    // Presence is best-effort: failure must never block or fail a real message.
    this.typingRequest = appGateway()
      .command({
        method: "typing",
        channelId: channel,
        chatToken: session.token,
        body: { typing: active },
        timeoutMs: 2_000,
        signal: this.controller.signal,
      })
      .then(
        () => undefined,
        () => undefined,
      )
      .finally(() => {
        this.typingRequest = undefined;
        if (this.typingActive !== active) this.flushTyping();
      });
  }

  private receiveTyping(event: ChatTypingEvent) {
    if (event.author.id === this.state.author?.id) return;
    const previous = this.typers.get(event.author.id);
    const revision = sequence(event.revision);
    if (previous && revision <= previous.revision) return;
    if (!previous && this.typers.size >= 64) return;
    // Retain stop tombstones briefly to reject delayed/duplicate handoff frames.
    this.typers.set(event.author.id, {
      author: event.author,
      typing: event.typing,
      revision,
      expires: Date.now() + 6_000,
    });
    this.refreshTypers();
  }

  private refreshTypers() {
    clearTimeout(this.typingExpiryTimer);
    const now = Date.now();
    for (const [id, entry] of this.typers) if (entry.expires <= now) this.typers.delete(id);
    const entries = [...this.typers.values()];
    const typingAuthors = entries
      .filter((entry) => entry.typing && entry.author.id !== this.state.author?.id)
      .map((entry) => entry.author);
    // Typers refresh every 2s; re-render only when who is shown changes.
    const shown = this.state.typingAuthors;
    if (
      typingAuthors.length !== shown.length ||
      typingAuthors.some(
        (author, index) =>
          author.id !== shown[index].id ||
          author.name !== shown[index].name ||
          author.avatarId !== shown[index].avatarId ||
          author.avatarAsset !== shown[index].avatarAsset,
      )
    )
      this.update({ typingAuthors });
    if (entries.length)
      this.typingExpiryTimer = setTimeout(
        () => this.refreshTypers(),
        Math.min(...entries.map((entry) => entry.expires)) - now,
      );
  }

  /** Re-applies live profile updates to the authors of retained messages. */
  refreshProfiles() {
    if (this.state.phase === "ready" && !this.controller.signal.aborted)
      this.update({ messages: this.timeline.messages });
  }

  retryLoad() {
    void this.loadInitial();
  }

  retrySession() {
    void this.createSession();
  }

  private scheduleThreadUnread() {
    if (!this.accountId || this.threadUnreadTimer || this.controller.signal.aborted) return;
    this.threadUnreadTimer = setTimeout(() => {
      this.threadUnreadTimer = undefined;
      void this.refreshUnreadThreads();
    }, 300);
  }

  /** Coalesced live updates plus the foreground poll repair cross-device reads. */
  refreshUnreadThreads(): Promise<void> {
    if (this.threadUnreadTimer !== undefined) {
      clearTimeout(this.threadUnreadTimer);
      this.threadUnreadTimer = undefined;
    }
    if (!this.accountId || !this.state.channelId || this.controller.signal.aborted) return Promise.resolve();
    this.threadUnreadDirty = true;
    if (this.threadUnreadRequest) return this.threadUnreadRequest;
    this.threadUnreadRequest = (async () => {
      while (this.threadUnreadDirty && !this.controller.signal.aborted) {
        this.threadUnreadDirty = false;
        const channel = this.state.channelId,
          account = this.accountId;
        const generation = this.generation,
          revision = this.threadUnreadRevision;
        if (!channel || !account) return;
        try {
          const response = await fetch(`/api/chat/channels/${encodeURIComponent(channel)}/threads/unread`, {
            cache: "no-store",
            signal: AbortSignal.any([this.controller.signal, AbortSignal.timeout(10_000)]),
          });
          if (!response.ok) return;
          const body: unknown = await response.json();
          const rows = (body as { threads?: unknown })?.threads;
          if (!Array.isArray(rows)) return;
          const unreadThreads: Record<string, string> = {};
          for (const row of rows) {
            if (!row || typeof row.rootId !== "string" || !row.rootId || typeof row.seq !== "string") return;
            sequence(row.seq);
            unreadThreads[row.rootId] = row.seq;
          }
          if (
            !this.controller.signal.aborted &&
            generation === this.generation &&
            revision === this.threadUnreadRevision &&
            account === this.accountId &&
            channel === this.state.channelId
          ) {
            const current = this.state.unreadThreads ?? {};
            const nextKeys = Object.keys(unreadThreads);
            const same =
              nextKeys.length === Object.keys(current).length &&
              nextKeys.every((key) => current[key] === unreadThreads[key]);
            if (!same) this.update({ unreadThreads });
          }
        } catch {
          // An outage is not a read. Keep the badge and retry on the next refresh.
        }
      }
    })().finally(() => {
      this.threadUnreadRequest = undefined;
    });
    return this.threadUnreadRequest;
  }

  /** The rendered thread supplies the last visible reply, never a channel/history cursor. */
  async markThreadRead(rootId: string, seq: string) {
    const channel = this.state.channelId,
      account = this.accountId,
      generation = this.generation;
    const thread = this.state.thread;
    const unread = this.state.unreadThreads?.[rootId];
    if (
      !channel ||
      !account ||
      this.controller.signal.aborted ||
      thread?.rootId !== rootId ||
      thread.loading ||
      thread.error ||
      thread.hasNewer ||
      !unread ||
      sequence(seq) < sequence(unread)
    )
      return;
    if (!this.state.messages.some((message) => message.threadRootId === rootId && message.seq === seq)) return;
    const key = `${account}:${rootId}`;
    if (this.threadReadsPending.has(key) || this.threadReadsPaused.has(rootId)) return;
    this.threadReadsPending.add(key);
    try {
      const response = await fetch(
        `/api/chat/channels/${encodeURIComponent(channel)}/messages/${encodeURIComponent(rootId)}/thread/read`,
        {
          method: "PUT",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ seq }),
          signal: AbortSignal.any([this.controller.signal, AbortSignal.timeout(10_000)]),
        },
      );
      if (
        !response.ok ||
        this.controller.signal.aborted ||
        generation !== this.generation ||
        account !== this.accountId
      )
        return;
      ++this.threadUnreadRevision;
      const unreadThreads = { ...this.state.unreadThreads };
      if (unreadThreads[rootId] && sequence(unreadThreads[rootId]) <= sequence(seq)) delete unreadThreads[rootId];
      this.update({ unreadThreads });
      this.scheduleThreadUnread();
      unreadChanged();
    } catch {
      // The visibility check retries; only a confirmed acknowledgement clears it.
    } finally {
      this.threadReadsPending.delete(key);
    }
  }

  /** Mark unread: moves this thread's read position back to `seq` and keeps it there while the thread stays open. */
  async markThreadUnread(rootId: string, seq: string) {
    const channel = this.state.channelId;
    if (!channel) throw new Error("Not connected to chat.");
    this.threadReadsPaused.add(rootId);
    try {
      const response = await fetch(
        `/api/chat/channels/${encodeURIComponent(channel)}/messages/${encodeURIComponent(rootId)}/thread/read`,
        {
          method: "PUT",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ seq, markUnread: true }),
          signal: AbortSignal.any([this.controller.signal, AbortSignal.timeout(10_000)]),
        },
      );
      if (!response.ok) throw await apiError(response, "Couldn’t mark unread.");
    } catch (error) {
      this.threadReadsPaused.delete(rootId);
      throw error;
    }
    ++this.threadUnreadRevision;
    void this.refreshUnreadThreads();
    unreadChanged();
  }

  closeThread() {
    this.threadReadsPaused.clear();
    this.update({ thread: undefined });
  }

  private static readonly MAX_CACHED_THREADS = 24;

  private cacheThreadPage(rootId: string, page: ThreadViewState) {
    this.threadPages.delete(rootId);
    this.threadPages.set(rootId, page);
    if (this.threadPages.size > ChatClient.MAX_CACHED_THREADS) {
      const activeRootId = this.state.thread?.rootId;
      for (const key of this.threadPages.keys()) {
        if (key === activeRootId || key === rootId) continue;
        this.threadPages.delete(key);
        if (this.threadPages.size <= ChatClient.MAX_CACHED_THREADS) break;
      }
    }
  }

  private pendingThreadRequests(rootId: string) {
    const prefix = `${rootId}:`;
    const matches: Array<[string, { promise: Promise<void>; controller: AbortController }]> = [];
    for (const entry of this.threadRequests) if (entry[0].startsWith(prefix)) matches.push(entry);
    return matches;
  }

  async openThread(rootId: string, around?: string) {
    if (this.state.thread?.rootId !== rootId) this.threadReadsPaused.clear();
    if (around) {
      this.update({
        thread: { rootId, loading: true, loadingOlder: false, hasMore: false },
      });
      await this.retryThread(around);
      return;
    }
    if (this.state.thread?.rootId === rootId) {
      const pending = this.pendingThreadRequests(rootId);
      if (pending.length) await Promise.all(pending.map(([, request]) => request.promise));
      return;
    }
    const cached = this.threadPages.get(rootId);
    if (cached) this.cacheThreadPage(rootId, cached);
    this.update({
      thread: cached ?? {
        rootId,
        loading: true,
        loadingOlder: false,
        hasMore: false,
      },
    });
    if (!cached) await this.loadThreadPage(rootId);
  }

  async prefetchThread(rootId: string) {
    if (!this.threadPages.has(rootId)) await this.loadThreadPage(rootId);
  }

  async retryThread(around?: string) {
    const rootId = this.state.thread?.rootId;
    if (!rootId) return;
    for (const [key, request] of this.pendingThreadRequests(rootId)) {
      request.controller.abort();
      this.threadRequests.delete(key);
    }
    this.threadPages.delete(rootId);
    await this.loadThreadPage(rootId, false, around);
  }

  async loadOlderThread() {
    if (this.state.thread?.hasMore && !this.state.thread.loading && !this.state.thread.loadingOlder)
      await this.loadThreadPage(this.state.thread.rootId, true);
  }

  async loadNewerThread() {
    if (this.state.thread?.hasNewer && !this.state.thread.loading && !this.state.thread.loadingNewer)
      await this.loadThreadPage(this.state.thread.rootId, false, undefined, true);
  }

  private loadThreadPage(rootId: string, older = false, around?: string, newer = false): Promise<void> {
    const channelId = this.state.channelId;
    if (!channelId || this.controller.signal.aborted || this.loadingHistory) return Promise.resolve();
    const thread = this.threadPages.get(rootId) ?? {
      rootId,
      loading: false,
      loadingOlder: false,
      hasMore: false,
    };
    const requestKey = `${rootId}:${
      around
        ? `around:${around}`
        : newer
          ? `newer:${thread.after ?? ""}`
          : older
            ? `older:${thread.before ?? ""}`
            : "initial"
    }`;
    const pending = this.threadRequests.get(requestKey);
    if (pending) return pending.promise;
    const controller = new AbortController();
    const generation = this.generation;
    const current = () =>
      !controller.signal.aborted && !this.controller.signal.aborted && generation === this.generation;
    const visible = () => current() && this.state.thread?.rootId === rootId;
    if (visible())
      this.update({
        thread: {
          ...thread,
          error: undefined,
          failedPage: undefined,
          loading: !older && !newer,
          loadingOlder: older,
          loadingNewer: newer,
        },
      });
    const promise = (async () => {
      try {
        const query = around
          ? `?around=${encodeURIComponent(around)}`
          : newer && thread.after
            ? `?after=${thread.after}`
            : older && thread.before
              ? `?before=${thread.before}`
              : "";
        const response = await fetch(
          `/api/chat/channels/${encodeURIComponent(channelId)}/messages/${encodeURIComponent(rootId)}/thread${query}`,
          {
            cache: "no-store",
            signal: AbortSignal.any([controller.signal, this.controller.signal, AbortSignal.timeout(10_000)]),
          },
        );
        if (!response.ok) {
          const error = await apiError(response, "Thread could not be loaded.");
          if (visible() && [401, 403, 404].includes(response.status)) {
            this.closeThread();
            this.retryLoad();
            return;
          }
          throw error;
        }
        const page: unknown = await response.json();
        if (!current()) return;
        const history = page as ChatThreadHistory;
        if (
          !validHistory(page, false) ||
          !isChatMessage(history.root) ||
          history.root.id !== rootId ||
          history.root.channelId !== channelId ||
          history.root.threadRootId ||
          history.messages.some((message) => message.channelId !== channelId || message.threadRootId !== rootId) ||
          (around && !history.messages.some((message) => message.id === around))
        )
          throw new Error("Couldn’t load this thread. Try again.");
        // Merge instead of replacing: live replies/reactions may arrive during GET.
        const beforeMessages = this.timeline.messages;
        const loaded = new Set(beforeMessages.map((message) => message.id));
        const rows = [history.root, ...history.messages];
        for (const message of rows)
          if (isChannelMessage(message) && !loaded.has(message.id)) this.threadOnlyRows.add(message.id);
        this.timeline.prepend(rows);
        const pageState: ThreadViewState = {
          rootId,
          loading: false,
          loadingOlder: false,
          loadingNewer: false,
          hasMore: newer ? thread.hasMore : history.hasMore,
          hasNewer: older ? thread.hasNewer : history.hasNewer,
          before: newer ? thread.before : (history.messages[0]?.seq ?? (older ? thread.before : undefined)),
          after: older ? thread.after : (history.messages.at(-1)?.seq ?? (newer ? thread.after : undefined)),
          windowStart: newer
            ? thread.windowStart
            : (history.messages[0]?.seq ?? (older ? thread.windowStart : undefined)),
          windowEnd: older ? thread.windowEnd : history.hasNewer ? history.messages.at(-1)?.seq : undefined,
          focusMessageId: around ?? (older || newer ? thread.focusMessageId : undefined),
        };
        this.cacheThreadPage(rootId, pageState);
        const isVisible = visible();
        const nextMessages = this.timeline.messages;
        if (isVisible || nextMessages !== beforeMessages) {
          this.update({
            messages: nextMessages,
            ...(isVisible ? { thread: pageState } : {}),
          });
        }
      } catch (error) {
        if (visible())
          this.update({
            thread: {
              ...this.state.thread!,
              loading: false,
              loadingOlder: false,
              loadingNewer: false,
              error: chatErrorMessage(error, "Thread could not be loaded."),
              failedPage: older ? "older" : newer ? "newer" : undefined,
              // Retry reopens the same context rather than the latest replies.
              ...(around ? { focusMessageId: around } : {}),
            },
          });
      }
    })().finally(() => {
      if (this.threadRequests.get(requestKey)?.controller === controller) this.threadRequests.delete(requestKey);
    });
    this.threadRequests.set(requestKey, { promise, controller });
    return promise;
  }

  discardRejected(): string | undefined {
    if (this.sending || !this.state.sendRejected) return;
    const text = this.state.pendingSend?.text;
    // Only a definitive rejection permits abandoning the send's files.
    for (const attachment of this.state.pendingSend?.attachments ?? []) void cancelUpload(attachment.id);
    this.releaseUploads(true);
    this.update({
      pendingSend: undefined,
      sendError: undefined,
      sendRejected: undefined,
      sendUploadFailed: undefined,
    });
    return text;
  }

  /** Explicit user dismissal for a transiently failed send so the composer is never trapped. */
  dismissPending(): string | undefined {
    if (this.sending || !this.state.pendingSend || !this.state.sendError) return;
    const text = this.state.pendingSend.text;
    if (this.state.sendRejected || this.state.sendUploadFailed) {
      for (const attachment of this.state.pendingSend.attachments ?? []) void cancelUpload(attachment.id);
      this.releaseUploads(true);
    } else {
      this.releaseUploads(false);
    }
    this.update({
      pendingSend: undefined,
      sendError: undefined,
      sendRejected: undefined,
      sendUploadFailed: undefined,
    });
    return text;
  }

  private releaseUploads(cancel = false) {
    for (const upload of this.pendingUploads) upload.release(cancel);
    this.pendingUploads = [];
    this.uploadsNeedRefresh = false;
  }

  async loadOlder() {
    if (
      this.loadingHistory ||
      this.state.phase !== "ready" ||
      !this.state.channelId ||
      !this.state.hasMore ||
      this.state.loadingOlder ||
      !this.state.messages.length ||
      this.controller.signal.aborted
    )
      return;
    const generation = this.generation;
    const anchorGeneration = this.historyAnchorGeneration;
    const channelId = this.state.channelId;
    this.update({ loadingOlder: true, olderError: undefined });
    try {
      const before = this.state.channelMessages?.[0]?.seq;
      if (!before) {
        this.update({ loadingOlder: false });
        return;
      }
      const response = await fetch(
        `/api/chat/channels/${encodeURIComponent(channelId)}/messages?before=${encodeURIComponent(before)}`,
        {
          cache: "no-store",
          signal: AbortSignal.any([this.controller.signal, AbortSignal.timeout(10_000)]),
        },
      );
      if (!response.ok) throw await apiError(response, "Older messages could not be loaded.");
      const history: unknown = await response.json();
      if (!validHistory(history, false)) throw new Error("Couldn’t load messages. Try again.");
      if (generation !== this.generation || anchorGeneration !== this.historyAnchorGeneration) return;
      if (history.messages.some((message) => message.channelId !== channelId))
        throw new Error("Couldn’t load messages. Try again.");
      for (const message of history.messages) this.threadOnlyRows.delete(message.id);
      this.timeline.prepend(history.messages);
      if (this.contextWindow && history.messages[0]) this.contextWindow.start = sequence(history.messages[0].seq);
      this.update({
        messages: this.timeline.messages,
        hasMore: history.hasMore,
        loadingOlder: false,
      });
    } catch (error) {
      if (
        !this.controller.signal.aborted &&
        generation === this.generation &&
        anchorGeneration === this.historyAnchorGeneration
      )
        this.update({
          loadingOlder: false,
          olderError: chatErrorMessage(error, "Older messages could not be loaded."),
        });
    }
  }

  async loadMessageContext(message: Pick<ChatMessage, "id" | "channelId" | "threadRootId">): Promise<boolean> {
    if (this.loadingHistory || this.controller.signal.aborted || message.channelId !== this.state.channelId)
      return false;
    if (message.threadRootId) {
      await this.openThread(message.threadRootId, message.id);
      return this.state.thread?.focusMessageId === message.id && !this.state.thread.error;
    }
    const generation = this.generation;
    const anchorGeneration = ++this.historyAnchorGeneration;
    this.update({ loadingOlder: false, loadingNewer: false });
    const response = await fetch(
      `/api/chat/channels/${encodeURIComponent(message.channelId)}/messages?around=${encodeURIComponent(message.id)}`,
      {
        cache: "no-store",
        signal: AbortSignal.any([this.controller.signal, AbortSignal.timeout(10_000)]),
      },
    );
    if (!response.ok) throw await apiError(response, "Message could not be found.");
    const history: unknown = await response.json();
    if (generation !== this.generation || anchorGeneration !== this.historyAnchorGeneration) return false;
    if (
      !validHistory(history, true) ||
      history.channel.id !== message.channelId ||
      history.messages.some((row) => row.channelId !== message.channelId || !isChannelMessage(row)) ||
      !history.messages.some((row) => row.id === message.id)
    )
      throw new Error("Couldn’t load messages. Try again.");
    // Merge snapshots without advancing replay; expose only the contiguous
    // context window, not retained latest rows beyond a history gap.
    this.contextWindow = {
      start: sequence(history.messages[0].seq),
      end: history.hasNewer ? sequence(history.messages.at(-1)!.seq) : undefined,
    };
    for (const row of history.messages) this.threadOnlyRows.delete(row.id);
    this.timeline.prepend(history.messages);
    this.closeThread();
    this.update({
      messages: this.timeline.messages,
      hasMore: history.hasMore,
      hasNewer: history.hasNewer,
      loadingOlder: false,
      olderError: undefined,
      loadingNewer: false,
      newerError: undefined,
    });
    return true;
  }

  async loadNewer() {
    const after = this.state.channelMessages?.at(-1)?.seq;
    if (!after || !this.state.hasNewer || this.state.loadingNewer || this.loadingHistory) return;
    const generation = this.generation;
    const anchorGeneration = this.historyAnchorGeneration;
    this.update({ loadingNewer: true, newerError: undefined });
    try {
      const response = await fetch(
        `/api/chat/channels/${encodeURIComponent(this.state.channelId!)}/messages?after=${after}`,
        {
          cache: "no-store",
          signal: AbortSignal.any([this.controller.signal, AbortSignal.timeout(10_000)]),
        },
      );
      if (!response.ok) throw await apiError(response, "Newer messages could not be loaded.");
      const history: unknown = await response.json();
      if (generation !== this.generation || anchorGeneration !== this.historyAnchorGeneration) return;
      if (
        !validHistory(history, false) ||
        history.messages.some((row) => row.channelId !== this.state.channelId || sequence(row.seq) <= sequence(after))
      )
        throw new Error("Couldn’t load newer messages.");
      if (this.contextWindow)
        this.contextWindow.end = history.hasNewer ? sequence(history.messages.at(-1)?.seq ?? after) : undefined;
      for (const row of history.messages) this.threadOnlyRows.delete(row.id);
      this.timeline.prepend(history.messages);
      this.update({
        messages: this.timeline.messages,
        hasNewer: history.hasNewer,
        loadingNewer: false,
      });
    } catch (error) {
      if (
        !this.controller.signal.aborted &&
        generation === this.generation &&
        anchorGeneration === this.historyAnchorGeneration
      )
        this.update({
          loadingNewer: false,
          newerError: chatErrorMessage(error, "Newer messages could not be loaded."),
        });
    }
  }

  async send(
    text: string,
    options: {
      threadRootId?: string;
      broadcast?: boolean;
      attachments?: ChatAttachment[];
      replyTo?: ChatReplyReference;
      uploads?: AttachmentUpload[];
      suppressEmbeds?: boolean;
      embeds?: ChatEmbed[];
      gif?: ChatGif;
    } = {},
  ): Promise<boolean> {
    if (this.controller.signal.aborted || this.sending || this.state.sendRejected) return false;
    if (this.state.pendingSend && this.state.pendingSend.threadRootId !== options.threadRootId) return false;
    const { attachments = [], uploads = [], suppressEmbeds, embeds, gif, ...thread } = options;
    if (!this.state.pendingSend) this.pendingUploads = uploads;
    // A timeout is an unknown outcome. Enter/Send must retry the same command,
    // just like the explicit retry button, before allowing a new command.
    let pending = {
      ...(this.state.pendingSend ?? {
        clientMessageId: crypto.randomUUID(),
        text,
        attachments: attachments.length ? attachments : undefined,
        gif,
        createdAt: new Date().toISOString(),
        ...(suppressEmbeds ? { suppressEmbeds } : embeds?.length ? { embeds } : {}),
        ...thread,
      }),
      author: this.session?.author,
    };
    const count = Array.from(pending.text).length;
    // Enter on an empty composer is a no-op, just like its disabled Send button.
    if (!pending.text.trim() && !pending.attachments?.length && !pending.gif) return false;
    if (count > 4_000) throw new Error("Messages can be at most 4,000 characters.");
    // oxlint-disable-next-line no-control-regex -- Validate message text while allowing tabs and newlines.
    if (/[\u0000-\u0008\u000b-\u001f\u007f-\u009f]/u.test(pending.text))
      throw new Error("Messages cannot contain control characters.");
    const channelId = this.state.channelId;
    if (!channelId) throw new Error("Still connecting. Try again in a moment.");
    const session = this.session;
    if (!session) {
      this.update({
        pendingSend: pending,
        sendError: "Not connected to chat. Reconnect, then send again.",
      });
      return false;
    }
    // A refresh may revoke access while HTTP is in flight. Successful refreshes
    // of the same channel still allow the acknowledgement to confirm the send.
    const current = () => !this.controller.signal.aborted && this.state.channelId === channelId;
    this.setTyping(false);
    this.sending = true;
    const controller = new AbortController();
    const confirmation = new Promise<ChatMessage>((resolve) => {
      this.confirmSend = resolve;
    });
    this.update({
      pendingSend: pending,
      sendError: undefined,
      sendRejected: undefined,
      sendUploadFailed: undefined,
    });
    let rejected = false;
    try {
      // Either transport can prove acceptance. A late HTTP failure must not
      // undo an ordered WebSocket/history confirmation or block the next send.
      const request = (async () => {
        for (let recovery = 0; ; recovery++) {
          if (this.uploadsNeedRefresh) {
            if (!this.pendingUploads.length) throw new Error("Failed to upload.");
            const attachments = (await Promise.all(this.pendingUploads.map((upload) => upload.ensure()))).map(
              (attachment, index) => ({ ...attachment, spoiler: pending.attachments?.[index]?.spoiler }),
            );
            if (!current() || controller.signal.aborted) throw new DOMException("Cancelled", "AbortError");
            pending = { ...pending, clientMessageId: crypto.randomUUID(), attachments };
            this.uploadsNeedRefresh = false;
            this.update({ pendingSend: pending });
          }
          const attachmentIds = (pending.attachments ?? []).map((attachment) => attachment.id);
          const spoilerAttachmentIds = (pending.attachments ?? [])
            .filter((attachment) => attachment.spoiler)
            .map((attachment) => attachment.id);
          const response = await fetch(`/api/chat/channels/${encodeURIComponent(channelId)}/messages`, {
            method: "POST",
            headers: {
              "content-type": "application/json",
              "x-caper-chat-token": session.token,
            },
            body: JSON.stringify({
              clientMessageId: pending.clientMessageId,
              text: pending.text,
              ...(attachmentIds.length ? { attachmentIds } : {}),
              ...(spoilerAttachmentIds.length ? { spoilerAttachmentIds } : {}),
              ...(pending.gif ? { gif: pending.gif } : {}),
              ...(pending.replyTo ? { replyToId: pending.replyTo.id } : {}),
              ...(pending.suppressEmbeds ? { suppressEmbeds: true } : {}),
              ...(pending.threadRootId
                ? {
                    threadRootId: pending.threadRootId,
                    broadcast: pending.broadcast ?? false,
                  }
                : {}),
            }),
            signal: AbortSignal.any([this.controller.signal, controller.signal, AbortSignal.timeout(10_000)]),
          });
          if (!response.ok) {
            const error = await apiError(response, "Message could not be sent.");
            if (response.status === 409 && error.code === "attachment_unavailable") {
              if (
                !current() ||
                controller.signal.aborted ||
                this.state.pendingSend?.clientMessageId !== pending.clientMessageId
              )
                throw new DOMException("Cancelled", "AbortError");
              // Definitive refusal: the old command cannot have committed. Only
              // now may we replace its files and idempotency key, never on timeout.
              this.uploadsNeedRefresh = true;
              for (const upload of this.pendingUploads) upload.invalidate();
              if (recovery === 0) continue;
              throw new Error("Failed to upload.");
            }
            // A block or DM privacy refusal is final, as on the native clients.
            rejected =
              [400, 404, 409, 413, 422].includes(response.status) ||
              (response.status === 403 && !!error.code && error.code in directMessageErrors);
            if (
              current() &&
              response.status === 401 &&
              this.state.pendingSend?.clientMessageId === pending.clientMessageId
            ) {
              try {
                localStorage.removeItem(SESSION_KEY);
              } catch {
                /* Storage is optional. */
              }
              this.replaceSession(session);
            }
            throw error;
          }
          const message: unknown = await response.json();
          if (
            !isChatMessage(message) ||
            message.channelId !== channelId ||
            message.threadRootId !== pending.threadRootId ||
            message.replyTo?.id !== pending.replyTo?.id ||
            (message.broadcast ?? false) !== (pending.broadcast ?? false) ||
            message.clientMessageId !== pending.clientMessageId ||
            message.author.id !== session.author.id
          )
            throw new Error("Retry to make sure it arrives.");
          return message;
        }
      })();
      const message = await Promise.race([request, confirmation]);
      if (!current()) return false;
      this.releaseUploads();
      // Keep the card the sender already saw while the server unfurls its own;
      // its message.embeds event replaces it (or removes it, when it has none).
      this.timeline.mergeSent(
        pending.embeds && message.content.embeds === undefined && !message.content.suppressEmbeds
          ? withEmbeds(message, message.revision ?? 1, pending.embeds)
          : message,
      );
      if (message.threadRootId) this.scheduleThreadUnread();
      this.update({
        messages: this.timeline.messages,
        pendingSend: undefined,
        sendError: undefined,
        sendRejected: undefined,
        sendUploadFailed: undefined,
      });
      if (message.threadRootId && this.state.thread?.rootId === message.threadRootId && this.state.thread.hasNewer)
        void this.retryThread();
      else if (!message.threadRootId && this.state.hasNewer) void this.loadInitial();
      return true;
    } catch (error) {
      if (!current()) return false;
      // Confirmation can clear the command while an HTTP rejection is already
      // propagating through Promise.race, before this continuation runs.
      if (!this.state.pendingSend) return true;
      if (!this.controller.signal.aborted)
        this.update({
          pendingSend: pending,
          sendRejected: rejected,
          sendUploadFailed: this.uploadsNeedRefresh,
          sendError: this.uploadsNeedRefresh
            ? "Failed to upload."
            : chatErrorMessage(error, "Message could not be sent."),
        });
      return false;
    } finally {
      // Ordered replay/history may confirm delivery before HTTP responds.
      // Release that request without aborting the client or its next command.
      controller.abort();
      this.sending = false;
      this.confirmSend = undefined;
    }
  }

  async setReaction(messageId: string, emoji: string, active: boolean): Promise<void> {
    const generation = this.generation;
    const channelId = this.state.channelId;
    const session = this.session;
    if (this.controller.signal.aborted || !channelId || !session)
      throw new Error("Not connected to chat. Reconnect, then react again.");
    const intents = this.reactionIntents.get(messageId) ?? new Map();
    const intent = { active, authorId: session.author.id, generation };
    intents.set(emoji, intent);
    this.reactionIntents.set(messageId, intents);
    this.update({ messages: this.timeline.messages });
    const current = () => !this.controller.signal.aborted && generation === this.generation && session === this.session;
    const save = async () => {
      try {
        if (!current() || intents.get(emoji) !== intent) return;
        const response = await fetch(
          `/api/chat/channels/${encodeURIComponent(channelId)}/messages/${encodeURIComponent(messageId)}/reactions`,
          {
            method: "PUT",
            headers: {
              "content-type": "application/json",
              "x-caper-chat-token": session.token,
            },
            body: JSON.stringify({ emoji, active }),
            signal: AbortSignal.any([this.controller.signal, AbortSignal.timeout(10_000)]),
          },
        );
        if (!current()) return;
        if (!response.ok) {
          const error = await apiError(response, "Reaction could not be saved. Try again.");
          if (response.status === 401) this.replaceSession(session);
          throw error;
        }
        const event: unknown = await response.json();
        if (!isChatReactionEvent(event) || event.channelId !== channelId || event.messageId !== messageId)
          throw new Error("Couldn’t save your reaction. Try again.");
        if (!current()) return;
        this.timeline.mergeReactions(event);
      } catch (error) {
        // An older failed toggle must not report failure for a newer intent.
        if (!this.controller.signal.aborted && generation === this.generation && intents.get(emoji) === intent)
          throw error;
      } finally {
        if (intents.get(emoji) === intent) {
          intents.delete(emoji);
          if (!intents.size) this.reactionIntents.delete(messageId);
        }
        if (!this.controller.signal.aborted && generation === this.generation)
          this.update({ messages: this.timeline.messages });
      }
    };
    // Keep full-message acknowledgements ordered; taps still project immediately.
    const previous = this.reactionRequests.get(messageId);
    const request = previous ? previous.catch(() => {}).then(save) : save();
    this.reactionRequests.set(messageId, request);
    try {
      await request;
    } finally {
      if (this.reactionRequests.get(messageId) === request) this.reactionRequests.delete(messageId);
    }
  }

  /** Ephemeral, like typing: shown on the processing placeholder, dropped when
   * the attachment leaves processing. Unknown attachments are ignored. */
  private receiveProgress(event: ChatAttachmentProgressEvent) {
    const message =
      this.timeline.messages.find((item) => item.id === event.messageId) ??
      this.timeline.pinnedMessages.find((item) => item.id === event.messageId);
    const attachment = message && attachmentsOf(message).find((item) => item.id === event.attachmentId);
    if (attachment?.status !== "processing") return;
    const percent = Math.round(event.percent);
    if (this.state.attachmentProgress[attachment.id] === percent) return;
    this.update({
      attachmentProgress: {
        ...this.state.attachmentProgress,
        [attachment.id]: percent,
      },
    });
  }

  async setPin(messageId: string, active: boolean): Promise<void> {
    const generation = this.generation;
    const channelId = this.state.channelId;
    const session = this.session;
    if (this.controller.signal.aborted || !channelId || !session)
      throw new Error("Not connected to chat. Reconnect, then try again.");
    if (this.pinIntents.has(messageId)) return;
    const intent = {
      pin: active ? { author: session.author, createdAt: new Date().toISOString() } : null,
      message:
        this.timeline.messages.find((message) => message.id === messageId) ??
        this.timeline.pinnedMessages.find((message) => message.id === messageId),
    };
    this.pinIntents.set(messageId, intent);
    this.update({ messages: this.timeline.messages });
    try {
      const response = await fetch(
        `/api/chat/channels/${encodeURIComponent(channelId)}/messages/${encodeURIComponent(messageId)}/pin`,
        {
          method: "PUT",
          headers: {
            "content-type": "application/json",
            "x-caper-chat-token": session.token,
          },
          body: JSON.stringify({ active }),
          signal: AbortSignal.any([this.controller.signal, AbortSignal.timeout(10_000)]),
        },
      );
      if (!response.ok) {
        this.maybeRecoverSession(response, session);
        throw await apiError(response, active ? "Message could not be pinned." : "Message could not be unpinned.");
      }
      const event: unknown = await response.json();
      if (!isChatPinEvent(event) || event.channelId !== channelId || event.message.id !== messageId)
        throw new Error("Couldn’t update the pin. Try again.");
      if (generation !== this.generation || this.controller.signal.aborted || session !== this.session) return;
      this.timeline.mergePin(event);
    } finally {
      if (this.pinIntents.get(messageId) === intent) this.pinIntents.delete(messageId);
      if (generation === this.generation && !this.controller.signal.aborted)
        this.update({ messages: this.timeline.messages });
    }
  }

  /** Schedules the composer's message for `sendAt` (picked in `timeZone`).
   * The caller keeps one retry key per attempt, so a retry returns the first. */
  async schedule(input: {
    clientMessageId: string;
    text: string;
    attachments: ChatAttachment[];
    suppressEmbeds?: boolean;
    replyToId?: string;
    /** A forward of this message, into `channelId`. */
    forward?: { sourceChannelId: string; sourceMessageId: string };
    /** Defaults to the open conversation; a forward names its destination. */
    channelId?: string;
    sendAt: number;
    timeZone: string;
  }): Promise<ScheduledMessage> {
    const channelId = input.channelId ?? this.state.channelId;
    const session = this.session;
    if (this.controller.signal.aborted || !channelId || !session || session.author.isGuest)
      throw new Error("Not connected to chat. Reconnect, then try again.");
    const attachmentIds = input.attachments.map((attachment) => attachment.id);
    const spoilerAttachmentIds = input.attachments.filter((file) => file.spoiler).map((file) => file.id);
    const response = await fetch(`/api/chat/channels/${encodeURIComponent(channelId)}/scheduled`, {
      method: "POST",
      headers: { "content-type": "application/json", "x-caper-chat-token": session.token },
      body: JSON.stringify({
        clientMessageId: input.clientMessageId,
        text: input.text,
        ...(attachmentIds.length ? { attachmentIds } : {}),
        ...(spoilerAttachmentIds.length ? { spoilerAttachmentIds } : {}),
        ...(input.suppressEmbeds ? { suppressEmbeds: true } : {}),
        ...(input.replyToId ? { replyToId: input.replyToId } : {}),
        ...(input.forward ? { forward: input.forward } : {}),
        sendAt: new Date(input.sendAt).toISOString(),
        timeZone: input.timeZone,
      }),
      signal: AbortSignal.any([this.controller.signal, AbortSignal.timeout(10_000)]),
    });
    if (!response.ok) {
      this.maybeRecoverSession(response, session);
      throw await apiError(response, "Message could not be scheduled.");
    }
    const item = scheduledMessage(await response.json());
    if (!item) throw new Error("Couldn’t schedule the message. Try again.");
    return item;
  }

  async forward(destination: string, messageId: string, clientMessageId: string, text: string): Promise<ChatMessage> {
    const channelId = this.state.channelId;
    const session = this.session;
    if (this.controller.signal.aborted || !channelId || !session || session.author.isGuest)
      throw new Error("Not connected to chat. Reconnect, then try again.");
    const response = await fetch(`/api/chat/channels/${encodeURIComponent(destination)}/forwards`, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        "x-caper-chat-token": session.token,
      },
      body: JSON.stringify({
        sourceChannelId: channelId,
        sourceMessageId: messageId,
        clientMessageId,
        text,
      }),
      signal: AbortSignal.any([this.controller.signal, AbortSignal.timeout(10_000)]),
    });
    // Without a server error, leave the message empty: the picker words it by status
    // ("Not sent." or "May not have sent.") and explains Retry itself.
    if (!response.ok) {
      this.maybeRecoverSession(response, session);
      throw new ChatHistoryError(response.status, (await apiError(response, "")).message);
    }
    const message: unknown = await response.json();
    if (
      !isChatMessage(message) ||
      !message.forward ||
      message.channelId !== destination ||
      message.clientMessageId !== clientMessageId ||
      message.author.id !== session.author.id
    )
      // Empty for the same reason: the picker says it may not have sent.
      throw new Error("");
    if (!this.controller.signal.aborted && this.state.channelId === destination) {
      this.timeline.mergeSent(message);
      this.update({ messages: this.timeline.messages });
    }
    return message;
  }

  async editMessage(
    messageId: string,
    text: string,
    expectedRevision: number,
    attachments?: { id: string; spoiler: boolean }[],
    gif?: ChatGif | null,
  ): Promise<void> {
    const generation = this.generation,
      channelId = this.state.channelId,
      session = this.session;
    if (this.controller.signal.aborted || !channelId || !session)
      throw new Error("Not connected to chat. Reconnect, then edit again.");
    if (this.editIntents.has(messageId)) throw new Error("This message is already being saved.");
    const intent = { text, expectedRevision };
    this.editIntents.set(messageId, intent);
    this.update({ messages: this.timeline.messages });
    try {
      const payload: Record<string, unknown> = { text, expectedRevision };
      if (attachments !== undefined) payload.attachments = attachments;
      if (gif !== undefined) payload.gif = gif;
      const response = await fetch(
        `/api/chat/channels/${encodeURIComponent(channelId)}/messages/${encodeURIComponent(messageId)}`,
        {
          method: "PUT",
          headers: {
            "content-type": "application/json",
            "x-caper-chat-token": session.token,
          },
          body: JSON.stringify(payload),
          signal: AbortSignal.any([this.controller.signal, AbortSignal.timeout(10_000)]),
        },
      );
      if (!response.ok) {
        this.maybeRecoverSession(response, session);
        throw await apiError(response, "Edit could not be saved. Your draft is kept.");
      }
      const message: unknown = await response.json();
      if (
        !isChatMessage(message) ||
        message.channelId !== channelId ||
        message.id !== messageId ||
        message.author.id !== session.author.id
      )
        throw new Error("Couldn’t save your edit. Try again.");
      if (generation !== this.generation || this.controller.signal.aborted || session !== this.session)
        throw new Error("The conversation changed. Reopen the message to edit it.");
      this.timeline.mergeEdit(message);
    } finally {
      if (this.editIntents.get(messageId) === intent) this.editIntents.delete(messageId);
      if (generation === this.generation && !this.controller.signal.aborted)
        this.update({ messages: this.timeline.messages });
    }
  }

  async deleteMessage(messageId: string): Promise<void> {
    const generation = this.generation,
      channelId = this.state.channelId,
      session = this.session;
    if (this.controller.signal.aborted || !channelId || !session)
      throw new Error("Not connected to chat. Reconnect, then delete again.");
    this.deleteIntents.add(messageId);
    this.update({ messages: this.timeline.messages, pinnedMessages: this.timeline.pinnedMessages });
    try {
      const response = await fetch(
        `/api/chat/channels/${encodeURIComponent(channelId)}/messages/${encodeURIComponent(messageId)}`,
        {
          method: "DELETE",
          headers: { "x-caper-chat-token": session.token },
          signal: AbortSignal.any([this.controller.signal, AbortSignal.timeout(10_000)]),
        },
      );
      if (!response.ok) {
        this.maybeRecoverSession(response, session);
        throw await apiError(response, "Couldn’t delete the message. Try again.");
      }
      const message: unknown = await response.json();
      if (!isChatMessage(message) || !message.deletedAt || message.channelId !== channelId || message.id !== messageId)
        throw new Error("Couldn’t delete the message. Try again.");
      if (generation !== this.generation || this.controller.signal.aborted || session !== this.session) return;
      this.timeline.mergeEdit(message);
    } finally {
      this.deleteIntents.delete(messageId);
      if (generation === this.generation && !this.controller.signal.aborted)
        this.update({ messages: this.timeline.messages, pinnedMessages: this.timeline.pinnedMessages });
    }
  }

  async reloadMessage(messageId: string): Promise<ChatMessage> {
    const generation = this.generation,
      channelId = this.state.channelId;
    if (!channelId || this.controller.signal.aborted) throw new Error("The conversation is unavailable.");
    const response = await fetch(
      `/api/chat/channels/${encodeURIComponent(channelId)}/messages/${encodeURIComponent(messageId)}`,
      {
        cache: "no-store",
        signal: AbortSignal.any([this.controller.signal, AbortSignal.timeout(10_000)]),
      },
    );
    if (!response.ok) throw await apiError(response, "The latest message could not be loaded.");
    const message: unknown = await response.json();
    if (!isChatMessage(message) || message.channelId !== channelId || message.id !== messageId)
      throw new Error("The latest message could not be loaded.");
    if (generation !== this.generation || this.controller.signal.aborted)
      throw new Error("The conversation changed. Reopen the message to edit it.");
    this.timeline.mergeEdit(message);
    this.update({
      messages: this.timeline.messages,
      pinnedMessages: this.timeline.pinnedMessages,
    });
    return message;
  }

  private receiveEvent(event: ChatTimelineEvent) {
    const result = this.timeline.applyEvent(event);
    if (!("type" in event)) {
      if (event.threadRootId) this.scheduleThreadUnread();
      const typer = this.typers.get(event.author.id);
      if (typer && result !== "duplicate") {
        typer.typing = false;
        this.refreshTypers();
      }
    }
    if (result !== "buffered" && result !== "overflow") {
      const messages = this.timeline.messages;
      this.update({ messages, pinnedMessages: this.timeline.pinnedMessages });
    }
    return result;
  }

  private async loadInitial(prepared?: GeneralChatHistory, retrying = false) {
    if (this.controller.signal.aborted) return;
    clearTimeout(this.resyncTimer);
    const generation = ++this.generation;
    ++this.historyAnchorGeneration;
    for (const request of this.threadRequests.values()) request.controller.abort();
    this.threadRequests.clear();
    this.threadPages.clear();
    const hadMutations = this.pinIntents.size || this.editIntents.size || this.deleteIntents.size;
    this.pinIntents.clear();
    this.editIntents.clear();
    this.deleteIntents.clear();
    if (hadMutations) this.update({ messages: this.timeline.messages });
    this.loadingHistory = true;
    const previous = this.state.phase === "ready" ? this.snapshotHistory() : undefined;
    this.connection?.stop();
    this.connection = undefined;
    this.typers.clear();
    if (!prepared) {
      this.refreshTypers();
      this.update({
        phase: previous ? "ready" : "loading",
        online: false,
        // An automatic retry keeps the notice up instead of blinking it.
        error: retrying ? this.state.error : undefined,
        loadingOlder: false,
        olderError: undefined,
      });
    }
    try {
      const history = prepared ?? (await loadChatHistory(this.channelId, this.controller.signal));
      if (!validHistory(history, true)) throw new Error("Couldn’t load messages. Try again.");
      if (this.channelId && history.channel.id !== this.channelId)
        throw new Error("Couldn’t load messages. Try again.");
      if (history.messages.some((message) => message.channelId !== history.channel.id))
        throw new Error("Couldn’t load messages. Try again.");
      if (history.pinnedMessages?.some((message) => message.channelId !== history.channel.id))
        throw new Error("Couldn’t load messages. Try again.");
      if (generation !== this.generation) return;
      this.spaceId = history.space.id;
      this.channel = history.channel;
      // Retain older pages only when every missing event is a fresh message.
      // An unaccounted sequence may be a reaction on an older cached row.
      const applied = sequence(previous?.cursor ?? "0");
      let accounted = applied;
      const contiguous =
        previous &&
        !previous.hasNewer &&
        history.messages.length > 0 &&
        history.messages.every((message) => {
          const next = sequence(message.seq);
          if (next <= applied) return true;
          if (next !== accounted + 1n) return false;
          accounted = next;
          return true;
        }) &&
        accounted === sequence(history.cursor);
      const retainedOlder =
        previous?.messages[0] &&
        history.messages[0] &&
        contiguous &&
        sequence(previous.messages[0].seq) < sequence(history.messages[0].seq);
      // reset deduplicates by first occurrence: fresh author metadata wins.
      // Even across a gap, preserve newer HTTP reaction revisions on fresh rows.
      const freshIds = new Set(history.messages.map((message) => message.id));
      const retained = this.timeline.messages.filter(
        (message) =>
          (contiguous && isChannelMessage(message) && !this.threadOnlyRows.has(message.id)) || freshIds.has(message.id),
      );
      this.threadOnlyRows.clear();
      this.contextWindow =
        prepared?.hasNewer && prepared.messages.length
          ? {
              start: sequence(prepared.messages[0].seq),
              end: sequence(prepared.messages.at(-1)!.seq),
            }
          : undefined;
      this.timeline.reset([...history.messages, ...retained], history.cursor, history.pinnedMessages ?? []);
      this.update({
        phase: "ready",
        spaceName: history.space.name,
        channelId: history.channel.id,
        channelName: history.channel.name,
        messages: this.timeline.messages,
        pinnedMessages: this.timeline.pinnedMessages,
        hasMore: retainedOlder ? previous.hasMore : history.hasMore,
        hasNewer: history.hasNewer,
        loadingNewer: false,
        newerError: undefined,
        error: undefined,
      });
      this.connection = new ChatConnection(history.channel.id, {
        cursor: () => this.timeline.cursor,
        message: (message) => this.receiveEvent(message),
        reactions: (event) => this.receiveEvent(event),
        attachments: (event) => this.receiveEvent(event),
        progress: (event) => this.receiveProgress(event),
        pin: (event) => this.receiveEvent(event),
        forward: (event) => this.receiveEvent(event),
        edit: (event) => this.receiveEvent(event),
        call: (event) => this.receiveEvent(event),
        embeds: (event) => {
          if (this.timeline.applyEmbeds(event))
            this.update({ messages: this.timeline.messages, pinnedMessages: this.timeline.pinnedMessages });
        },
        status: (online) => {
          if (!online) {
            this.typers.clear();
            this.refreshTypers();
          }
          if (this.state.online !== online) this.update({ online });
        },
        typing: (event) => this.receiveTyping(event),
        resync: () => {
          if (generation === this.generation) void this.loadInitial();
        },
      });
      this.connection.start();
      this.loadingHistory = false;
      this.resyncFailures = 0;
      this.scheduleThreadUnread();
      if (this.state.thread) void this.retryThread();
    } catch (error) {
      if (!this.controller.signal.aborted && generation === this.generation) {
        const denied = error instanceof ChatHistoryError && [401, 403, 404].includes(error.status);
        // The refresh aborted any thread request; a panel still waiting on one needs Retry.
        const thread = this.state.thread;
        const stalled = !denied && thread && (thread.loading || thread.loadingOlder || thread.loadingNewer);
        if (denied) {
          this.timeline.reset([], "0");
          this.spaceId = undefined;
        }
        this.update({
          phase: previous && !denied ? "ready" : "error",
          online: false,
          ...(denied
            ? {
                messages: [],
                pinnedMessages: [],
                channelId: undefined,
                thread: undefined,
                unreadThreads: {},
              }
            : {}),
          ...(stalled
            ? {
                thread: {
                  ...thread,
                  loading: false,
                  loadingOlder: false,
                  loadingNewer: false,
                  failedPage: undefined,
                  error: "Thread could not be loaded.",
                },
              }
            : {}),
          // A request that never got an answer carries the browser's own
          // wording ("Failed to fetch"), which says nothing to a reader.
          error:
            error instanceof Error && !(error instanceof TypeError) && error.name !== "TimeoutError"
              ? error.message
              : "Messages are unavailable.",
        });
        // The live connection was stopped for this refresh, so nothing else
        // would bring the conversation back: keep trying, backing off.
        if (previous && !denied) {
          const delay = Math.min(30_000, 2_000 * 2 ** this.resyncFailures++);
          const retry = () => {
            clearTimeout(this.resyncTimer);
            this.clearOnlineResync?.();
            if (generation === this.generation && !this.controller.signal.aborted)
              void this.loadInitial(undefined, true);
          };
          this.resyncTimer = setTimeout(retry, delay);
          if (typeof window !== "undefined") {
            this.clearOnlineResync?.();
            window.addEventListener("online", retry, { once: true });
            this.clearOnlineResync = () => {
              window.removeEventListener("online", retry);
              this.clearOnlineResync = undefined;
            };
          }
        }
      }
    } finally {
      if (generation === this.generation) this.loadingHistory = false;
    }
  }

  private async createSession() {
    if (this.controller.signal.aborted) return;
    const generation = ++this.sessionGeneration;
    this.update({ sessionError: undefined });
    try {
      const session = this.accountId
        ? await sharedAccountSession(this.accountId, this.name)
        : await mintSession(this.name, AbortSignal.any([this.controller.signal, AbortSignal.timeout(10_000)]));
      if (this.controller.signal.aborted || generation !== this.sessionGeneration) return;
      this.session = session;
      try {
        localStorage.setItem(SESSION_KEY, JSON.stringify(session));
      } catch {
        /* The in-memory response still permits this page to render. */
      }
      this.update({ author: session.author, sessionError: undefined });
    } catch (error) {
      if (!this.controller.signal.aborted && generation === this.sessionGeneration)
        this.update({
          sessionError: chatErrorMessage(error, "Couldn’t connect to chat."),
        });
    }
  }

  /** Only 401 means the capability itself is invalid. A 403 is a refusal
   * (for example a block) that a new session would not change. */
  private replaceSession(session: ChatSession) {
    if (this.session !== session) return;
    forgetAccountSession(session.token);
    this.session = undefined;
    void this.createSession();
  }

  private update(change: Partial<ChatViewState>) {
    if (change.author && !change.author.isGuest)
      change = { ...change, messages: change.messages ?? this.timeline.messages };
    if (change.messages) change = { ...change, pinnedMessages: this.timeline.pinnedMessages };
    if (
      change.messages &&
      (this.pinIntents.size || this.editIntents.size || this.deleteIntents.size || this.reactionIntents.size)
    ) {
      const project = (message: ChatMessage): ChatMessage => {
        if (this.deleteIntents.has(message.id) && !message.deletedAt) {
          return {
            ...message,
            deletedAt: new Date().toISOString(),
            pin: undefined,
            content: { version: 1, type: "text", text: "" },
          };
        }
        const pin = this.pinIntents.get(message.id);
        const edit = this.editIntents.get(message.id);
        if (pin || (edit && (message.revision ?? 1) <= edit.expectedRevision))
          message = {
            ...message,
            ...(pin ? { pin: pin.pin } : {}),
            ...(edit && (message.revision ?? 1) <= edit.expectedRevision
              ? {
                  content: {
                    ...message.content,
                    text: edit.text,
                    mentions: [],
                  },
                }
              : {}),
          };
        const intents = this.reactionIntents.get(message.id);
        if (!intents) return message;
        const reactions = new Map((message.reactions ?? []).map((reaction) => [reaction.emoji, reaction]));
        for (const [emoji, intent] of intents) {
          if (intent.generation !== this.generation || intent.authorId !== this.session?.author.id) continue;
          const authorIds = reactions.get(emoji)?.authorIds.filter((id) => id !== intent.authorId) ?? [];
          if (intent.active) authorIds.push(intent.authorId);
          // Keep a custom emoji's picture; a group this choice starts takes it from the catalog.
          const custom = customOf(reactions.get(emoji) ?? { emoji });
          if (authorIds.length) reactions.set(emoji, { emoji, authorIds, ...(custom ? { custom } : {}) });
          else reactions.delete(emoji);
        }
        return { ...message, reactions: [...reactions.values()] };
      };
      const pinned = new Map(change.pinnedMessages!.map((message) => [message.id, message]));
      for (const [id, intent] of this.pinIntents) {
        if (!intent.pin) pinned.delete(id);
        else {
          const message = this.timeline.messages.find((row) => row.id === id) ?? pinned.get(id) ?? intent.message;
          if (message) pinned.set(id, message);
        }
      }
      change = {
        ...change,
        messages: change.messages.map(project),
        pinnedMessages: [...pinned.values()].map(project),
      };
    }
    const own = change.author ?? this.state.author;
    // Retained authors show their latest names and pictures: yours from this
    // session, other people's from live profile updates.
    const profiles = getProfiles();
    const self = own && !own.isGuest ? own : undefined;
    if (self || profiles.size) {
      const selfId = self?.id;
      const selfName = self?.name;
      const author = (value: ChatAuthor) =>
        self && value.id === self.id
          ? value.name === self.name
            ? value
            : { ...value, name: self.name }
          : withAuthorProfile(value, profiles.get(value.id));
      const message = (value: ChatMessage) => {
        const cached = projectedMessages.get(value);
        if (cached && cached.profiles === profiles && cached.selfId === selfId && cached.selfName === selfName)
          return cached.projected;
        const projected = withMessageAuthors(value, author);
        projectedMessages.set(value, { profiles, selfId, selfName, projected });
        return projected;
      };
      change = {
        ...change,
        ...(change.author ? { author: author(change.author) } : {}),
        ...(change.messages ? { messages: sameOrMapped(change.messages, message) } : {}),
        ...(change.pinnedMessages ? { pinnedMessages: sameOrMapped(change.pinnedMessages, message) } : {}),
      };
      const pending = "pendingSend" in change ? change.pendingSend : this.state.pendingSend;
      const pendingAuthor = pending?.author && author(pending.author);
      if (pending && pendingAuthor && pendingAuthor !== pending.author)
        change.pendingSend = { ...pending, author: pendingAuthor };
    }
    this.state = { ...this.state, ...change };
    if (change.messages) {
      const nextChannelMessages = change.messages.filter(
        (message) =>
          isChannelMessage(message) &&
          !this.threadOnlyRows.has(message.id) &&
          (!this.contextWindow ||
            (sequence(message.seq) >= this.contextWindow.start &&
              (this.contextWindow.end === undefined || sequence(message.seq) <= this.contextWindow.end))),
      );
      const prev = this.state.channelMessages;
      const unchanged =
        prev !== undefined &&
        prev.length === nextChannelMessages.length &&
        prev.every((message, index) => message === nextChannelMessages[index]);
      if (!unchanged) this.state.channelMessages = nextChannelMessages;
    }
    if ((change.messages || change.pinnedMessages) && Object.keys(this.state.attachmentProgress).length) {
      const processing = processingIds([...this.state.messages, ...this.state.pinnedMessages]);
      const progress = Object.fromEntries(
        Object.entries(this.state.attachmentProgress).filter(([id]) => processing.has(id)),
      );
      if (Object.keys(progress).length !== Object.keys(this.state.attachmentProgress).length)
        this.state = { ...this.state, attachmentProgress: progress };
    }
    if (change.author) {
      this.typers.delete(change.author.id);
      this.state = {
        ...this.state,
        typingAuthors: this.state.typingAuthors.filter((author) => author.id !== change.author!.id),
      };
    }
    const pending = this.state.pendingSend;
    if (pending && change.messages) {
      const accepted = change.messages.find(
        (message) =>
          message.channelId === this.state.channelId &&
          message.threadRootId === pending.threadRootId &&
          message.replyTo?.id === pending.replyTo?.id &&
          (message.broadcast ?? false) === (pending.broadcast ?? false) &&
          message.clientMessageId === pending.clientMessageId &&
          message.author.id === pending.author?.id,
      );
      if (accepted) {
        this.confirmSend?.(accepted);
        this.releaseUploads();
        this.state = {
          ...this.state,
          pendingSend: undefined,
          sendError: undefined,
          sendRejected: undefined,
          sendUploadFailed: undefined,
        };
      }
    }
    this.changed(this.state);
  }
}
