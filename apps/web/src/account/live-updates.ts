import { appGateway } from "../gateway/client.ts";
import { getRememberedAccount, rememberSavedAccount } from "./client.ts";
import { liveUpdate, receiveProfile, withProfile, type SpaceUpdate } from "./profiles.ts";
import { connectDraftSync, receiveServerDraft } from "../chat/drafts.ts";
import {
  listScheduledMessages,
  listServerDrafts,
  notificationSettings,
  putServerDraft,
  setAccountTimeZone,
  type NotificationSettings,
} from "../spaces/client.ts";
import { clearScheduled, deviceTimeZone, loadScheduled, receiveScheduled } from "../chat/scheduled.ts";
import { receiveAccountNotificationSettings } from "../spaces/notifications.ts";

export interface ReadUpdate {
  spaceId?: string;
  channelId: string;
  seq: string;
  threadRootId?: string;
}

export interface LiveUpdateCallbacks {
  onPermissions?: (spaceId: string) => void;
  onDirect?: (conversationId: string) => void;
  onRead?: (update: ReadUpdate) => void;
}

/** Routes one `profiles` event: your own profile updates the signed-in account
 * (as a save would); anyone else's joins the live profile store; a space update
 * goes to `onSpace` and a permission change (`space.permissions`) to
 * `onPermissions`; group DM changes (`direct.updated`) and cross-device read
 * sync (`read.updated`) update the sidebar immediately; your notification
 * settings (Do Not Disturb included) saved on another device update this tab's,
 * and so do drafts. Unknown or malformed events are ignored. */
export function applyLiveUpdate(
  value: unknown,
  onSpace: (space: SpaceUpdate) => void,
  onPermissions?: ((spaceId: string) => void) | LiveUpdateCallbacks,
) {
  const callbacks: LiveUpdateCallbacks =
    typeof onPermissions === "function" ? { onPermissions } : (onPermissions ?? {});
  const event = value as {
    type?: unknown;
    settings?: unknown;
    draft?: unknown;
    scheduled?: unknown;
    spaceId?: unknown;
    conversationId?: unknown;
    channelId?: unknown;
    seq?: unknown;
    threadRootId?: unknown;
  } | null;
  // Something the space shows its members changed (channels, members, roles, grants): reload it.
  if (event?.type === "space.permissions")
    return typeof event.spaceId === "string" && event.spaceId ? callbacks.onPermissions?.(event.spaceId) : undefined;
  if (event?.type === "direct.updated")
    return typeof event.conversationId === "string" && event.conversationId
      ? callbacks.onDirect?.(event.conversationId)
      : undefined;
  if (event?.type === "read.updated") {
    if (typeof event.channelId === "string" && event.channelId && typeof event.seq === "string") {
      callbacks.onRead?.({
        spaceId: typeof event.spaceId === "string" && event.spaceId ? event.spaceId : undefined,
        channelId: event.channelId,
        seq: event.seq,
        threadRootId: typeof event.threadRootId === "string" && event.threadRootId ? event.threadRootId : undefined,
      });
    }
    return;
  }
  if (event?.type === "draft.updated") return receiveServerDraft(event.draft);
  if (event?.type === "scheduled.updated") return receiveScheduled(event.scheduled);
  if (event?.type === "notifications.updated" && event.settings && typeof event.settings === "object")
    return receiveAccountNotificationSettings(
      notificationSettings({ ...(event.settings as NotificationSettings), overrides: [] }),
    );
  const update = liveUpdate(value);
  if (!update) return;
  if (update.type === "space.updated") return onSpace(update.space);
  const account = getRememberedAccount();
  if (account?.id === update.person.id) rememberSavedAccount(withProfile(account, update.person));
  else receiveProfile(update.person);
}

/** Live name, username, picture, space and draft changes while signed in. The
 * gateway re-subscribes after every reconnect; there is no replay, so what the
 * page refetches then is the repair: drafts reload each time the subscription
 * is ready. An older gateway refuses the kind: the error just means live
 * updates are unavailable, and nothing retries or disconnects. */
let reportedZone: string | undefined;
/** Tells the server this device's time zone when it differs from the last report. */
function reportTimeZone() {
  const zone = deviceTimeZone();
  if (!zone || zone === reportedZone) return;
  reportedZone = zone;
  setAccountTimeZone(zone).catch(() => {
    if (reportedZone === zone) reportedZone = undefined;
  });
}

export function watchLiveUpdates(
  onSpace: (space: SpaceUpdate) => void,
  accountId: string,
  onPermissions?: ((spaceId: string) => void) | LiveUpdateCallbacks,
) {
  const drafts = connectDraftSync(accountId, { save: putServerDraft });
  let scheduledLoad = 0;
  const reloadScheduled = async () => {
    const load = ++scheduledLoad;
    try {
      const items = await listScheduledMessages();
      if (load === scheduledLoad) loadScheduled(items);
    } catch {
      /* The next reconnect loads them again. */
    }
  };
  let loading = false;
  let again = false;
  const reloadDrafts = async () => {
    if (loading) {
      again = true;
      return;
    }
    loading = true;
    try {
      drafts.sync.loaded(await listServerDrafts());
    } catch {
      /* The next reconnect loads them again; local drafts are unaffected. */
    } finally {
      loading = false;
    }
    if (again) {
      again = false;
      void reloadDrafts();
    }
  };
  const subscription = appGateway().subscribe(
    { kind: "profiles" },
    {
      event: (value) => {
        if ((value as { type?: unknown } | null)?.type === "resync_required") {
          void reloadDrafts();
          void reloadScheduled();
          return;
        }
        applyLiveUpdate(value, onSpace, onPermissions);
      },
      status: (online) => {
        if (!online) return;
        void reloadDrafts();
        void reloadScheduled();
        reportTimeZone();
      },
      error: () => undefined,
    },
  );
  void subscription.ready.catch(() => undefined);
  // A device that moves (or changes its clock's zone) reports the new one.
  const onVisible = () => document.visibilityState === "visible" && reportTimeZone();
  document.addEventListener("visibilitychange", onVisible);
  return () => {
    subscription.unsubscribe();
    drafts.disconnect();
    document.removeEventListener("visibilitychange", onVisible);
    clearScheduled();
    reportedZone = undefined;
  };
}
