import type { TypingStatus } from "../chat/types.ts";
import type { PersonPicture, SpaceIcon } from "../account/pictures.ts";
import type { CustomEmoji } from "../chat/custom-emoji.ts";
import { serverDraft, type DraftSave, type ServerDraft } from "../chat/draft-sync.ts";
import { conversationTimeZones, scheduledMessage, type ScheduledMessage } from "../chat/scheduled.ts";
import { observeProfiles, profileRevision } from "../account/profiles.ts";
import { unreadChanged, unreadChanges } from "../account/app-badge";
import { directMessageErrors } from "./direct-errors.ts";
import { hasHiddenNameCharacters } from "../names.ts";

/** `iconAsset`/`iconUrl`: the owner's custom icon; absent, the space shows its initial. */
export interface Space extends SpaceIcon {
  id: string;
  name: string;
  ownerId: string;
  inviter?: { username: string; displayName: string };
  demo?: boolean;
  /** The official Caper space, shown with an Official badge. */
  official?: boolean;
  /** The viewer's space permission bits (decimal string); older servers and `space.updated` omit it. */
  permissions?: string;
}

export interface Channel {
  id: string;
  spaceId: string;
  name: string;
  private: boolean;
  joined?: boolean;
  /** The category the sidebar lists this channel under; absent for none. */
  categoryId?: string;
  /** The viewer's channel permission bits (decimal string); older servers omit it. */
  permissions?: string;
}

/** A space role. `color` is an RGB integer; `@everyone` has `everyone` and position 0. */
export interface Role {
  id: string;
  name: string;
  color: number | null;
  position: number;
  permissions: string;
  everyone: boolean;
}

/** A channel permission overwrite for a role (`@everyone` included) or one member. */
export interface PermissionOverwrite {
  type: "role" | "member";
  id: string;
  allow: string;
  deny: string;
  name: string;
}

export interface AuditEntry {
  id: string;
  action: string;
  actor: { id: string; username: string; displayName: string };
  targetId: string | null;
  targetName: string | null;
  channelId?: string | null;
  channelName?: string | null;
  changes: { key: string; old: unknown; new: unknown }[];
  createdAt: string;
}

export interface AuditLogFilter {
  before?: string;
  action?: string;
  actorId?: string;
  channelId?: string;
}

/** An owner-named group of channels, titled with an optional emoji. */
export interface ChannelCategory {
  id: string;
  name: string;
  emoji?: string;
}

export interface ChannelInvitation {
  channel: Channel;
  inviter: { username: string; displayName: string };
}

export interface Member extends PersonPicture {
  id: string;
  avatarId?: number | null;
  username: string;
  displayName: string;
  owner: boolean;
  admin?: boolean;
  /** The member's roles, never `@everyone`; older servers omit it. */
  roleIds?: string[];
}

/** `team`: the Caper account, whose DM goes to the feedback team. */
export type DirectPeer = PersonPicture & {
  id: string;
  username: string;
  displayName: string;
  avatarId?: number;
  team?: boolean;
  admin?: boolean;
};

/** A group DM: up to ten people, listed in the order they joined. */
export interface DirectGroup {
  /** Null shows `title`, the other members' names. */
  name: string | null;
  title: string;
  ownerId: string;
  members: Person[];
}

/** Groups hold up to ten people, the caller included. */
export const GROUP_MEMBER_LIMIT = 10;

/** A two-person DM (or your notes) has `peer`; a group DM has `group`. */
export type DirectConversation = DirectConversationBase &
  ({ peer: DirectPeer; group?: undefined } | { group: DirectGroup; peer?: undefined });

/** A two-person DM or your notes. */
export type PairConversation = Extract<DirectConversation, { peer: DirectPeer }>;

interface DirectConversationBase {
  id: string;
  lastSeq: string;
  readSeq: string;
  /** Incoming main-timeline messages, not stream events. Older servers omit it. */
  unreadCount?: number;
  /** Older servers omit it: treat as accepted. */
  status?: "accepted" | "outgoing" | "incoming";
  /** You blocked the peer. The other side is never told. */
  blocked?: boolean;
}

/** `incoming` is a message request for you; `outgoing` waits for the other person. */
export function directStatus(conversation: DirectConversation) {
  return conversation.status ?? "accepted";
}

/** Requests for you never count as unread. */
export function directUnread(conversation: DirectConversation) {
  return (
    directStatus(conversation) !== "incoming" &&
    !conversation.blocked &&
    BigInt(conversation.lastSeq) > BigInt(conversation.readSeq) &&
    (conversation.unreadCount === undefined || conversation.unreadCount > 0)
  );
}

/** People sharing a space or DM with you, for `@` suggestions in DMs. */
export interface Person extends PersonPicture {
  id: string;
  username: string;
  displayName: string;
  avatarId?: number | null;
  admin?: boolean;
}

/** People in a response refresh live profile updates they postdate: there is no
 * replay after a gateway reconnect, so refetched lists are the repair. */
function withPeople<T>(response: Promise<T>, people: (value: T) => Iterable<Person | Member>): Promise<T> {
  const since = profileRevision();
  return response.then((value) => {
    observeProfiles(people(value), since);
    return value;
  });
}

export function listPeople() {
  return withPeople(request<{ people: Person[] }>("/api/people"), (value) => value.people);
}

export function listDirectConversations() {
  return withPeople(request<{ conversations: DirectConversation[] }>("/api/dms?groups=1"), (value) =>
    value.conversations.flatMap((conversation) =>
      conversation.group ? conversation.group.members : [conversation.peer],
    ),
  );
}

/** Your personal notes: the pair whose other side is you. */
export function isSelfDirect(conversation: DirectConversation, accountId: string | undefined) {
  return !!accountId && conversation.peer?.id === accountId;
}

/** The existing group whose current members are exactly these accounts. */
export function groupWith(conversations: DirectConversation[], accountIds: string[]) {
  const wanted = [...new Set(accountIds)].sort().join(",");
  return conversations.find(
    (conversation) =>
      conversation.group &&
      conversation.group.members
        .map((member) => member.id)
        .sort()
        .join(",") === wanted,
  );
}

/** What a DM is called: the peer's name, or the group's. */
export function directTitle(conversation: DirectConversation) {
  return conversation.group ? conversation.group.title : conversation.peer.displayName;
}

/** Starts a group, or reopens one with exactly these people unless `separate`. */
export function createGroupConversation(usernames: string[], separate = false) {
  return request<DirectConversation & { reused?: boolean }>("/api/dms/groups", {
    method: "POST",
    body: JSON.stringify({ usernames, new: separate }),
  });
}

/** An empty name shows the members' names again. */
export function renameGroup(id: string, name: string) {
  return request<DirectConversation>(`/api/dms/${pathId(id)}/group`, {
    method: "PATCH",
    body: JSON.stringify({ name: name.trim() || null }),
  });
}

export function addGroupMembers(id: string, usernames: string[]) {
  return request<DirectConversation>(`/api/dms/${pathId(id)}/members`, {
    method: "POST",
    body: JSON.stringify({ usernames }),
  });
}

/** Your own account ID leaves the group; the owner may remove anyone else. */
export function removeGroupMember(id: string, accountId: string) {
  return request<void>(`/api/dms/${pathId(id)}/members/${pathId(accountId)}`, { method: "DELETE" });
}

export function lookupDirectPerson(username: string) {
  return withPeople(
    request<Person>("/api/dms/lookup", {
      method: "POST",
      body: JSON.stringify({ username: username.trim() }),
    }),
    (person) => [person],
  );
}

export function createDirectConversation(username: string) {
  return request<PairConversation>("/api/dms", {
    method: "POST",
    body: JSON.stringify({ username: username.trim() }),
  });
}

/**
 * `markUnread` sets the position to `seq` even when that moves it back (Mark
 * unread). Callers announce `unreadChanged` when the read can change counts.
 */
export async function readDirectConversation(id: string, seq: string, markUnread = false) {
  await request<void>(`/api/dms/${pathId(id)}/read`, {
    method: "POST",
    body: JSON.stringify(markUnread ? { seq, markUnread } : { seq }),
  });
}

/** One `@feedback`, for the team's inbox. Replies belong in `threadRootId` (the message itself when top-level). */
export interface FeedbackReport {
  id: string;
  messageId: string;
  threadRootId: string;
  createdAt: string;
  text: string;
  attachments: number;
  reporter: Person;
  channel: { id: string; name: string; direct: boolean };
  space: { id: string; name: string } | null;
  replyCount: number;
  /** The newest message in its thread is the team's. */
  answered: boolean;
  archived?: boolean;
}

export function listFeedback(before?: string, archived = false) {
  const query = new URLSearchParams();
  if (before) query.set("before", before);
  if (archived) query.set("archived", "true");
  return request<FeedbackPage>(`/api/feedback${query.size ? `?${query}` : ""}`);
}

export interface FeedbackPage {
  reports: FeedbackReport[];
  cursor: string | null;
}

/**
 * A background refresh of the newest page. Older pages the team already loaded
 * with "Show more" stay below it instead of vanishing on every poll.
 */
export function refreshedFeedback(current: FeedbackPage | undefined, page: FeedbackPage): FeedbackPage {
  if (!current || !page.cursor) return page;
  const last = page.reports.at(-1);
  const index = last ? current.reports.findIndex((report) => report.id === last.id) : -1;
  if (index < 0) return page;
  const ids = new Set(page.reports.map((report) => report.id));
  const older = current.reports.slice(index + 1).filter((report) => !ids.has(report.id));
  return older.length ? { reports: [...page.reports, ...older], cursor: current.cursor } : page;
}

/** Hides a reported thread from the whole team's inbox, or brings it back. */
export function archiveFeedback(channelId: string, threadRootId: string, archived: boolean) {
  return request<void>("/api/feedback/archive", {
    method: "PUT",
    body: JSON.stringify({ channelId, threadRootId, archived }),
  });
}

export interface UnreadSpace {
  id: string;
  channels: { id: string; lastSeq: string; readSeq?: string; unreadCount?: number; mentionCount?: number }[];
}

type UnreadSnapshot = Promise<{ spaces: UnreadSpace[]; feedbackWaiting?: number; badgeCount?: number }>;
let latestUnread: { started: number; changes: number; result: UnreadSnapshot } | undefined;

export function listUnreadSpaces() {
  const result: UnreadSnapshot = request("/api/spaces/unread");
  const latest = { started: Date.now(), changes: unreadChanges(), result };
  latestUnread = latest;
  result.catch(() => {
    if (latestUnread === latest) latestUnread = undefined;
  });
  return result;
}

/**
 * For the page's first snapshot: the one a channel visit started moments ago,
 * unless a read was acknowledged since. Otherwise a fresh read. Loading a page
 * would otherwise run the same query twice within a few hundred milliseconds.
 */
export function startingUnreadSpaces() {
  const latest = latestUnread;
  return latest && latest.changes === unreadChanges() && Date.now() - latest.started < 5_000
    ? latest.result
    : listUnreadSpaces();
}

let unreadPrefetch: { channelId: string; expires: number; result: ReturnType<typeof listUnreadSpaces> } | undefined;

/** Starts a channel visit's unread snapshot beside its history instead of after it. */
export function prefetchChannelUnread(channelId: string) {
  const result = listUnreadSpaces();
  result.catch(() => undefined);
  unreadPrefetch = { channelId, expires: Date.now() + 5_000, result };
}

/** The prefetched snapshot for this channel, used once, or a fresh read. */
export function takeChannelUnread(channelId: string) {
  const prefetched = unreadPrefetch;
  if (prefetched?.channelId !== channelId || prefetched.expires <= Date.now()) return listUnreadSpaces();
  unreadPrefetch = undefined;
  return prefetched.result;
}

export type InboxFilter = "all" | "dms" | "mentions" | "threads" | "reactions" | "invitations";

export interface InboxItem {
  id: string;
  kind: "message" | "mention" | "reply" | "reaction" | "direct.request" | "space.invitation" | "channel.invitation";
  actorId: string;
  actorName: string;
  avatarId: number | null;
  body: string;
  createdAt: string;
  unread: boolean;
  spaceId: string | null;
  spaceName: string | null;
  channelId: string | null;
  channelName: string | null;
  conversationId: string | null;
  messageId: string | null;
  threadRootId: string | null;
  emoji: string | null;
  /** The reaction's custom emoji, when `emoji` is `custom:{id}`. */
  customEmoji?: CustomEmoji | null;
}

export function listInbox(filter: InboxFilter, unread: boolean, cursor?: string) {
  const query = new URLSearchParams({ filter, unread: String(unread) });
  if (cursor) query.set("cursor", cursor);
  return request<{ items: InboxItem[]; unreadCount: number; nextCursor: string | null }>(
    `/api/notifications/inbox?${query}`,
    { signal: AbortSignal.timeout(10_000) },
  );
}

export async function readInbox(ids: string[]) {
  const result = await request<{ unreadCount: number }>("/api/notifications/inbox/read", {
    method: "POST",
    body: JSON.stringify({ ids }),
    signal: AbortSignal.timeout(10_000),
  });
  unreadChanged();
  return result;
}

/**
 * `markUnread` sets the position to `seq` even when that moves it back (Mark
 * unread). Callers announce `unreadChanged` when the read can change counts.
 */
export async function readChannel(spaceId: string, channelId: string, seq: string, markUnread = false) {
  await request<void>(`/api/spaces/${pathId(spaceId)}/channels/${pathId(channelId)}/read`, {
    method: "POST",
    body: JSON.stringify(markUnread ? { seq, markUnread } : { seq }),
  });
}

export function readSpace(spaceId: string) {
  return request<{ channels: { id: string; seq: string }[] }>(`/api/spaces/${pathId(spaceId)}/read`, {
    method: "POST",
  });
}

export function acceptDirectRequest(id: string) {
  return request<PairConversation>(`/api/dms/${pathId(id)}/accept`, { method: "POST" });
}

export function declineDirectRequest(id: string) {
  return request<void>(`/api/dms/${pathId(id)}/decline`, { method: "POST" });
}

export interface BlockedAccount extends PersonPicture {
  id: string;
  username: string;
  displayName: string;
  avatarId?: number;
}

export function listBlocks() {
  return request<{ blocks: BlockedAccount[] }>("/api/blocks");
}

export function blockAccount(id: string) {
  return request<void>(`/api/blocks/${pathId(id)}`, { method: "PUT" });
}

export function unblockAccount(id: string) {
  return request<void>(`/api/blocks/${pathId(id)}`, { method: "DELETE" });
}

/** Who can start a DM with you: anyone (as a request), people in your spaces, or no one new. */
export type DirectPrivacy = "anyone" | "spaces" | "nobody";

export function getDirectPrivacy() {
  return request<{ directMessages: DirectPrivacy }>("/api/account/privacy");
}

export function setDirectPrivacy(directMessages: DirectPrivacy) {
  return request<{ directMessages: DirectPrivacy }>("/api/account/privacy", {
    method: "PUT",
    body: JSON.stringify({ directMessages }),
  });
}

export function getTypingStatus() {
  return request<TypingStatus>("/api/account/typing-status");
}

export function setTypingStatus(status: TypingStatus) {
  return request<TypingStatus>("/api/account/typing-status", {
    method: "PUT",
    body: JSON.stringify(status),
  });
}

/** `mentions` reads as "Only @mentions and DMs" at the account level. */
export type NotificationLevel = "all" | "mentions" | "nothing";
/** When phone push is sent; phones only, web leaves it alone. */
export type MobileNotifications = "whenInactive" | "always";
/** An RFC 3339 UTC timestamp, `forever`, or null (not muted). */
export type MutedUntil = string | null;

/** A space (`spaceId`), channel (`spaceId` + `channelId`) or DM (`conversationId`) override. */
export interface NotificationOverride {
  spaceId?: string;
  channelId?: string;
  conversationId?: string;
  /** null inherits; a DM only uses `nothing` (notifications off). */
  level: NotificationLevel | null;
  mutedUntil: MutedUntil;
  voiceStarted?: boolean | null;
  /** Spaces only: the channel list leaves out the space's muted channels. */
  hideMutedChannels?: boolean | null;
}

export interface NotificationSettings {
  level: NotificationLevel;
  mobile: MobileNotifications;
  voiceStarted: boolean;
  /** Do Not Disturb: `forever`, a UTC time, or null when off. */
  pausedUntil: MutedUntil;
  /** The status everyone else sees: `online` follows activity, `invisible` shows offline. */
  presence: ChosenPresence;
  overrides: NotificationOverride[];
}

export type ChosenPresence = "online" | "idle" | "invisible";

/** A missing key leaves that field unchanged; null resets it. */
export interface NotificationChange {
  level?: NotificationLevel | null;
  mutedUntil?: MutedUntil;
  voiceStarted?: boolean | null;
  hideMutedChannels?: boolean | null;
}

// Clients read an unknown future level as `mentions`.
function notificationLevel(value: unknown): NotificationLevel {
  return value === "all" || value === "nothing" ? value : "mentions";
}

function notificationOverride(value: NotificationOverride): NotificationOverride {
  return {
    ...value,
    level: value.level == null ? null : notificationLevel(value.level),
    mutedUntil: value.mutedUntil ?? null,
  };
}

export function notificationSettings(value: NotificationSettings): NotificationSettings {
  return {
    level: notificationLevel(value.level),
    voiceStarted: value.voiceStarted !== false,
    mobile: value.mobile === "always" ? "always" : "whenInactive",
    pausedUntil: typeof value.pausedUntil === "string" ? value.pausedUntil : null,
    presence: value.presence === "idle" || value.presence === "invisible" ? value.presence : "online",
    overrides: (value.overrides ?? []).map(notificationOverride),
  };
}

export async function getNotificationSettings() {
  return notificationSettings(await request<NotificationSettings>("/api/notifications/settings"));
}

export async function updateNotificationSettings(change: {
  level?: NotificationLevel;
  mobile?: MobileNotifications;
  voiceStarted?: boolean;
  pausedUntil?: MutedUntil;
  presence?: ChosenPresence;
}) {
  return notificationSettings(
    await request<NotificationSettings>("/api/notifications/settings", { method: "PUT", body: JSON.stringify(change) }),
  );
}

/** The account's synced drafts, newest first, cleared ones included. Malformed rows are skipped. */
export async function listServerDrafts(): Promise<ServerDraft[]> {
  const body = await request<{ drafts?: unknown }>("/api/drafts", { signal: AbortSignal.timeout(10_000) });
  return Array.isArray(body.drafts) ? body.drafts.flatMap((value) => serverDraft(value) ?? []) : [];
}

/** Saves a draft's text and, when given, its files (empty text and no files
 * clears it) and returns the saved draft. */
export async function putServerDraft({ threadRootId, ...draft }: DraftSave) {
  const saved = serverDraft(
    await request<unknown>("/api/drafts", {
      method: "PUT",
      body: JSON.stringify({ ...draft, ...(threadRootId ? { threadRootId } : {}) }),
      signal: AbortSignal.timeout(10_000),
    }),
  );
  if (!saved) throw new Error("The saved draft was not understood.");
  return saved;
}

const SCHEDULED_ID = /^[A-Za-z0-9]{1,32}$/;
function scheduledPath(id: string) {
  if (!SCHEDULED_ID.test(id)) throw new Error("Invalid scheduled message ID.");
  return `/api/scheduled-messages/${encodeURIComponent(id)}`;
}
function scheduledReply(value: unknown) {
  const item = scheduledMessage(value);
  if (!item) throw new Error("The scheduled message was not understood.");
  return item;
}

/** The account's pending and failed scheduled messages. Malformed rows are skipped. */
export async function listScheduledMessages(): Promise<ScheduledMessage[]> {
  const body = await request<{ scheduled?: unknown }>("/api/scheduled-messages", {
    signal: AbortSignal.timeout(10_000),
  });
  return Array.isArray(body.scheduled) ? body.scheduled.flatMap((value) => scheduledMessage(value) ?? []) : [];
}

/** Moves a pending or failed message; the current time sends it now. */
export async function rescheduleMessage(id: string, sendAt: number, timeZone: string) {
  return scheduledReply(
    await request<unknown>(scheduledPath(id), {
      method: "PATCH",
      body: JSON.stringify({ sendAt: new Date(sendAt).toISOString(), timeZone }),
    }),
  );
}

/** Changes what a scheduled message says; it keeps its time. */
export async function editScheduledMessage(id: string, text: string) {
  return scheduledReply(await request<unknown>(scheduledPath(id), { method: "PATCH", body: JSON.stringify({ text }) }));
}

export async function cancelScheduledMessage(id: string) {
  return scheduledReply(await request<unknown>(scheduledPath(id), { method: "DELETE" }));
}

/** Who a message in the conversation reaches, by time zone. */
export async function getConversationTimeZones(channelId: string) {
  return conversationTimeZones(
    await request<unknown>(`/api/conversations/${encodeURIComponent(channelId)}/time-zones`, {
      signal: AbortSignal.timeout(10_000),
    }),
  );
}

export async function setAccountTimeZone(timeZone: string) {
  await request<unknown>("/api/account/time-zone", { method: "PUT", body: JSON.stringify({ timeZone }) });
}

export async function setSpaceNotifications(spaceId: string, change: NotificationChange) {
  return notificationOverride(
    await request<NotificationOverride>(`/api/spaces/${pathId(spaceId)}/notifications`, {
      method: "PUT",
      body: JSON.stringify(change),
    }),
  );
}

export async function setChannelNotifications(spaceId: string, channelId: string, change: NotificationChange) {
  return notificationOverride(
    await request<NotificationOverride>(`/api/spaces/${pathId(spaceId)}/channels/${pathId(channelId)}/notifications`, {
      method: "PUT",
      body: JSON.stringify(change),
    }),
  );
}

export async function setDirectNotifications(
  conversationId: string,
  change: { level?: "nothing" | null; mutedUntil?: MutedUntil },
) {
  return notificationOverride(
    await request<NotificationOverride>(`/api/dms/${pathId(conversationId)}/notifications`, {
      method: "PUT",
      body: JSON.stringify(change),
    }),
  );
}

export interface SpaceLimits {
  ownedSpaces: number;
  totalSpaces: number;
  channelsPerSpace: number;
}

export interface SpaceDetail {
  space: Space;
  channels: Channel[];
  categories?: ChannelCategory[];
  members: Member[];
  /** Private channels you can read: the ids of everyone who can read them (owner and grants). */
  channelMembers?: Record<string, string[]>;
  channelInvitations?: ChannelInvitation[];
  /** Everyone in the space; `members` is its first page when this is larger. */
  memberCount?: number;
  /** The public channel "joined the space" messages go to; null when they're off. */
  joinChannelId?: string | null;
  /** Highest first, `@everyone` last; older servers omit it. */
  roles?: Role[];
}

export class SpacesApiError extends Error {
  readonly status: number;

  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

const SPACE_ID = /^[A-Za-z0-9]{12}$/;
const CHANNEL_NAME = /^[a-z]+(?:-[a-z]+)*$/;
// oxlint-disable-next-line no-control-regex -- Reject control characters in user-provided names.
const CONTROL = /[\u0000-\u001f\u007f-\u009f]/u;

export function spaceNameError(name: string) {
  const trimmed = name.trim();
  if (!trimmed) return "Enter a space name.";
  if (Array.from(trimmed).length > 80) return "Space names can be at most 80 characters.";
  if (CONTROL.test(trimmed)) return "Space names cannot contain control characters.";
  if (hasHiddenNameCharacters(trimmed)) return "Space names cannot contain invisible or text-direction characters.";
}

export function channelNameError(name: string) {
  if (!name) return "Enter a channel name.";
  if (Array.from(name).length > 80) return "Channel names can be at most 80 characters.";
  if (!CHANNEL_NAME.test(name)) return "Use lowercase letters separated by single dashes.";
}

export function normalizeChannelName(value: string) {
  // Keep a trailing dash while typing so multi-word names remain editable.
  return value
    .toLowerCase()
    .replace(/\s+/g, "-")
    .replace(/[^a-z-]/g, "")
    .replace(/-+/g, "-")
    .replace(/^-/, "")
    .slice(0, 80);
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const response = await fetch(path, {
    credentials: "same-origin",
    cache: init?.method ? undefined : "no-store",
    ...init,
    headers: init?.body ? { "content-type": "application/json", ...init.headers } : init?.headers,
  });
  if (!response.ok) {
    const body = (await response.json().catch(() => null)) as { error?: unknown; code?: unknown } | null;
    const known = typeof body?.code === "string" ? directMessageErrors[body.code] : undefined;
    throw new SpacesApiError(
      response.status,
      known ?? (typeof body?.error === "string" ? body.error : "That request did not work."),
    );
  }
  return response.status === 204 ? (undefined as T) : (response.json() as Promise<T>);
}

function pathId(id: string) {
  if (!SPACE_ID.test(id)) throw new Error("Invalid space or channel ID.");
  return encodeURIComponent(id);
}

export function listSpaces() {
  return request<{ spaces: Space[]; invitations?: Space[]; limits: SpaceLimits }>("/api/spaces");
}

/** Saves this account's spaces rail order, shared by every client. */
export function orderSpaces(spaceIds: string[]) {
  return request<void>("/api/spaces/order", { method: "PUT", body: JSON.stringify({ spaces: spaceIds }) });
}

export function listSpaceVoiceActivity() {
  return request<{ spaceIds: string[] }>("/api/spaces/voice-activity", { signal: AbortSignal.timeout(10_000) });
}

export function getSpace(spaceId: string, signal?: AbortSignal) {
  const timeout = AbortSignal.timeout(10_000);
  return withPeople(
    request<SpaceDetail>(`/api/spaces/${pathId(spaceId)}`, {
      signal: signal ? AbortSignal.any([signal, timeout]) : timeout,
    }),
    (value) => value.members,
  );
}

/** Where "joined the space" messages go (owner only); null turns them off. */
export function setJoinChannel(spaceId: string, channelId: string | null) {
  return request<{ channelId: string | null }>(`/api/spaces/${pathId(spaceId)}/join-channel`, {
    method: "PUT",
    body: JSON.stringify({ channelId }),
  });
}

export interface OfficialSpace {
  space: Space | null;
  memberCount?: number;
  member?: boolean;
  /** Show the one-time "Join the official Caper space" offer. */
  offer?: boolean;
}

export function getOfficialSpace() {
  return request<OfficialSpace>("/api/official-space");
}

export function joinOfficialSpace() {
  return request<{ space: Space; channelId: string | null; joined: boolean }>("/api/official-space/join", {
    method: "POST",
  });
}

/** "Not now": the offer doesn't come back on any device. */
export function dismissOfficialSpace() {
  return request<void>("/api/official-space/dismiss", { method: "POST" });
}

export function createSpace(name: string) {
  return request<Space>("/api/spaces", { method: "POST", body: JSON.stringify({ name: name.trim() }) });
}

export function updateSpace(spaceId: string, name: string) {
  return request<Space>(`/api/spaces/${pathId(spaceId)}`, {
    method: "PATCH",
    body: JSON.stringify({ name: name.trim() }),
  });
}

/** Back to the space's initial (owner only). */
export function removeSpaceIcon(spaceId: string) {
  return request<Space>(`/api/spaces/${pathId(spaceId)}/icon`, { method: "DELETE" });
}

export function deleteSpace(spaceId: string) {
  return request<void>(`/api/spaces/${pathId(spaceId)}`, { method: "DELETE" });
}

export function createChannel(spaceId: string, name: string, privateChannel: boolean, categoryId?: string) {
  return request<Channel>(`/api/spaces/${pathId(spaceId)}/channels`, {
    method: "POST",
    body: JSON.stringify({ name, private: privateChannel, ...(categoryId ? { category: categoryId } : {}) }),
  });
}

/** Lists a channel under a category, or under none (owner only). */
export function setChannelCategory(spaceId: string, channelId: string, categoryId: string | undefined) {
  return request<void>(`/api/spaces/${pathId(spaceId)}/channels/${pathId(channelId)}/category`, {
    method: "PUT",
    body: JSON.stringify({ category: categoryId ?? null }),
  });
}

export function createCategory(spaceId: string, name: string, emoji: string | undefined) {
  return request<ChannelCategory>(`/api/spaces/${pathId(spaceId)}/categories`, {
    method: "POST",
    body: JSON.stringify({ name: name.trim(), emoji: emoji ?? null }),
  });
}

export function updateCategory(spaceId: string, categoryId: string, name: string, emoji: string | undefined) {
  return request<ChannelCategory>(`/api/spaces/${pathId(spaceId)}/categories/${pathId(categoryId)}`, {
    method: "PATCH",
    body: JSON.stringify({ name: name.trim(), emoji: emoji ?? null }),
  });
}

/** Its channels stay, listed without a category. */
export function deleteCategory(spaceId: string, categoryId: string) {
  return request<void>(`/api/spaces/${pathId(spaceId)}/categories/${pathId(categoryId)}`, { method: "DELETE" });
}

export function updateChannel(spaceId: string, channelId: string, name: string, privateChannel: boolean) {
  return request<Channel>(`/api/spaces/${pathId(spaceId)}/channels/${pathId(channelId)}`, {
    method: "PATCH",
    body: JSON.stringify({ name, private: privateChannel }),
  });
}

export function deleteChannel(spaceId: string, channelId: string) {
  return request<void>(`/api/spaces/${pathId(spaceId)}/channels/${pathId(channelId)}`, { method: "DELETE" });
}

/** One page of members (owner first, then by username); `next` continues it. `q` searches the whole space. */
export function listSpaceMembers(spaceId: string, page: { after?: string; q?: string } = {}, signal?: AbortSignal) {
  const params = new URLSearchParams();
  if (page.after) params.set("after", page.after);
  if (page.q) params.set("q", page.q);
  const search = params.size ? `?${params}` : "";
  return withPeople(
    request<{ members: Member[]; next: string | null; memberCount: number }>(
      `/api/spaces/${pathId(spaceId)}/members${search}`,
      signal ? { signal } : undefined,
    ),
    (value) => value.members,
  );
}

export function addSpaceMember(spaceId: string, username: string) {
  return request<Member>(`/api/spaces/${pathId(spaceId)}/members`, {
    method: "POST",
    body: JSON.stringify({ username }),
  });
}

export function removeSpaceMember(spaceId: string, memberId: string) {
  return request<void>(`/api/spaces/${pathId(spaceId)}/members/${pathId(memberId)}`, { method: "DELETE" });
}

/** A new role just above `@everyone`; `template` (a `permissions.json` key) fills its bits, and its name when empty. */
export function createRole(
  spaceId: string,
  role: { name: string; color?: number | null; permissions?: string; template?: string },
) {
  return request<Role>(`/api/spaces/${pathId(spaceId)}/roles`, { method: "POST", body: JSON.stringify(role) });
}

/** `color: null` clears it; `@everyone` keeps its name. */
export function updateRole(
  spaceId: string,
  roleId: string,
  change: { name?: string; color?: number | null; permissions?: string },
) {
  return request<Role>(`/api/spaces/${pathId(spaceId)}/roles/${pathId(roleId)}`, {
    method: "PATCH",
    body: JSON.stringify(change),
  });
}

export function deleteRole(spaceId: string, roleId: string) {
  return request<void>(`/api/spaces/${pathId(spaceId)}/roles/${pathId(roleId)}`, { method: "DELETE" });
}

/** Every role but `@everyone`, highest first. */
export function orderRoles(spaceId: string, roleIds: string[]) {
  return request<void>(`/api/spaces/${pathId(spaceId)}/roles/order`, {
    method: "PUT",
    body: JSON.stringify({ roles: roleIds.map(pathId) }),
  });
}

/** Roles at or above the viewer's rank stay as they were; the answer has the member's roles. */
export function setMemberRoles(spaceId: string, memberId: string, roleIds: string[]) {
  return request<{ roleIds: string[] }>(`/api/spaces/${pathId(spaceId)}/members/${pathId(memberId)}/roles`, {
    method: "PUT",
    body: JSON.stringify({ roleIds: roleIds.map(pathId) }),
  });
}

/** `@everyone` first, then roles, then members. */
export function listOverwrites(spaceId: string, channelId: string) {
  return request<{ overwrites: PermissionOverwrite[] }>(
    `/api/spaces/${pathId(spaceId)}/channels/${pathId(channelId)}/overwrites`,
  );
}

function overwritePath(spaceId: string, channelId: string, type: "role" | "member", id: string) {
  return `/api/spaces/${pathId(spaceId)}/channels/${pathId(channelId)}/overwrites/${type}/${pathId(id)}`;
}

/** `allow` and `deny` are decimal strings of channel bits; both "0" removes it. */
export function setOverwrite(
  spaceId: string,
  channelId: string,
  type: "role" | "member",
  id: string,
  bits: { allow: string; deny: string },
) {
  return request<PermissionOverwrite>(overwritePath(spaceId, channelId, type, id), {
    method: "PUT",
    body: JSON.stringify(bits),
  });
}

export function deleteOverwrite(spaceId: string, channelId: string, type: "role" | "member", id: string) {
  return request<void>(overwritePath(spaceId, channelId, type, id), { method: "DELETE" });
}

/** Newest first, 50 at a time; `next` continues it. */
export function listAuditLog(spaceId: string, filter?: string | AuditLogFilter) {
  const params = new URLSearchParams();
  if (typeof filter === "string") {
    if (filter) params.set("before", filter);
  } else if (filter) {
    if (filter.before) params.set("before", filter.before);
    if (filter.action) params.set("action", filter.action);
    if (filter.actorId) params.set("actorId", filter.actorId);
    if (filter.channelId) params.set("channelId", filter.channelId);
  }
  const qs = params.toString();
  const query = qs ? `?${qs}` : "";
  return request<{ entries: AuditEntry[]; next: string | null }>(`/api/spaces/${pathId(spaceId)}/audit-log${query}`);
}

export function listSpaceInvitations(spaceId: string) {
  return withPeople(
    request<{ members: Member[] }>(`/api/spaces/${pathId(spaceId)}/invitations`),
    (value) => value.members,
  );
}

export function cancelSpaceInvitation(spaceId: string, memberId: string) {
  return request<void>(`/api/spaces/${pathId(spaceId)}/invitations/${pathId(memberId)}`, { method: "DELETE" });
}

export function acceptSpaceInvitation(spaceId: string) {
  return request<Space>(`/api/spaces/${pathId(spaceId)}/invitation`, { method: "POST" });
}

export function declineSpaceInvitation(spaceId: string) {
  return request<void>(`/api/spaces/${pathId(spaceId)}/invitation`, { method: "DELETE" });
}

export function listChannelMembers(spaceId: string, channelId: string) {
  return withPeople(
    request<{ members: Member[]; invitations?: Member[] }>(
      `/api/spaces/${pathId(spaceId)}/channels/${pathId(channelId)}/members`,
    ),
    (value) => [...value.members, ...(value.invitations ?? [])],
  );
}

export function addChannelMember(spaceId: string, channelId: string, username: string) {
  return request<Member>(`/api/spaces/${pathId(spaceId)}/channels/${pathId(channelId)}/members`, {
    method: "POST",
    body: JSON.stringify({ username }),
  });
}

export function removeChannelMember(spaceId: string, channelId: string, memberId: string) {
  return request<void>(`/api/spaces/${pathId(spaceId)}/channels/${pathId(channelId)}/members/${pathId(memberId)}`, {
    method: "DELETE",
  });
}

export function joinChannel(spaceId: string, channelId: string) {
  return request<Channel>(`/api/spaces/${pathId(spaceId)}/channels/${pathId(channelId)}/membership`, {
    method: "POST",
  });
}

export function leaveChannel(spaceId: string, channelId: string) {
  return request<void>(`/api/spaces/${pathId(spaceId)}/channels/${pathId(channelId)}/membership`, { method: "DELETE" });
}

export function acceptChannelInvitation(spaceId: string, channelId: string) {
  return request<Channel>(`/api/spaces/${pathId(spaceId)}/channels/${pathId(channelId)}/invitation`, {
    method: "POST",
  });
}

export function declineChannelInvitation(spaceId: string, channelId: string) {
  return request<void>(`/api/spaces/${pathId(spaceId)}/channels/${pathId(channelId)}/invitation`, { method: "DELETE" });
}

export interface InvitePerson extends PersonPicture {
  username: string;
  displayName: string;
  admin?: boolean;
  avatarId?: number | null;
}

export interface InviteLink {
  code: string;
  channel: { id: string; name: string } | null;
  createdBy: InvitePerson;
  uses: number;
  maxUses: number | null;
  expiresAt: string | null;
  createdAt: string;
}

export interface InvitePreview {
  code: string;
  space: SpaceIcon & { name: string; official?: boolean };
  channel: { name: string } | null;
  inviter: InvitePerson;
  memberCount: number;
  expiresAt: string | null;
  alreadyMember?: boolean;
}

export interface InviteLinkOptions {
  channelId: string | null;
  /** Seconds; null never expires. */
  maxAge: number | null;
  /** null allows unlimited joins. */
  maxUses: number | null;
}

export type InviteExpiryUnit = "minutes" | "hours" | "days" | "never";
export const INVITE_EXPIRY_UNITS: { label: string; value: InviteExpiryUnit; seconds: number }[] = [
  { label: "minutes", value: "minutes", seconds: 60 },
  { label: "hours", value: "hours", seconds: 3_600 },
  { label: "days", value: "days", seconds: 86_400 },
  { label: "Never", value: "never", seconds: 0 },
];
export const DEFAULT_INVITE_EXPIRY = { amount: "30", unit: "days" as InviteExpiryUnit };
export const DEFAULT_INVITE_MAX_USES = "100";
/** The API's bounds: one minute to a year, and at most 10,000 uses. */
const MAX_AGE_SECONDS = { min: 60, max: 31_536_000 };
export const MAX_INVITE_USES = 10_000;

type Parsed<T> = { value: T; error?: undefined } | { value?: undefined; error: string };

function wholeNumber(text: string) {
  const value = text.trim();
  return /^\d+$/.test(value) ? Number(value) : undefined;
}

/** "Expire after": seconds for the API, or null for Never. */
export function inviteExpirySeconds(amount: string, unit: InviteExpiryUnit): Parsed<number | null> {
  if (unit === "never") return { value: null };
  const seconds = (wholeNumber(amount) ?? 0) * INVITE_EXPIRY_UNITS.find((option) => option.value === unit)!.seconds;
  return seconds >= MAX_AGE_SECONDS.min && seconds <= MAX_AGE_SECONDS.max
    ? { value: seconds }
    : { error: "Expiry must be between 1 minute and 365 days." };
}

/** "Max uses": empty means no limit. */
export function inviteMaxUses(text: string): Parsed<number | null> {
  if (!text.trim()) return { value: null };
  const uses = wholeNumber(text);
  return uses !== undefined && uses >= 1 && uses <= MAX_INVITE_USES
    ? { value: uses }
    : { error: "Max uses must be a whole number from 1 to 10,000." };
}

/** "10,000" */
function count(value: number) {
  return value.toLocaleString("en-US");
}

/** A generated code (ten letters and digits) or a vanity name: 3 to 32 letters, digits and inner hyphens. */
const CODE = "[A-Za-z0-9][A-Za-z0-9-]{1,30}[A-Za-z0-9]";
const INVITE_CODE = new RegExp(`^${CODE}$`);

/** The code from a pasted invite: a full or scheme-less `/invite/<code>` URL, `caper://invite/<code>`, or the bare code. */
export function inviteCode(input: string): string | undefined {
  const value = input.trim();
  if (INVITE_CODE.test(value)) return value;
  const app = new RegExp(`^caper:\\/\\/invite\\/(${CODE})\\/?(?:[?#].*)?$`, "i").exec(value);
  if (app) return app[1];
  const path = value.replace(/^[a-z][a-z0-9+.-]*:\/\//i, "").replace(/[?#].*$/, "");
  const match = new RegExp(`^(?:[^/\\s]+)?\\/invite\\/(${CODE})\\/?$`).exec(path);
  return match?.[1];
}

/** Web's check of a typed vanity name, matching the API: an error sentence, or undefined when valid. */
export function vanityNameError(name: string) {
  if (!/^[a-z0-9][a-z0-9-]{1,30}[a-z0-9]$/.test(name))
    return "Use 3–32 lowercase letters, numbers or hyphens, starting and ending with a letter or number.";
  // Ten letters and digits read as a generated code.
  if (/^[a-z0-9]{10}$/.test(name)) return "A 10-character name needs a hyphen, like atlas-chat.";
}

/** The space's vanity link name, or null without one. Owners only. */
export function getVanityLink(spaceId: string) {
  return request<{ code: string | null }>(`/api/spaces/${pathId(spaceId)}/vanity-link`);
}

export function setVanityLink(spaceId: string, code: string) {
  return request<{ code: string }>(`/api/spaces/${pathId(spaceId)}/vanity-link`, {
    method: "PUT",
    body: JSON.stringify({ code }),
  });
}

export function removeVanityLink(spaceId: string) {
  return request<void>(`/api/spaces/${pathId(spaceId)}/vanity-link`, { method: "DELETE" });
}

export function inviteUrl(code: string, origin = window.location.origin) {
  return `${origin}/invite/${code}`;
}

/** Opens the installed Android, iPhone, Mac, Windows or Linux app, which all register `caper://`. */
export function appInviteUrl(code: string) {
  return `caper://invite/${code}`;
}

/** "#feedback · 7 of 10 joins remaining · Expires in 6 days" */
export function inviteLinkSummary(link: InviteLink, now = Date.now()) {
  const uses =
    link.maxUses === null
      ? `${count(link.uses)} ${link.uses === 1 ? "use" : "uses"}`
      : `${count(Math.max(0, link.maxUses - link.uses))} of ${count(link.maxUses)} ${link.maxUses === 1 ? "join" : "joins"} remaining`;
  return [link.channel && `#${link.channel.name}`, uses, inviteExpiry(link.expiresAt, now)].filter(Boolean).join(" · ");
}

export function inviteExpiry(expiresAt: string | null, now = Date.now()) {
  if (!expiresAt) return "Never expires";
  if (Date.parse(expiresAt) <= now) return "Expired";
  const minutes = Math.max(1, Math.round((Date.parse(expiresAt) - now) / 60_000));
  if (minutes < 60) return `Expires in ${minutes} ${minutes === 1 ? "minute" : "minutes"}`;
  const hours = Math.round(minutes / 60);
  if (hours < 24) return `Expires in ${hours} ${hours === 1 ? "hour" : "hours"}`;
  const days = Math.round(hours / 24);
  return `Expires in ${days} ${days === 1 ? "day" : "days"}`;
}

/** Async callers reject (rather than throw) for a malformed `/invite/<anything>` URL. */
function pathCode(code: string) {
  if (!INVITE_CODE.test(code)) throw new SpacesApiError(404, "This invite link is invalid or has expired.");
  return code;
}

export function listInviteLinks(spaceId: string) {
  return request<{ links: InviteLink[] }>(`/api/spaces/${pathId(spaceId)}/invite-links`);
}

export function ensureDefaultInviteLink(spaceId: string, channelId?: string | null) {
  const query = channelId ? `?${new URLSearchParams({ channelId: pathId(channelId) })}` : "";
  return request<InviteLink>(`/api/spaces/${pathId(spaceId)}/invite-links/default${query}`, { method: "POST" });
}

export async function regenerateInviteLink(spaceId: string, code: string) {
  return request<InviteLink>(`/api/spaces/${pathId(spaceId)}/invite-links/${pathCode(code)}/regenerate`, {
    method: "POST",
  });
}

export function createInviteLink(spaceId: string, options: InviteLinkOptions) {
  return request<InviteLink>(`/api/spaces/${pathId(spaceId)}/invite-links`, {
    method: "POST",
    body: JSON.stringify(options),
  });
}

export async function revokeInviteLink(spaceId: string, code: string) {
  return request<void>(`/api/spaces/${pathId(spaceId)}/invite-links/${pathCode(code)}`, { method: "DELETE" });
}

export async function previewInvite(code: string) {
  return request<InvitePreview>(`/api/invites/${pathCode(code)}`);
}

export async function joinInvite(code: string) {
  return request<{ space: Space; channelId: string | null; joined: boolean }>(`/api/invites/${pathCode(code)}/join`, {
    method: "POST",
  });
}

/** Where a joined invite opens in the spaces app. */
export function invitedSpacePath(spaceId: string, channelId: string | null) {
  const query = new URLSearchParams({ space: spaceId });
  if (channelId) query.set("channel", channelId);
  return `/spaces?${query}`;
}

/** A pending invite carried through sign-in as `?invite=<code>`. */
export function inviteFromSearch(search: string) {
  const code = new URLSearchParams(search).get("invite");
  return code && INVITE_CODE.test(code) ? code : undefined;
}

/**
 * A signed-out visit to a conversation link keeps its destination through
 * sign-in as `next`: the /spaces query, rebuilt from its pairs so it can never
 * name another site or page.
 */
export function nextFromSearch(search: string) {
  const next = new URLSearchParams(search).get("next");
  return (next && new URLSearchParams(next).toString()) || undefined;
}

/** `path` for someone who must sign in or finish their profile before the conversation at `/spaces` + `search`. */
export function beforeSpaces(path: "/login" | "/profile", search: string) {
  const query = new URLSearchParams(search).toString();
  return query ? `${path}?next=${encodeURIComponent(query)}` : path;
}

/** `path` carrying this page's pending invite or conversation on to the next step of signing in. */
export function carryPending(path: "/login" | "/profile", search: string) {
  const invite = inviteFromSearch(search);
  return invite ? `${path}?invite=${invite}` : beforeSpaces(path, nextFromSearch(search) ?? "");
}

/** Where to go once signed in: back to a pending invite or conversation, after the profile if it is unfinished. */
export function signedInPath(
  account: { username: string | null; displayName?: string | null },
  search: string,
  options?: { autoJoin?: boolean },
) {
  if (!account.username || account.displayName === null || account.displayName === "")
    return carryPending("/profile", search);
  const invite = inviteFromSearch(search);
  if (invite) return options?.autoJoin ? `/invite/${invite}?join=1` : `/invite/${invite}`;
  const next = nextFromSearch(search);
  return next ? `/spaces?${next}` : "/spaces";
}
