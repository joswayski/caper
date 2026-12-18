import type { Account } from "../account/client.ts";
import type { GeneralChatHistory } from "../chat/types.ts";
import type { DirectConversation, Space, SpaceLimits } from "./client.ts";
import type { PreparedSpace } from "./navigation.ts";

/**
 * The last spaces screen this browser showed, so the next visit draws it at
 * once and refreshes it in the background. One account at a time; signing out
 * or in as someone else drops it. DM messages are never stored; the DM list
 * (people and unread counts) is, so the sidebar doesn't grow after drawing.
 */
export interface StartupSnapshot {
  version: 1;
  account: Account;
  spaceList: { spaces: Space[]; invitations?: Space[]; limits: SpaceLimits };
  view: PreparedSpace;
  directs?: DirectConversation[];
}

const KEY = "caper:startup";
/** Enough to fill a tall window; older rows load from the server. */
const MESSAGE_LIMIT = 60;

export function readStartup(): StartupSnapshot | undefined {
  try {
    const value = JSON.parse(localStorage.getItem(KEY) ?? "null") as StartupSnapshot | null;
    if (value?.version === 1 && value.account?.id && value.spaceList?.spaces && value.view?.detail) return value;
  } catch {
    /* Missing, corrupt or unavailable storage loads normally. */
  }
  return undefined;
}

export function saveStartup(
  account: Account,
  spaceList: StartupSnapshot["spaceList"],
  view: PreparedSpace,
  directs?: DirectConversation[],
) {
  const history = view.history;
  // Only a space channel's latest page: never a DM or a jumped-to middle window.
  if (!history || history.channel.direct || history.hasNewer || history.channel.id !== view.channelId) return;
  const trimmed: GeneralChatHistory = {
    ...history,
    messages: history.messages.slice(-MESSAGE_LIMIT),
    hasMore: history.hasMore || history.messages.length > MESSAGE_LIMIT,
  };
  const snapshot: StartupSnapshot = {
    version: 1,
    account,
    spaceList,
    view: { detail: view.detail, channelId: view.channelId, history: trimmed },
    directs,
  };
  try {
    localStorage.setItem(KEY, JSON.stringify(snapshot));
  } catch {
    /* Storage is optional. */
  }
}

/** Drops the snapshot unless it belongs to `accountId`. */
export function forgetStartup(accountId?: string) {
  try {
    if (!accountId || readStartup()?.account.id !== accountId) localStorage.removeItem(KEY);
  } catch {
    /* Storage is optional. */
  }
}

let pendingStartupDirects: Promise<DirectConversation[] | undefined> | undefined;

/** Shares an in-flight DM list started by the route loader so Spaces can hydrate without re-fetching. */
export function trackStartupDirects(promise: Promise<DirectConversation[] | undefined>) {
  pendingStartupDirects = promise;
  void promise.finally(() => {
    if (pendingStartupDirects === promise) pendingStartupDirects = undefined;
  });
}

export function takeStartupDirects(): Promise<DirectConversation[] | undefined> | undefined {
  const promise = pendingStartupDirects;
  pendingStartupDirects = undefined;
  return promise;
}
