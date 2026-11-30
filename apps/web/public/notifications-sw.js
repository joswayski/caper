// Web Push alerts while no Caper tab is open, Reply and Mark as read on
// Caper's browser notifications, and opening a conversation from one. There is
// no fetch handler: this worker never sits between the page and the network,
// and it caches nothing.
"use strict";

const MESSAGE = /^[A-Za-z0-9]{15}$/;
const ID = /^[A-Za-z0-9]{12}$/;
const CONSENT = ["space.invitation", "channel.invitation", "direct.request", "voice.started"];

/** Where a notification opens; mirrors `notificationLocation` in browser-notifications.ts. */
function locationOf(event) {
  const kind = event.kind;
  if (kind === "voice.started") {
    if (ID.test(event.spaceId ?? "") && ID.test(event.channelId ?? "") && !event.conversationId)
      return `/spaces?space=${event.spaceId}&channel=${event.channelId}`;
    if (ID.test(event.conversationId ?? "") && !event.spaceId && !event.channelId) return `/spaces?dm=${event.conversationId}`;
    return;
  }
  const visit = event.conversationId ?? event.channelId;
  if (kind === "feedback" && ID.test(visit ?? "") && MESSAGE.test(event.messageId ?? "")) {
    const root = MESSAGE.test(event.threadRootId ?? "") ? event.threadRootId : event.messageId;
    return `/spaces?feedback=${visit}&message=${event.messageId}&thread=${root}`;
  }
  if (kind === "direct.request")
    return ID.test(event.conversationId ?? "") && !event.spaceId && !event.channelId
      ? `/spaces?dm=${event.conversationId}`
      : undefined;
  if (kind === "space.invitation")
    return ID.test(event.spaceId ?? "") && !event.channelId && !event.conversationId
      ? `/spaces?space=${event.spaceId}`
      : undefined;
  if (kind === "channel.invitation")
    return ID.test(event.spaceId ?? "") && ID.test(event.channelId ?? "") && !event.conversationId
      ? `/spaces?space=${event.spaceId}&invite=${event.channelId}`
      : undefined;
  if (ID.test(event.conversationId ?? "")) return `/spaces?dm=${event.conversationId}`;
  if (ID.test(event.spaceId ?? "") && ID.test(event.channelId ?? ""))
    return `/spaces?space=${event.spaceId}&channel=${event.channelId}`;
}

/** The same tag an open tab would use, so the two never stack. */
function tagOf(event) {
  if (!ID.test(event.accountId ?? "")) return;
  if (CONSENT.includes(event.kind)) {
    if (!/^[1-9][0-9]*$/.test(event.notificationId ?? "")) return;
    const prefix = event.kind === "voice.started" ? "voice" : event.kind === "direct.request" ? "request" : "invitation";
    return `caper:${event.accountId}:${prefix}:${event.notificationId}`;
  }
  const id = event.kind === "message.deleted" ? event.deletedMessageId : event.messageId;
  return MESSAGE.test(id ?? "") ? `caper:${event.accountId}:${id}` : undefined;
}

/** A Web Push from the API (docs/notifications.md, "Web Push"). */
async function push(event) {
  let data;
  try {
    data = event.data?.json();
  } catch {
    return;
  }
  const tag = data && typeof data === "object" ? tagOf(data) : undefined;
  if (!tag || typeof data.title !== "string" || typeof data.body !== "string") return;
  const shown = await self.registration.getNotifications({ tag });
  if (data.kind === "message.deleted") {
    // Replaced in place, quietly, like iPhone; nothing new appears if it was dismissed.
    for (const notification of shown)
      await self.registration.showNotification(notification.title, {
        body: "This message was deleted.",
        tag,
        icon: notification.icon,
        silent: true,
        data: { location: notification.data?.location },
      });
    return;
  }
  // An open tab already showed it.
  if (shown.length) return;
  const location = locationOf(data);
  if (!location) return;
  const avatar = data.senderAvatarId;
  const message = !CONSENT.includes(data.kind) && MESSAGE.test(data.messageId ?? "");
  await self.registration.showNotification(data.title, {
    body: data.body,
    tag,
    icon: Number.isInteger(avatar) && avatar >= 0 && avatar <= 799 ? `/images/avatars/v3/${avatar}.svg` : undefined,
    ...(typeof data.attachmentUrl === "string" && data.attachmentUrl.startsWith("https://")
      ? { image: data.attachmentUrl }
      : {}),
    data: { location, messageId: message ? data.messageId : undefined, accountId: data.accountId },
    ...(message && "actions" in Notification.prototype
      ? {
          actions: [
            { action: "reply", type: "text", title: "Reply", placeholder: "Reply" },
            { action: "read", title: "Mark as read" },
          ],
        }
      : {}),
  });
}

/** Only the account that showed the notification may act on it. */
async function signedIn(accountId) {
  const response = await fetch("/api/account/me", { credentials: "same-origin", cache: "no-store" });
  if (!response.ok) return false;
  const account = await response.json().catch(() => null);
  return account?.id === accountId;
}

async function act(path, body) {
  const request = () =>
    fetch(path, {
      method: "POST",
      credentials: "same-origin",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body ?? {}),
    });
  // One retry for a dropped connection; the reply's client ID makes it safe.
  const response = await request().catch(() => request());
  if (!response.ok) throw new Error(String(response.status));
}

async function windows() {
  return self.clients.matchAll({ type: "window", includeUncontrolled: true });
}

/** One tab shows the conversation in place (keeping a call and drafts); with none open, a new one loads it. */
async function open(location) {
  const all = await windows();
  const chosen = all.find((client) => client.visibilityState === "visible") ?? all[0];
  if (!chosen) return self.clients.openWindow(location);
  chosen.postMessage({ type: "caper.notification.open", location });
  return chosen.focus();
}

async function handle(event) {
  const notification = event.notification;
  const data = notification.data ?? {};
  notification.close();
  const action = event.action;
  if (action !== "reply" && action !== "read") return open(data.location);
  if (typeof data.messageId !== "string" || !MESSAGE.test(data.messageId)) return open(data.location);
  const reply = typeof event.reply === "string" ? event.reply.trim() : "";
  // Browsers without inline replies send the Reply button with no text: open the conversation instead.
  if (action === "reply" && !reply) return open(data.location);
  try {
    if (!(await signedIn(data.accountId))) return open(data.location);
    const base = `/api/notifications/messages/${data.messageId}`;
    if (action === "read") await act(`${base}/read`);
    else await act(`${base}/reply`, { clientMessageId: crypto.randomUUID(), text: reply });
    // Open tabs refresh unread counts.
    for (const client of await windows()) client.postMessage({ type: "caper.notification.acted" });
  } catch {
    if (action === "reply")
      await self.registration.showNotification(notification.title, {
        body: `Couldn’t send “${reply}”. Open Caper to try again.`,
        tag: `${notification.tag}:failed`,
        icon: notification.icon,
        data: { location: data.location },
      });
  }
}

self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil(self.clients.claim()));
self.addEventListener("notificationclick", (event) => event.waitUntil(handle(event)));
self.addEventListener("push", (event) => event.waitUntil(push(event)));
