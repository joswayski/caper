import { ChatHistoryError, loadChatHistory } from "../chat/client.ts";
import { preloadServerDrafts } from "../chat/drafts.ts";
import { embedsOf } from "../chat/embeds.ts";
import { klipyConfig } from "../chat/klipy.ts";
import { preloadMessageLinks } from "../chat/MessageLinkCards.tsx";
import { loadScheduled } from "../chat/scheduled.ts";
import { attachmentsOf, attachmentView, type ChatMessage, type GeneralChatHistory } from "../chat/types.ts";
import { loadUploadSettings } from "../chat/uploads.ts";
import {
  getSpace,
  listScheduledMessages,
  listServerDrafts,
  prefetchChannelUnread,
  SpacesApiError,
  type SpaceDetail,
} from "./client.ts";
import { friendlyError } from "./errors.ts";

export interface PreparedSpace {
  detail: SpaceDetail;
  channelId?: string;
  history?: GeneralChatHistory;
  historyError?: string;
}

export interface PreparedDirect {
  history?: GeneralChatHistory;
  historyError?: string;
}

export interface SpaceLanding {
  spaceId?: string;
  channelId?: string;
}

/** Remember IDs only, per account/browser. Private messages never go in storage. */
export function rememberSpaceLanding(accountId: string, view: PreparedSpace) {
  if (view.detail.channels.find((channel) => channel.id === view.channelId)?.joined === false) return;
  try {
    localStorage.setItem(
      `caper:space-landing:${accountId}`,
      JSON.stringify({ spaceId: view.detail.space.id, channelId: view.channelId }),
    );
  } catch {
    /* Storage is optional. */
  }
}

function savedLanding(key: string): SpaceLanding | undefined {
  try {
    const value = JSON.parse(localStorage.getItem(key) ?? "null");
    if (typeof value?.spaceId === "string")
      return { spaceId: value.spaceId, channelId: typeof value.channelId === "string" ? value.channelId : undefined };
  } catch {
    /* Missing, corrupt or unavailable storage uses the first joined channel. */
  }
  return undefined;
}

/** The landing's reads, started before the account and space list return. */
let speculated:
  | {
      spaceId: string;
      channelId?: string;
      expires: number;
      detail: Promise<SpaceDetail>;
      history?: Promise<GeneralChatHistory>;
    }
  | undefined;

/**
 * Starts the space and channel a link (or this browser's one remembered
 * account's last visit) names beside the account read, a round trip sooner.
 * The landing uses them only once it confirms the same space and channel.
 */
export function speculateSpaceLanding(query: URLSearchParams) {
  speculated = undefined;
  if (query.has("dm") || query.has("feedback")) return;
  let saved: SpaceLanding | undefined;
  try {
    const keys = Object.keys(localStorage).filter((key) => key.startsWith("caper:space-landing:"));
    if (keys.length === 1) saved = savedLanding(keys[0]);
  } catch {
    /* Storage is optional. */
  }
  const spaceId = query.get("space") ?? saved?.spaceId;
  if (!spaceId) return;
  const channelId = query.get("channel") ?? (query.has("space") ? undefined : saved?.channelId);
  const detail = getSpace(spaceId);
  const history = channelId ? loadChatHistory(channelId) : undefined;
  void detail.catch(() => undefined);
  void history?.catch(() => undefined);
  speculated = { spaceId, channelId, expires: Date.now() + 10_000, detail, history };
}

function withBudget(task: Promise<unknown>, ms: number): Promise<void> {
  return new Promise((resolve) => {
    const timer = setTimeout(resolve, ms);
    void task.finally(() => {
      clearTimeout(timer);
      resolve();
    });
  });
}

/**
 * Preload account-level composer capabilities, synced drafts, and scheduled
 * messages behind the loading screen so the GIF/attach/mic/schedule controls
 * and draft text arrive in their final layout on the first frame.
 */
export function preloadWorkspaceState(accountId: string): Promise<void> {
  const work = Promise.allSettled([
    loadUploadSettings(accountId),
    klipyConfig(),
    listServerDrafts().then((drafts) => preloadServerDrafts(accountId, drafts)),
    listScheduledMessages().then((items) => loadScheduled(items)),
  ]);
  return withBudget(work, 2_500);
}

/**
 * Decode recent attachment previews, link-embed thumbnails/posters, author
 * pictures, and in-app message link cards behind the loading screen.
 */
export function preloadConversationMedia(messages: ChatMessage[] | undefined): Promise<void> {
  const recent = messages?.slice(-12) ?? [];
  if (!recent.length) return Promise.resolve();
  const tasks: Promise<unknown>[] = [preloadMessageLinks(recent)];
  if (typeof Image !== "undefined") {
    const urls = new Set<string>();
    const add = (url: string | undefined) => {
      if (url && urls.size < 16) urls.add(url);
    };
    for (const message of recent) {
      if (message.deletedAt) continue;
      add(message.author.avatarUrl ?? undefined);
      for (const attachment of attachmentsOf(message)) {
        if (attachment.spoiler) continue;
        const view = attachmentView(attachment);
        const url =
          view === "image"
            ? attachment.contentType === "image/gif"
              ? attachment.url
              : (attachment.previewUrl ?? attachment.url)
            : ["video", "animated"].includes(view)
              ? attachment.previewUrl
              : undefined;
        add(url);
      }
      for (const embed of embedsOf(message)) {
        for (const block of embed.blocks) {
          if (block.type === "author") add(block.icon);
          else if (block.type === "images") for (const item of block.items) add(item.url);
          else if (block.type === "video" || block.type === "player") add(block.poster);
        }
      }
    }
    for (const url of urls) {
      const image = new Image();
      image.src = url;
      tasks.push(image.decode().catch(() => undefined));
    }
  }
  return withBudget(Promise.allSettled(tasks), 1_200);
}

/** Prepare the first conversation in the route loader, not after the shell mounts. */
export async function prepareSpaceLanding(
  accountId: string,
  spaces: Array<{ id: string }>,
  query: URLSearchParams,
): Promise<{ initialSelection: SpaceLanding; initialView?: PreparedSpace; initialSpaceError?: string }> {
  const saved = savedLanding(`caper:space-landing:${accountId}`);
  const requested = query.get("space") ?? undefined;
  const spaceId = spaces.find((space) => space.id === (requested ?? saved?.spaceId))?.id ?? spaces[0]?.id;
  const initialSelection = { spaceId, channelId: query.get("channel") ?? undefined };
  // Invitations, DMs and feedback visits keep their existing explicit entry flow.
  if (requested && requested !== spaceId) return { initialSelection: { ...initialSelection, spaceId: requested } };
  if (!spaceId || query.has("dm") || query.has("feedback")) return { initialSelection };
  try {
    const initialView = await createSpaceNavigation().take(
      spaceId,
      initialSelection.channelId,
      !requested && saved?.spaceId === spaceId ? saved.channelId : undefined,
    );
    // Start only a bounded set of recent inline images/posters. Never wait for
    // media, download video/audio originals, or activate a chat session/socket.
    if (typeof Image !== "undefined") {
      const urls = new Set<string>();
      for (const message of initialView.history?.messages.slice(-8) ?? []) {
        for (const attachment of attachmentsOf(message)) {
          if (attachment.spoiler) continue;
          const view = attachmentView(attachment);
          const url =
            view === "image"
              ? attachment.contentType === "image/gif"
                ? attachment.url
                : (attachment.previewUrl ?? attachment.url)
              : ["video", "animated"].includes(view)
                ? attachment.previewUrl
                : undefined;
          if (url) urls.add(url);
        }
      }
      for (const url of [...urls].slice(-4)) {
        const image = new Image();
        image.src = url;
        void image.decode().catch(() => undefined);
      }
    }
    return { initialSelection: { spaceId, channelId: initialView.channelId }, initialView };
  } catch (error) {
    return { initialSelection, initialSpaceError: friendlyError(error) };
  }
}

// Like channel navigation, DMs prepare read-only history before replacing the
// displayed chat. Private snapshots live only for this mounted Spaces page.
export function createDirectNavigation() {
  const entries = new Map<string, { expires: number; controller: AbortController; result: Promise<PreparedDirect> }>();
  const visited = new Map<string, PreparedDirect>();
  const forget = (id: string) => {
    visited.delete(id);
    entries.get(id)?.controller.abort();
    entries.delete(id);
  };
  const prepare = (id: string) => {
    const cached = entries.get(id);
    if (cached && cached.expires > Date.now()) return cached;
    cached?.controller.abort();
    const controller = new AbortController();
    const result = (async () => {
      try {
        const history = await loadChatHistory(id, controller.signal);
        if (history.space.id !== "" || history.channel.direct !== true)
          throw new Error("Couldn’t open this conversation.");
        return { history };
      } catch (error) {
        if (controller.signal.aborted || (error instanceof ChatHistoryError && [401, 403, 404].includes(error.status)))
          throw error;
        return { historyError: error instanceof Error ? error.message : "Messages are unavailable." };
      }
    })();
    const entry = { expires: Date.now() + 5_000, controller, result };
    entries.delete(id);
    entries.set(id, entry);
    if (entries.size > 4) forget(entries.keys().next().value!);
    void result.catch(() => {
      if (entries.get(id) === entry) forget(id);
    });
    return entry;
  };
  return {
    peek: (id: string) => visited.get(id),
    prefetch(id: string) {
      if (!visited.get(id)?.history) void prepare(id).result.catch(() => undefined);
    },
    take(id: string, signal: AbortSignal): Promise<PreparedDirect> {
      const retained = visited.get(id);
      if (retained?.history) return Promise.resolve(retained);
      const entry = prepare(id);
      entries.delete(id);
      signal.addEventListener("abort", () => entry.controller.abort(), { once: true });
      return entry.result;
    },
    remember(id: string, view: PreparedDirect) {
      visited.delete(id);
      visited.set(id, view);
      if (visited.size > 20) visited.delete(visited.keys().next().value!);
    },
    rememberHistory(history: GeneralChatHistory) {
      // Cleanup must not resurrect a declined or inaccessible conversation.
      // A search window is not a latest-page snapshot: its replay cursor can
      // sit beyond messages that have not been loaded into that window.
      if (history.hasNewer) {
        forget(history.channel.id);
        return;
      }
      if (visited.has(history.channel.id)) visited.set(history.channel.id, { history });
    },
    forget,
    clear() {
      for (const entry of entries.values()) entry.controller.abort();
      entries.clear();
      visited.clear();
    },
  };
}

// Scoped to one mounted Spaces page. Speculation only fetches
// reads: no voice, sockets, identity sessions, or persistent private-data cache.
/** The error for a requested channel that was deleted or revoked. */
export const CHANNEL_GONE = "This channel is no longer accessible.";

export function createSpaceNavigation() {
  const entries = new Map<string, { expires: number; controller: AbortController; result: Promise<PreparedSpace> }>();
  const visited = new Map<string, PreparedSpace>();
  const lastChannel = new Map<string, string>();
  let activeHover: { key: string; controller: AbortController; settled: boolean } | undefined;
  const peek = (spaceId: string, channelId?: string) => {
    if (!channelId) {
      const last = lastChannel.get(spaceId);
      if (last !== undefined) {
        const exact = visited.get(`${spaceId}:${last}`);
        if (exact) return exact;
      }
    }
    const match = [...visited.values()]
      .reverse()
      .find((view) => view.detail.space.id === spaceId && (!channelId || view.channelId === channelId));
    return match;
  };
  const remember = (view: PreparedSpace) => {
    const key = `${view.detail.space.id}:${view.channelId ?? ""}`;
    visited.delete(key);
    visited.set(key, view);
    if (view.channelId && view.detail.channels.find((channel) => channel.id === view.channelId)?.joined !== false) {
      lastChannel.set(view.detail.space.id, view.channelId);
    }
    if (visited.size > 20) visited.delete(visited.keys().next().value!);
  };
  const dropEntry = (key: string) => {
    const entry = entries.get(key);
    if (!entry) return;
    entry.controller.abort();
    entries.delete(key);
    if (activeHover?.controller === entry.controller) activeHover = undefined;
  };
  const forget = (spaceId: string) => {
    for (const key of visited.keys()) if (key.startsWith(`${spaceId}:`)) visited.delete(key);
    for (const key of entries.keys()) if (key.startsWith(`${spaceId}:`)) dropEntry(key);
  };
  // A visit (not a hover prefetch) also starts the channel's unread snapshot,
  // beside its history when it is fetched fresh.
  const prepare = (spaceId: string, channelId?: string, preferredChannelId?: string, visit = false) => {
    const key = `${spaceId}:${channelId ?? ""}`;
    const cached = entries.get(key);
    if (cached && cached.expires > Date.now()) {
      if (visit) {
        if (activeHover?.key === key) activeHover = undefined;
        void cached.result.then(
          (view) => view.channelId && prefetchChannelUnread(view.channelId),
          () => undefined,
        );
      }
      return cached.result;
    }
    if (cached) dropEntry(key);
    if (!visit && activeHover && !activeHover.settled && activeHover.key !== key) {
      dropEntry(activeHover.key);
    }
    const controller = new AbortController();
    const hover = !visit ? { key, controller, settled: false } : undefined;
    if (hover) activeHover = hover;
    const result = (async () => {
      // The landing channel is usually known before the space detail returns
      // (the requested, last visited, or saved landing channel), so its first
      // page is requested beside the detail. It is used only when the detail
      // confirms that channel; otherwise it is dropped.
      const known = peek(spaceId, channelId);
      const remembered = channelId === undefined ? lastChannel.get(spaceId) : undefined;
      const guess = channelId ?? known?.channelId ?? remembered ?? preferredChannelId;
      const head = speculated?.spaceId === spaceId && speculated.expires > Date.now() ? speculated : undefined;
      if (head) speculated = undefined;
      const early =
        guess && known?.history?.channel.id !== guess
          ? {
              channelId: guess,
              history:
                head?.history && head.channelId === guess ? head.history : loadChatHistory(guess, controller.signal),
            }
          : undefined;
      void early?.history.catch(() => undefined);
      const detail = await (head?.detail ?? getSpace(spaceId, controller.signal));
      const previous = peek(spaceId, channelId);
      const requestedChannel =
        channelId ?? previous?.channelId ?? (channelId === undefined ? lastChannel.get(spaceId) : undefined);
      if (requestedChannel !== undefined && !detail.channels.some((channel) => channel.id === requestedChannel)) {
        forget(spaceId);
        lastChannel.delete(spaceId);
        // A link to a channel that is gone must not open another conversation
        // as if it were that one. A remembered channel nobody asked for just
        // falls through to the space's landing channel.
        if (channelId !== undefined) throw new SpacesApiError(404, CHANNEL_GONE);
      }
      const channel =
        detail.channels.find(
          (item) => item.id === requestedChannel && (channelId !== undefined || item.joined !== false),
        ) ??
        detail.channels.find((item) => item.id === preferredChannelId && item.joined !== false) ??
        detail.channels.find((item) => item.joined !== false);
      let history: GeneralChatHistory | undefined;
      let historyError: string | undefined;
      if (visit && channel) prefetchChannelUnread(channel.id);
      try {
        // Visited channels resume live replay from their saved cursor. Keep
        // their messages on screen instead of fetching the first page again.
        history =
          channel && previous?.history?.channel.id === channel.id
            ? previous.history
            : channel
              ? await (early?.channelId === channel.id ? early.history : loadChatHistory(channel.id, controller.signal))
              : undefined;
      } catch (error) {
        if (controller.signal.aborted || (error instanceof ChatHistoryError && [401, 403, 404].includes(error.status)))
          throw error;
        // Messaging being unavailable must not hide space settings/navigation.
        historyError = error instanceof Error ? error.message : "Messages are unavailable.";
      }
      if (history && history.space.id !== detail.space.id) throw new Error("Couldn’t open this space.");
      return { detail, channelId: channel?.id, history, historyError };
    })();
    entries.delete(key);
    entries.set(key, { expires: Date.now() + 5_000, controller, result });
    if (entries.size > 4) dropEntry(entries.keys().next().value!);
    void result.then(
      () => {
        if (hover) hover.settled = true;
      },
      (error) => {
        if (hover) hover.settled = true;
        if (
          (error instanceof SpacesApiError || error instanceof ChatHistoryError) &&
          [401, 403, 404].includes(error.status)
        ) {
          forget(spaceId);
          lastChannel.delete(spaceId);
        }
        if (entries.get(key)?.result === result) entries.delete(key);
      },
    );
    return result;
  };
  return {
    prepare,
    peek,
    remember,
    forget,
    rememberHistory(history: GeneralChatHistory) {
      const key = `${history.space.id}:${history.channel.id}`;
      const view = visited.get(key);
      if (!view) return;
      // A jump window stops short of the live end, so its replay cursor cannot
      // resume live messages on reopen. Drop its cached history just like DMs do.
      if (history.hasNewer) {
        visited.set(key, { ...view, history: undefined, historyError: undefined });
        return;
      }
      // Update in place so an unmounting channel's cleanup snapshot never
      // overwrites the newly opened channel as the space's last-visited one.
      visited.set(key, { ...view, history, historyError: undefined });
    },
    take(spaceId: string, channelId?: string, preferredChannelId?: string, signal?: AbortSignal) {
      const key = `${spaceId}:${channelId ?? ""}`;
      const result = prepare(spaceId, channelId, preferredChannelId, true);
      const entry = entries.get(key);
      // Speculation is single use; visited snapshots live separately. Each
      // return still rechecks space/channel access before trusting metadata.
      entries.delete(key);
      if (signal && entry) {
        const abort = () => entry.controller.abort();
        if (signal.aborted) abort();
        else {
          signal.addEventListener("abort", abort, { once: true });
          void result.finally(() => signal.removeEventListener("abort", abort));
        }
      }
      return result;
    },
    clear() {
      for (const entry of entries.values()) entry.controller.abort();
      entries.clear();
      visited.clear();
      lastChannel.clear();
      activeHover = undefined;
    },
  };
}
