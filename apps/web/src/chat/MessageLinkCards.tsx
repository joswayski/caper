import { createContext, memo, useContext, useEffect, useState } from "react";
import { Link, Lock } from "lucide-react";
import { linkSegments } from "./links.ts";
import { messageLink, type MessageLink } from "./message-links.ts";
import { isChatMessage, type ChatMessage } from "./types.ts";
import { OriginalMessage } from "./Forwarding.tsx";
import { MessageEmbeds } from "./Embeds.tsx";
import { embedsOf } from "./embeds.ts";

/** Opens a linked message in place (Spaces supplies it); without it, links open as pages. */
export const MessageLinkContext = createContext<((link: MessageLink) => void) | undefined>(undefined);
export function useOpenMessageLink() {
  return useContext(MessageLinkContext);
}

export interface ResolvedMessageLink {
  spaceId: string | null;
  message: ChatMessage;
}

/** The API answers 404 alike for no access, signed out and unknown: `null` here. */
export async function resolveMessageLink(link: MessageLink, signal?: AbortSignal) {
  const response = await fetch(
    `/api/chat/message-links/${encodeURIComponent(link.channel)}/${encodeURIComponent(link.message)}`,
    {
      cache: "no-store",
      signal: AbortSignal.any([signal ?? new AbortController().signal, AbortSignal.timeout(10_000)]),
    },
  );
  if (response.status === 404 || response.status === 401 || response.status === 403) return null;
  if (!response.ok) throw new Error("Couldn’t load that message.");
  const data = (await response.json()) as ResolvedMessageLink;
  if (!data || !isChatMessage(data.message) || !(data.spaceId === null || typeof data.spaceId === "string"))
    throw new Error("Couldn’t load that message.");
  return data;
}

/** Cards refresh this often while shown, so edits, reactions and deletions follow the original. */
const REFRESH_MS = 30_000;
const MAX_LINK_CACHE = 128;
const cache = new Map<
  string,
  { at: number; value: Promise<ResolvedMessageLink | null>; settled?: ResolvedMessageLink | null; hasSettled?: boolean }
>();
function cached(link: MessageLink) {
  const key = `${link.channel}/${link.message}`;
  const hit = cache.get(key);
  if (hit && Date.now() - hit.at < REFRESH_MS) return hit.value;
  if (hit) cache.delete(key);
  else if (cache.size >= MAX_LINK_CACHE) {
    const oldest = cache.keys().next().value;
    if (oldest !== undefined) cache.delete(oldest);
  }
  const value = resolveMessageLink(link);
  const entry: {
    at: number;
    value: Promise<ResolvedMessageLink | null>;
    settled?: ResolvedMessageLink | null;
    hasSettled?: boolean;
  } = { at: Date.now(), value };
  cache.set(key, entry);
  value.then(
    (resolved) => {
      entry.settled = resolved;
      entry.hasSettled = true;
    },
    () => {
      // A failure is retried on the next refresh rather than remembered.
      if (cache.get(key)?.value === value) cache.delete(key);
    },
  );
  return value;
}

function settledCached(link: MessageLink): { value?: ResolvedMessageLink | null } {
  const hit = cache.get(`${link.channel}/${link.message}`);
  if (hit && hit.hasSettled && Date.now() - hit.at < REFRESH_MS) return { value: hit.settled };
  return {};
}

/** Pre-resolves message links in recent messages before the conversation mounts. */
export async function preloadMessageLinks(messages: Pick<ChatMessage, "content" | "deletedAt">[]) {
  const links: MessageLink[] = [];
  const seen = new Set<string>();
  for (const message of messages) {
    if (message.deletedAt) continue;
    for (const link of messageLinksIn(message.content.text)) {
      const key = `${link.channel}/${link.message}`;
      if (seen.has(key)) continue;
      seen.add(key);
      links.push(link);
    }
  }
  if (!links.length) return;
  await Promise.allSettled(links.slice(0, 10).map((link) => cached(link)));
}

/** The distinct message links in a message's text, up to five like link previews. */
export function messageLinksIn(text: string) {
  if (!text.includes("/m/")) return [];
  const found: MessageLink[] = [];
  for (const segment of linkSegments(text)) {
    const link = segment.href ? messageLink(segment.href) : undefined;
    if (link && !found.some((item) => item.message === link.message)) found.push(link);
    if (found.length === 5) break;
  }
  return found;
}

const sameResolved = (a: ResolvedMessageLink | null | undefined, b: ResolvedMessageLink | null) => {
  if (a === b) return true;
  if (!a || !b) return false;
  return a.spaceId === b.spaceId && JSON.stringify(a.message) === JSON.stringify(b.message);
};

const cardRefreshers = new Set<() => void>();
let cardRefreshTimer: ReturnType<typeof setInterval> | undefined;

function runCardRefreshes() {
  if (document.visibilityState !== "visible") return;
  for (const load of cardRefreshers) load();
}

function runFocusedCardRefreshes() {
  if (document.hasFocus()) runCardRefreshes();
}

function syncCardRefreshTimer(refreshNow = false) {
  const focused = document.visibilityState === "visible" && document.hasFocus();
  if (focused && cardRefreshers.size > 0) {
    if (refreshNow) runCardRefreshes();
    cardRefreshTimer ??= setInterval(runFocusedCardRefreshes, REFRESH_MS);
  } else if (cardRefreshTimer !== undefined) {
    clearInterval(cardRefreshTimer);
    cardRefreshTimer = undefined;
  }
}

function onCardFocusOrVisibility() {
  if (document.visibilityState === "visible") runCardRefreshes();
  syncCardRefreshTimer(false);
}

function onCardBlur() {
  syncCardRefreshTimer(false);
}

function subscribeCardRefresh(load: () => void) {
  const first = cardRefreshers.size === 0;
  cardRefreshers.add(load);
  if (first) {
    // Refresh only while someone is using the window: one left open in the
    // background catches up when it is focused again.
    syncCardRefreshTimer(false);
    document.addEventListener("visibilitychange", onCardFocusOrVisibility);
    window.addEventListener("focus", onCardFocusOrVisibility);
    window.addEventListener("blur", onCardBlur);
  }
  return () => {
    cardRefreshers.delete(load);
    if (cardRefreshers.size === 0) {
      if (cardRefreshTimer !== undefined) clearInterval(cardRefreshTimer);
      cardRefreshTimer = undefined;
      document.removeEventListener("visibilitychange", onCardFocusOrVisibility);
      window.removeEventListener("focus", onCardFocusOrVisibility);
      window.removeEventListener("blur", onCardBlur);
    }
  };
}

function MessageLinkCard({ link, href }: { link: MessageLink; href: string }) {
  const open = useOpenMessageLink();
  const [state, setState] = useState<{ value?: ResolvedMessageLink | null; failed?: boolean }>(() =>
    settledCached(link),
  );
  useEffect(() => {
    let cancelled = false;
    const load = () => {
      if (document.visibilityState !== "visible") return;
      cached(link).then(
        (value) => !cancelled && setState((current) => (sameResolved(current.value, value) ? current : { value })),
        () => !cancelled && setState((current) => (current.value === undefined ? { failed: true } : current)),
      );
    };
    load();
    const unsubscribe = subscribeCardRefresh(load);
    return () => {
      cancelled = true;
      unsubscribe();
    };
  }, [link.channel, link.message]);
  // Loading and failures keep the plain link above; no card claims anything yet.
  if (state.value === undefined) return null;
  if (state.value === null)
    return (
      <a className="chat-message-link-locked" href={href} onClick={(event) => event.stopPropagation()}>
        <Lock size={12} aria-hidden="true" />
        Message you can’t view
      </a>
    );
  const original = state.value.message;
  return (
    <div className="chat-forward-card chat-message-link-card">
      <small className="chat-forward-label">
        <Link size={12} aria-hidden="true" />
        Linked message
      </small>
      {original.deletedAt ? (
        <p className="chat-forward-unavailable">This message was deleted.</p>
      ) : (
        <>
          <OriginalMessage message={original} />
          <MessageEmbeds embeds={embedsOf(original)} />
        </>
      )}
      <button
        type="button"
        onClick={(event) => {
          event.stopPropagation();
          if (open) open(link);
          else window.location.assign(href);
        }}
      >
        Jump to message
      </button>
    </div>
  );
}

/** Cards for the message links in `text`, below the message like link previews. */
export const MessageLinkCards = memo(function MessageLinkCards({ text }: { text: string }) {
  const links = messageLinksIn(text);
  if (!links.length) return null;
  return links.map((link) => (
    <MessageLinkCard key={link.message} link={link} href={`/m/${link.channel}/${link.message}`} />
  ));
});
