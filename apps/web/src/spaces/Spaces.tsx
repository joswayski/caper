import {
  Fragment,
  lazy,
  memo,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type FocusEvent,
  type FormEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { LazyBoundary } from "../components/LazyBoundary";
import {
  ArrowLeft,
  Ban,
  Bell,
  BadgeCheck,
  BellOff,
  Check,
  ChevronDown,
  ChevronsDownUp,
  ChevronsUpDown,
  FolderPlus,
  EyeOff,
  Hash,
  LifeBuoy,
  Link,
  LockKeyhole,
  LogOut,
  MessageCircle,
  MoreHorizontal,
  Plus,
  Search,
  Settings,
  Trash2,
  UserPlus,
  Users,
  Volume2,
  X,
} from "lucide-react";
import {
  getAccount,
  getRememberedAccount,
  logout,
  normalizeUsername,
  subscribeAccount,
  usernameError,
  withLatestProfile,
  type Account,
} from "../account/client";
import { useDoNotDisturb } from "../account/DoNotDisturb";
import { watchBrowserNotifications } from "../account/browser-notifications";
import EmojiButton from "../chat/EmojiButton";
import { emojiAsset, emojiCode } from "../chat/emoji";
import { feedSession, shellPoll, wakeGapMs } from "../account/shell-poll";
import { setApplicationBadge, UNREAD_CHANGED, unreadChanged } from "../account/app-badge";
import { watchLiveUpdates } from "../account/live-updates";
import {
  getProfiles,
  getServerProfiles,
  subscribeProfiles,
  withSpaceUpdate,
  withSpaceUpdates,
  type SpaceUpdate,
} from "../account/profiles";
import { ChatHistoryError, loadChatHistory } from "../chat/client";
import { haptics } from "../haptics";
import { forwardedConversation } from "../chat/forwarding-api";
import { MessageLinkContext, resolveMessageLink } from "../chat/MessageLinkCards";
import { messageLink, type MessageLink } from "../chat/message-links";
import { excludePeople, withInvited, type MentionCandidate } from "../chat/mentions";
import type { ChatAuthor, GeneralChatHistory } from "../chat/types";
import type { FocusTarget } from "../chat/Chat";
import SquishyCaper from "../components/SquishyCaper";
import StatusPage from "../components/StatusPage";
import Wordmark from "../components/Wordmark";
import Avatar from "../components/Avatar";
import GroupAvatar from "../components/GroupAvatar";
import SpaceIcon from "../components/SpaceIcon";
import { pictureSource, pictureUrl, withSpaceIcon } from "../account/pictures";
import { useAddEmojiRequest } from "../chat/custom-emoji";
import { usePeopleSuggestions } from "../components/PeopleSuggestions";
import { Dialog, PendingLabel } from "./Dialog";
import Call, { type VoiceSlot } from "../pages/Call";
import ChannelSidebar from "../pages/ChannelSidebar";
import SidebarSections from "./SidebarSections";
import MemberPresence from "./MemberPresence";
import SpacesLoading from "./SpacesLoading";
import { saveStartup, takeStartupDirects } from "./startup";
import SpaceGlow from "./SpaceGlow";
import type { PreloadedInbox } from "./NotificationsInbox";
import { listInbox, type InboxItem } from "./client";
import { OfficialBadge, OfficialSpaceOffer } from "./OfficialSpace";
import { block, refreshBlocks, unblock, useBlockedIds } from "./blocks";
import { DirectNotificationItems, LevelNotificationItems } from "./NotificationMenu";
import {
  changeChannelNotifications,
  changeDirectNotifications,
  changeSpaceNotifications,
  hidesMutedChannel,
  inheritedLevel,
  isMuted,
  overrideFor,
  refreshNotificationSettings,
  useNotificationSettings,
} from "./notifications";
import {
  CHANNEL_GONE,
  createDirectNavigation,
  createSpaceNavigation,
  rememberSpaceLanding,
  type PreparedDirect,
  type PreparedSpace,
  type SpaceLanding,
} from "./navigation";
import { transitionBrowse } from "./browseTransition";
import type { SwitcherItem } from "./QuickSwitcher";
// The channel header's search button uses these styles before the dialog loads.
import "./search.css";
import type { SearchHit } from "./search";
import { adjacentConversation, primaryModifier } from "./shortcuts";
import {
  getOfficialSpace,
  setJoinChannel,
  type OfficialSpace,
  beforeSpaces,
  acceptChannelInvitation,
  acceptDirectRequest,
  acceptSpaceInvitation,
  addChannelMember,
  addSpaceMember,
  cancelSpaceInvitation,
  channelNameError,
  createCategory,
  createChannel,
  deleteCategory,
  setChannelCategory,
  updateCategory,
  createSpace,
  createDirectConversation,
  declineDirectRequest,
  listDirectConversations,
  listFeedback,
  refreshedFeedback,
  archiveFeedback,
  listPeople,
  lookupDirectPerson,
  readDirectConversation,
  listUnreadSpaces,
  startingUnreadSpaces,
  listSpaceVoiceActivity,
  readChannel,
  readSpace,
  directStatus,
  directTitle,
  directUnread,
  isSelfDirect,
  groupWith,
  createGroupConversation,
  renameGroup,
  addGroupMembers,
  removeGroupMember,
  GROUP_MEMBER_LIMIT,
  deleteChannel,
  deleteSpace,
  declineChannelInvitation,
  declineSpaceInvitation,
  getSpace,
  joinChannel,
  leaveChannel,
  listChannelMembers,
  listSpaceInvitations,
  listSpaces,
  normalizeChannelName,
  orderSpaces,
  removeChannelMember,
  removeSpaceMember,
  spaceNameError,
  updateChannel,
  updateSpace,
  SpacesApiError,
  type BlockedAccount,
  type Channel,
  type ChannelCategory,
  type DirectConversation,
  type PairConversation,
  type FeedbackReport,
  type Person,
  type ChannelInvitation,
  type Member,
  type Space,
  type SpaceDetail,
  type SpaceLimits,
  type UnreadSpace,
} from "./client";
import { friendlyError } from "./errors";
import {
  assignableRoles,
  canOpenChannelSettings,
  canOpenSpaceSettings,
  channelAccess,
  channelBits,
  has,
  keepPermissions,
  memberColor,
  spaceBits,
  viewerRank,
  type RoleAuthority,
} from "./permissions";
import IncomingCall, { ringingFrom, type Ringing } from "./IncomingCall";
import { appGateway, type PresenceStatus } from "../gateway/client";
import "./spaces.css";

// Space icon editing brings the crop editor and GIF shrinking; load it with the settings that show it.
const SpaceIconSettings = lazy(() =>
  import("../account/PictureSettings").then((module) => ({ default: module.SpaceIconSettings })),
);
// Rarely opened dialogs and settings panels stay out of the initial conversation bundle.
const LazyAddEmojiDialogHost = lazy(() => import("./AddEmojiDialog"));
const SpaceEmojiSettings = lazy(() => import("./SpaceEmojiSettings"));
const FeedbackInbox = lazy(() => import("./FeedbackInbox"));
const NotificationsInbox = lazy(() => import("./NotificationsInbox"));
const InviteLinkManager = lazy(() => import("./InviteLinks").then((module) => ({ default: module.InviteLinkManager })));
const JoinInviteLinkForm = lazy(() =>
  import("./InviteLinks").then((module) => ({ default: module.JoinInviteLinkForm })),
);
const VanityLinkSettings = lazy(() =>
  import("./InviteLinks").then((module) => ({ default: module.VanityLinkSettings })),
);
const RolesSection = lazy(() => import("./Roles").then((module) => ({ default: module.RolesSection })));
const MemberRoles = lazy(() => import("./Roles").then((module) => ({ default: module.MemberRoles })));
const ChannelPermissions = lazy(() =>
  import("./ChannelPermissions").then((module) => ({ default: module.ChannelPermissions })),
);
const AuditLog = lazy(() => import("./AuditLog").then((module) => ({ default: module.AuditLog })));
const LazyQuickSwitcher = lazy(() => import("./QuickSwitcher").then((module) => ({ default: module.QuickSwitcher })));
const LazyShortcutHelp = lazy(() => import("./QuickSwitcher").then((module) => ({ default: module.ShortcutHelp })));
const loadSearchDialog = () => import("./SearchDialog");
const LazySearchDialog = lazy(() => loadSearchDialog().then((module) => ({ default: module.SearchDialog })));

function AddEmojiDialogGate() {
  const request = useAddEmojiRequest();
  if (!request) return null;
  return (
    <LazyBoundary>
      <LazyAddEmojiDialogHost />
    </LazyBoundary>
  );
}

/** Readable text for server and network failures; native clients share the same sentences. */
const errorMessage = friendlyError;

/** Structural equality for JSON-shaped snapshots without allocating or sorting keys. */
function deepEqual(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (a === null || b === null || typeof a !== "object" || typeof b !== "object") return false;
  if (Array.isArray(a)) {
    if (!Array.isArray(b) || a.length !== b.length) return false;
    for (let i = 0; i < a.length; i += 1) {
      if (!deepEqual(a[i], b[i])) return false;
    }
    return true;
  }
  if (Array.isArray(b)) return false;
  const objA = a as Record<string, unknown>;
  const objB = b as Record<string, unknown>;
  let countA = 0;
  for (const key in objA) {
    if (!Object.prototype.hasOwnProperty.call(objA, key)) continue;
    const valA = objA[key];
    if (valA === undefined) continue;
    countA += 1;
    if (!Object.prototype.hasOwnProperty.call(objB, key) || !deepEqual(valA, objB[key])) return false;
  }
  let countB = 0;
  for (const key in objB) {
    if (!Object.prototype.hasOwnProperty.call(objB, key)) continue;
    if (objB[key] !== undefined) countB += 1;
  }
  return countA === countB;
}

/** A state setter's update that keeps the held value when a poll brings the same data, so nothing re-renders. */
function unlessSame<T>(next: T) {
  return (current: T) => (deepEqual(current, next) ? current : next);
}

/** Keeps a cached space view's identity when background revalidation returns the exact same metadata and history. */
function samePreparedSpace(current: PreparedSpace | undefined, next: PreparedSpace) {
  return (
    !!current &&
    current.channelId === next.channelId &&
    current.history === next.history &&
    current.historyError === next.historyError &&
    deepEqual(current.detail, next.detail)
  );
}

/** Closes a disclosure menu and focuses its summary, so a dialog opened from it returns focus there. */
function closeMenu(menu: HTMLDetailsElement) {
  menu.open = false;
  menu.querySelector("summary")?.focus();
}

/** Closes a disclosure menu when keyboard focus moves somewhere else. Safari
 * blurs a focused summary without focusing the clicked or tapped item, so a
 * blur to nowhere keeps the item mounted until its click; outside presses
 * close menus through the page's pointer handler instead. */
function leaveMenu(event: FocusEvent<HTMLDetailsElement>) {
  if (event.relatedTarget && !event.currentTarget.contains(event.relatedTarget)) event.currentTarget.open = false;
}

/** Use the top layer so short, independently scrolling panes never clip actions. */
function placeMenu(menu: HTMLDetailsElement) {
  const panel = menu.querySelector<HTMLElement>(".space-actions");
  const scroller = menu.closest<HTMLElement>(".sidebar-section-scroll, .channel-navigation");
  if (!panel || !scroller) return;
  if (!menu.open) {
    if (panel.matches(":popover-open")) panel.hidePopover();
    return;
  }
  if (!panel.matches(":popover-open")) panel.showPopover();
  const row = menu.getBoundingClientRect();
  const width = menu.classList.contains("channel-section-menu") ? 190 : 220;
  panel.style.width = `${Math.min(width, scroller.clientWidth - 16)}px`;
  panel.style.left = `${Math.max(8, Math.min(row.right - panel.offsetWidth - 6, window.innerWidth - panel.offsetWidth - 8))}px`;
  const below = row.bottom + 4;
  panel.style.top = `${Math.max(8, below + panel.offsetHeight > window.innerHeight - 8 ? row.top - panel.offsetHeight - 4 : below)}px`;
}

const menuObservers = new WeakMap<HTMLDetailsElement, ResizeObserver>();
/** Places a row menu as it opens and again whenever Notifications or Mute expand inside it. */
function trackMenu(menu: HTMLDetailsElement) {
  menuObservers.get(menu)?.disconnect();
  menuObservers.delete(menu);
  placeMenu(menu);
  const panel = menu.querySelector<HTMLElement>(".space-actions");
  if (!menu.open || !panel) return;
  let opened = false;
  const observer = new ResizeObserver(() => {
    // The first callback reports the size it opened with.
    if (!opened) {
      opened = true;
      return;
    }
    placeMenu(menu);
  });
  observer.observe(panel);
  menuObservers.set(menu, observer);
}

/** Lazily mounts a sidebar `<details>` popover menu body only while open, preserving placement and focus. */
function LazyChannelMenu({
  className,
  summaryLabel,
  summaryTitle,
  children,
}: {
  className: string;
  summaryLabel: string;
  summaryTitle: string;
  children: () => ReactNode;
}) {
  const detailsRef = useRef<HTMLDetailsElement>(null);
  const [open, setOpen] = useState(false);
  useLayoutEffect(() => {
    const menu = detailsRef.current;
    if (!menu) return;
    if (open && menu.open) trackMenu(menu);
    return () => {
      menuObservers.get(menu)?.disconnect();
      menuObservers.delete(menu);
    };
  }, [open]);
  return (
    <details
      ref={detailsRef}
      className={className}
      onToggle={(event) => {
        const isOpen = event.currentTarget.open;
        if (!isOpen) trackMenu(event.currentTarget);
        setOpen(isOpen);
      }}
      onKeyDown={(event) => {
        if (event.key === "Escape" && event.currentTarget.open) {
          // Handled here, so an open thread does not also close.
          event.preventDefault();
          event.currentTarget.open = false;
          event.currentTarget.querySelector("summary")?.focus();
        }
      }}
      onBlur={leaveMenu}
    >
      <summary className="channel-manage" aria-label={summaryLabel} title={summaryTitle}>
        <MoreHorizontal aria-hidden="true" />
      </summary>
      {open && (
        <div className="space-actions" popover="manual">
          {children()}
        </div>
      )}
    </details>
  );
}

/** Preserves the input array's referential identity when `map` returns every element unchanged. */
function sameOrMapped<T>(list: T[], map: (item: T) => T): T[] {
  let next: T[] | undefined;
  for (let i = 0; i < list.length; i++) {
    const mapped = map(list[i]);
    if (mapped !== list[i]) {
      if (!next) next = list.slice(0, i);
      next.push(mapped);
    } else if (next) {
      next.push(mapped);
    }
  }
  return next ?? list;
}

const EMPTY_SPACE_DETAIL: SpaceDetail = {
  space: { id: "", name: "Direct messages", ownerId: "" },
  channels: [],
  members: [],
};

/** What a space menu's items open, in the header and beside a rail tile. */
type SpaceAction = "browse" | "invite" | "settings" | "leave";

const INACCESSIBLE_DIRECT = "You don’t have access to this conversation.";

/** A conversation the feedback team visits without joining, at a report. */
interface VisitTarget {
  channelId: string;
  messageId?: string;
  /** Where replies to the report go; the message itself when it was top-level. */
  threadRootId?: string;
  reporter?: Person;
}

interface Selection {
  spaceId?: string;
  channelId?: string;
  dmId?: string;
  visit?: VisitTarget;
  /** Shows the space's landing conversation on a phone, as accepting an invitation or joining by link does. */
  reveal?: boolean;
}

function selectedFromUrl(): Selection {
  if (typeof window === "undefined") return {};
  const query = new URLSearchParams(window.location.search);
  const visit = query.get("feedback");
  return {
    spaceId: query.get("space") ?? undefined,
    channelId: query.get("channel") ?? undefined,
    dmId: query.get("dm") ?? undefined,
    visit: visit
      ? {
          channelId: visit,
          messageId: query.get("message") ?? undefined,
          threadRootId: query.get("thread") ?? undefined,
        }
      : undefined,
  };
}

function visitQuery(query: URLSearchParams, visit: VisitTarget) {
  query.delete("channel");
  query.delete("dm");
  query.set("feedback", visit.channelId);
  if (visit.messageId) query.set("message", visit.messageId);
  if (visit.threadRootId) query.set("thread", visit.threadRootId);
}

const sameVisit = (a?: VisitTarget, b?: VisitTarget) =>
  a?.channelId === b?.channelId && a?.messageId === b?.messageId && a?.threadRootId === b?.threadRootId;

function DeleteConfirmation({
  kind,
  name,
  onClose,
  onDelete,
}: {
  kind: "space" | "channel" | "category";
  name: string;
  onClose: () => void;
  onDelete: () => Promise<void>;
}) {
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string>();
  const submitting = useRef(false);
  return (
    <Dialog
      title={`Delete ${kind}`}
      dismissOnBackdrop
      onClose={() => {
        if (!submitting.current) onClose();
      }}
    >
      <div className="delete-confirmation">
        <p>
          Delete{" "}
          <strong>
            {kind === "channel" ? "#" : ""}
            {name}
          </strong>{" "}
          for everyone?{" "}
          {kind === "space"
            ? "All its channels and their messages will disappear from the space. This cannot be undone."
            : kind === "category"
              ? "Its channels stay, listed without a category."
              : "This channel and its messages will disappear from the space. This cannot be undone."}
        </p>
        {error && (
          <p className="space-form-error" role="alert">
            {error}
          </p>
        )}
        <div className="space-dialog-actions">
          <button type="button" className="secondary" data-initial-focus disabled={pending} onClick={onClose}>
            Cancel
          </button>
          <button
            type="button"
            className="danger"
            disabled={pending}
            onClick={(event) => {
              // A second click from the opener's double-click must not confirm deletion.
              if (event.detail > 1 || submitting.current) return;
              submitting.current = true;
              setPending(true);
              void onDelete().catch((reason) => {
                setError(errorMessage(reason));
                submitting.current = false;
                setPending(false);
              });
            }}
          >
            <PendingLabel pending={pending} label={`Delete ${kind}`} pendingLabel="Deleting…" />
          </button>
        </div>
      </div>
    </Dialog>
  );
}

function NameField({
  label,
  value,
  onChange,
  channel = false,
  privateChannel = false,
  showIcon = false,
  focus = true,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  channel?: boolean;
  privateChannel?: boolean;
  showIcon?: boolean;
  focus?: boolean;
}) {
  return (
    <label className="space-field">
      <span>{label}</span>
      <span className={showIcon ? "channel-name-input" : undefined}>
        {showIcon && (privateChannel ? <LockKeyhole aria-hidden="true" /> : <Hash aria-hidden="true" />)}
        <input
          autoFocus={focus}
          data-initial-focus={focus || undefined}
          value={value}
          // Channel names are ASCII; a space name counts characters like the server, so emoji aren't cut short.
          maxLength={channel ? 80 : undefined}
          autoComplete="off"
          spellCheck={!channel}
          placeholder={channel ? "project-updates" : "Gaming nights"}
          onChange={(event) => {
            const input = event.currentTarget;
            if (!channel) return onChange(Array.from(input.value).slice(0, 80).join(""));
            const caret = normalizeChannelName(input.value.slice(0, input.selectionStart ?? input.value.length)).length;
            onChange(normalizeChannelName(input.value));
            requestAnimationFrame(() => input.setSelectionRange(caret, caret));
          }}
          onBlur={() => {
            // Tidy the name, but an unchanged one must not clear the form's error.
            const tidy = channel ? value.replace(/-$/, "") : value.trim();
            if (tidy !== value) onChange(tidy);
          }}
        />
      </span>
    </label>
  );
}

/**
 * Saving disables a settings form, which drops focus from its button (and a
 * channel's save bar hides once nothing is unsaved). Set the returned flag on
 * submit; when the save settles, focus continues in the form's name field.
 */
function useNameRefocus(form: RefObject<HTMLFormElement | null>, pending: boolean) {
  const refocus = useRef(false);
  useEffect(() => {
    if (pending || !refocus.current) return;
    refocus.current = false;
    if (!document.activeElement || document.activeElement === document.body)
      form.current?.querySelector<HTMLInputElement>("input:not([type])")?.focus();
  }, [pending, form]);
  return refocus;
}

function ChannelPrivacy({
  spaceName,
  checked,
  onChange,
}: {
  spaceName: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <div className="channel-privacy">
      <label>
        <span>
          <LockKeyhole aria-hidden="true" />
          Private channel
        </span>
        <input
          type="checkbox"
          role="switch"
          checked={checked}
          onChange={(event) => {
            onChange(event.target.checked);
          }}
          aria-describedby="channel-privacy-help"
        />
      </label>
      <p id="channel-privacy-help">
        {checked ? (
          "Only you and the people you add can view or join."
        ) : (
          <>
            Anyone in <strong>{spaceName}</strong> can view or join this channel.
          </>
        )}
      </p>
    </div>
  );
}

function SubmitRow({
  pending,
  label,
  pendingLabel = "Saving…",
  onCancel,
  destructive = false,
  disabled = false,
}: {
  pending: boolean;
  label: string;
  pendingLabel?: string;
  onCancel: () => void;
  destructive?: boolean;
  disabled?: boolean;
}) {
  return (
    <div className="space-dialog-actions">
      <button type="button" className="secondary" disabled={pending} onClick={onCancel}>
        Cancel
      </button>
      <button type="submit" className={destructive ? "danger" : "primary"} disabled={pending || disabled}>
        <PendingLabel pending={pending} label={label} pendingLabel={pendingLabel} />
      </button>
    </div>
  );
}

function CreateSpaceForm({
  onCancel,
  onCreated,
  onJoined,
  disabled = false,
}: {
  onCancel?: () => void;
  onCreated: (space: Space) => void;
  /** With a dialog: an invite link joined instead. */
  onJoined?: (space: Space, channelId: string | null) => void;
  disabled?: boolean;
}) {
  const [name, setName] = useState("");
  const [error, setError] = useState<string>();
  const [pending, setPending] = useState(false);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (pending || disabled) return;
    const invalid = spaceNameError(name);
    if (invalid) return setError(invalid);
    // The last error stays until this answer replaces it, so nothing jumps.
    setPending(true);
    try {
      onCreated(await createSpace(name));
    } catch (reason) {
      setError(errorMessage(reason));
      setPending(false);
    }
  };
  const form = (
    <form onSubmit={(event) => void submit(event)}>
      <NameField
        label="Space name"
        value={name}
        onChange={(value) => {
          setName(value);
          setError(undefined);
        }}
      />
      {error && (
        <p className="space-form-error" role="alert">
          {error}
        </p>
      )}
      <div className="space-dialog-actions">
        {onCancel && (
          <button type="button" className="secondary" disabled={pending} onClick={onCancel}>
            Cancel
          </button>
        )}
        <button type="submit" className="primary" disabled={pending || disabled || !name.trim()}>
          <PendingLabel pending={pending} label="Create space" pendingLabel="Creating…" />
        </button>
      </div>
    </form>
  );
  const inviteForm = onJoined && (
    <LazyBoundary>
      <JoinInviteLinkForm disabled={pending} onJoined={onJoined} />
    </LazyBoundary>
  );
  return onCancel ? (
    <Dialog title="Create a space" dismissOnBackdrop={!pending} onClose={onCancel}>
      {form}
      {inviteForm}
    </Dialog>
  ) : (
    <>
      {form}
      {inviteForm}
    </>
  );
}

/** First-space setup's way out: open direct messages or log out, as on the profile step and native apps. */
function FirstSpaceLogout({
  onOpenDirects,
  openingDirects = false,
}: {
  onOpenDirects?: () => void;
  openingDirects?: boolean;
}) {
  const [loggingOut, setLoggingOut] = useState(false);
  const [error, setError] = useState<string>();
  return (
    <div className="mt-8 flex flex-wrap items-center justify-between gap-x-4 gap-y-2 border-t border-border pt-3 text-[.85rem]">
      {onOpenDirects ? (
        <button
          className="-ml-2 min-h-11 cursor-pointer rounded-control border-0 bg-transparent px-2 text-content-muted transition-colors hover:text-content focus-visible:outline-2 focus-visible:outline-terracotta focus-visible:outline-offset-2 disabled:cursor-wait"
          type="button"
          disabled={loggingOut || openingDirects}
          onClick={onOpenDirects}
        >
          {openingDirects ? "Opening direct messages…" : "Open direct messages"}
        </button>
      ) : (
        <span />
      )}
      <div className="flex flex-wrap items-center justify-end gap-x-4">
        {error && (
          <p className="m-0 text-[var(--error-text)]" role="alert">
            {error}
          </p>
        )}
        <button
          className="-mr-2 min-h-11 cursor-pointer rounded-control border-0 bg-transparent px-2 text-content-muted transition-colors hover:text-content focus-visible:outline-2 focus-visible:outline-terracotta focus-visible:outline-offset-2 disabled:cursor-wait"
          type="button"
          disabled={loggingOut}
          onClick={() => {
            setLoggingOut(true);
            setError(undefined);
            logout().then(
              () => window.location.assign("/"),
              () => {
                // Stay signed in and say so, instead of a click that silently did nothing.
                setLoggingOut(false);
                setError("Couldn’t log out. Check your connection and try again.");
              },
            );
          }}
        >
          {loggingOut ? "Logging out…" : "Log out"}
        </button>
      </div>
    </div>
  );
}

function CreateSpaceDialog({
  onClose,
  onCreated,
  onJoined,
}: {
  onClose: () => void;
  onCreated: (space: Space) => void;
  onJoined: (space: Space, channelId: string | null) => void;
}) {
  return <CreateSpaceForm onCancel={onClose} onCreated={onCreated} onJoined={onJoined} />;
}

const CATEGORY_LIMIT = 50;
const COLLAPSED_CATEGORIES_KEY = "caper:collapsed-categories";

/** Category ids this browser keeps collapsed, across spaces and reloads. */
function useCollapsedCategories() {
  const [ids, setIds] = useState<string[]>([]);
  useEffect(() => {
    try {
      const saved: unknown = JSON.parse(localStorage.getItem(COLLAPSED_CATEGORIES_KEY) ?? "[]");
      if (Array.isArray(saved)) setIds(saved.filter((id): id is string => typeof id === "string"));
    } catch {
      /* Optional preference. */
    }
  }, []);
  const update = (change: (ids: string[]) => string[]) =>
    setIds((current) => {
      const next = change(current);
      try {
        localStorage.setItem(COLLAPSED_CATEGORIES_KEY, JSON.stringify(next));
      } catch {
        /* Optional preference. */
      }
      return next;
    });
  return [ids, update] as const;
}

function CategorySelect({
  categories,
  value,
  onChange,
}: {
  categories: ChannelCategory[];
  value: string | undefined;
  onChange: (value: string | undefined) => void;
}) {
  if (!categories.length) return null;
  return (
    <label className="space-field">
      <span>Category</span>
      <select
        className="category-select"
        value={value ?? ""}
        onChange={(event) => onChange(event.target.value || undefined)}
      >
        <option value="">No category</option>
        {categories.map((category) => (
          <option key={category.id} value={category.id}>
            {category.emoji ? `${category.emoji} ${category.name}` : category.name}
          </option>
        ))}
      </select>
    </label>
  );
}

/** Creates a category, or edits or deletes one: a name and an optional emoji. */
function CategoryDialog({
  spaceId,
  category,
  onClose,
  onSaved,
  onDeleted,
}: {
  spaceId: string;
  category?: ChannelCategory;
  onClose: () => void;
  onSaved: (category: ChannelCategory) => void;
  onDeleted: (id: string) => void;
}) {
  const [name, setName] = useState(category?.name ?? "");
  const [emoji, setEmoji] = useState(category?.emoji);
  const [error, setError] = useState<string>();
  const [pending, setPending] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!name.trim()) return setError("Enter a category name.");
    setPending(true);
    try {
      onSaved(
        category ? await updateCategory(spaceId, category.id, name, emoji) : await createCategory(spaceId, name, emoji),
      );
    } catch (reason) {
      setError(errorMessage(reason));
      setPending(false);
    }
  };
  return (
    <Dialog
      title={category ? "Edit category" : "Create a category"}
      description="Group related channels under a heading in the sidebar."
      dismissOnBackdrop={!pending}
      onClose={onClose}
    >
      <form onSubmit={(event) => void submit(event)}>
        <label className="space-field">
          <span>Category name</span>
          <span className="category-name-input">
            <EmojiButton
              label={emoji ? "Change emoji" : "Add emoji"}
              disabled={pending}
              onSelect={(value) => {
                setEmoji(value);
                setError(undefined);
              }}
            />
            {emoji && (
              <button
                type="button"
                className="category-emoji-choice"
                aria-label={`Remove emoji ${emoji}`}
                title="Remove emoji"
                disabled={pending}
                onClick={() => setEmoji(undefined)}
              >
                <img src={emojiAsset(emojiCode(emoji))} width={20} height={20} alt={emoji} />
              </button>
            )}
            <input
              autoFocus
              data-initial-focus
              value={name}
              maxLength={50}
              autoComplete="off"
              placeholder="Projects"
              onChange={(event) => {
                setName(event.target.value);
                setError(undefined);
              }}
            />
          </span>
        </label>
        {error && (
          <p className="space-form-error" role="alert">
            {error}
          </p>
        )}
        <SubmitRow
          pending={pending}
          label={category ? "Save" : "Create category"}
          pendingLabel={category ? "Saving…" : "Creating…"}
          onCancel={onClose}
        />
      </form>
      {category && (
        <section className="danger-zone">
          <h3>Delete category</h3>
          <p>Its channels stay in the space, listed without a category.</p>
          <button className="danger-outline" type="button" disabled={pending} onClick={() => setConfirmDelete(true)}>
            <Trash2 aria-hidden="true" />
            Delete category
          </button>
        </section>
      )}
      {category && confirmDelete && (
        <DeleteConfirmation
          kind="category"
          name={category.name}
          onClose={() => setConfirmDelete(false)}
          onDelete={async () => {
            await deleteCategory(spaceId, category.id);
            onDeleted(category.id);
          }}
        />
      )}
    </Dialog>
  );
}

function CreateChannelDialog({
  space,
  initialCategory,
  onClose,
  onCreated,
}: {
  space: SpaceDetail;
  initialCategory?: string;
  onClose: () => void;
  onCreated: (channel: Channel) => void;
}) {
  const [name, setName] = useState("");
  const [privateChannel, setPrivateChannel] = useState(false);
  const [category, setCategory] = useState(initialCategory);
  const [error, setError] = useState<string>();
  const [pending, setPending] = useState(false);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const channelName = name.replace(/-$/, "");
    const invalid = channelNameError(channelName);
    if (invalid) return setError(invalid);
    setPending(true);
    try {
      onCreated(await createChannel(space.space.id, channelName, privateChannel, category));
    } catch (reason) {
      setError(errorMessage(reason));
      setPending(false);
    }
  };
  return (
    <Dialog title="Create a channel" dismissOnBackdrop={!pending} onClose={onClose}>
      <form onSubmit={(event) => void submit(event)}>
        <NameField
          channel
          showIcon
          privateChannel={privateChannel}
          label="Channel name"
          value={name}
          onChange={(value) => {
            setName(value);
            setError(undefined);
          }}
        />
        <p className="channel-name-guidance">Pick a short, clear name for this channel.</p>
        <CategorySelect categories={space.categories ?? []} value={category} onChange={setCategory} />
        <ChannelPrivacy spaceName={space.space.name} checked={privateChannel} onChange={setPrivateChannel} />
        {error && (
          <p className="space-form-error" role="alert">
            {error}
          </p>
        )}
        <SubmitRow pending={pending} label="Create channel" pendingLabel="Creating…" onCancel={onClose} />
      </form>
    </Dialog>
  );
}

function LeaveSpaceDialog({
  space,
  account,
  onClose,
  onLeft,
}: {
  space: Space;
  account: Account;
  onClose: () => void;
  onLeft: () => void;
}) {
  const [error, setError] = useState<string>();
  const [pending, setPending] = useState(false);
  return (
    <Dialog
      title={`Leave ${space.name}?`}
      description="You’ll lose access to its channels and messages. Someone with permission can invite you back later."
      dismissOnBackdrop={!pending}
      onClose={onClose}
    >
      <form
        onSubmit={(event) => {
          event.preventDefault();
          setPending(true);
          void removeSpaceMember(space.id, account.id)
            .then(onLeft)
            .catch((reason) => {
              setError(errorMessage(reason));
              setPending(false);
            });
        }}
      >
        {error && (
          <p className="space-form-error" role="alert">
            {error}
          </p>
        )}
        <SubmitRow pending={pending} label="Leave space" pendingLabel="Leaving…" destructive onCancel={onClose} />
      </form>
    </Dialog>
  );
}

/** Removing someone is easy to do by accident and hard for them to undo. */
function RemoveMemberDialog({
  title,
  description,
  onClose,
  onRemove,
}: {
  title: string;
  description: string;
  onClose: () => void;
  onRemove: () => Promise<void>;
}) {
  const [error, setError] = useState<string>();
  const [pending, setPending] = useState(false);
  const submitting = useRef(false);
  return (
    <Dialog
      title={title}
      dismissOnBackdrop={!pending}
      onClose={() => {
        if (!submitting.current) onClose();
      }}
    >
      <div className="delete-confirmation">
        <p>{description}</p>
        {error && (
          <p className="space-form-error" role="alert">
            {error}
          </p>
        )}
        <div className="space-dialog-actions">
          <button type="button" className="secondary" data-initial-focus disabled={pending} onClick={onClose}>
            Cancel
          </button>
          <button
            type="button"
            className="danger"
            disabled={pending}
            onClick={() => {
              if (submitting.current) return;
              submitting.current = true;
              setPending(true);
              void onRemove()
                .then(onClose)
                .catch((reason) => {
                  setError(errorMessage(reason));
                  submitting.current = false;
                  setPending(false);
                });
            }}
          >
            <PendingLabel pending={pending} label="Remove" pendingLabel="Removing…" />
          </button>
        </div>
      </div>
    </Dialog>
  );
}

function MemberManager({
  members: memberSnapshots,
  invitations: invitationSnapshots,
  channel = false,
  onCancel,
  onAdd,
  onRemove,
  removalCopy,
  pending,
  loading = false,
  suggestions,
  inviteOnly = false,
  canAdd = true,
  canCancel = true,
  canRemove = (member) => !member.owner,
  nameColor,
  renderRoles,
}: {
  members: Member[];
  invitations?: Member[];
  inviteOnly?: boolean;
  /** Invite (or grant) by username; without it the list is read-only. */
  canAdd?: boolean;
  /** Cancel a pending invitation. */
  canCancel?: boolean;
  canRemove?: (member: Member) => boolean;
  /** A member's highest colored role, for their name. */
  nameColor?: (member: Member) => string | undefined;
  /** The member's role checkboxes, when the viewer can assign roles. */
  renderRoles?: (member: Member) => ReactNode;
  /** A private channel's grants rather than the space's members. */
  channel?: boolean;
  onCancel?: (member: Member) => Promise<void>;
  onAdd: (username: string) => Promise<void>;
  onRemove: (member: Member) => Promise<void>;
  /** Confirmation title and body for removing this member. */
  removalCopy: (member: Member) => { title: string; description: string };
  pending: boolean;
  loading?: boolean;
  /** People the field suggests: without members; pending invitees are marked as invited. */
  suggestions?: MentionCandidate[];
}) {
  const account = useSyncExternalStore(subscribeAccount, getRememberedAccount, () => undefined);
  const profiles = useSyncExternalStore(subscribeProfiles, getProfiles, getServerProfiles);
  const members = memberSnapshots.map((member) => withLatestProfile(member, account, profiles));
  const invitations = invitationSnapshots?.map((member) => withLatestProfile(member, account, profiles));
  const [username, setUsername] = useState("");
  const [error, setError] = useState<string>();
  const [success, setSuccess] = useState<string>();
  const [removing, setRemoving] = useState<Member>();
  const [rolesOpen, setRolesOpen] = useState<string>();
  const matches = usePeopleSuggestions({
    value: username,
    people: suggestions,
    onChoose: (value) => {
      setUsername(value);
      setError(undefined);
      setSuccess(undefined);
    },
  });
  const submitting = useRef(false);
  const input = useRef<HTMLInputElement>(null);
  // The input is disabled while a request runs, so it loses focus. Return focus
  // once it is enabled again so several people can be invited in a row.
  const refocus = useRef(false);
  useEffect(() => {
    if (pending || !refocus.current) return;
    refocus.current = false;
    input.current?.focus();
  });
  return (
    <section className="member-manager">
      {!!invitations?.length && (
        <>
          <div className="dialog-section-heading">
            <h3>Pending invitations</h3>
            <span>{invitations.length}</span>
          </div>
          <ul>
            {invitations.map((member) => (
              <li key={member.id}>
                <span className="member-avatar" aria-hidden="true">
                  <Avatar person={member} name={member.displayName} />
                </span>
                <span>
                  <strong>{member.displayName}</strong>
                  <small>@{member.username} · Invited</small>
                </span>
                {canCancel && (
                  <button
                    type="button"
                    disabled={pending}
                    onClick={() => {
                      // This row (and its button) goes; continue in the username field.
                      refocus.current = true;
                      void onCancel?.(member).catch((reason) => setError(errorMessage(reason)));
                    }}
                    aria-label={`Cancel invite for ${member.displayName}`}
                  >
                    Cancel invite
                  </button>
                )}
              </li>
            ))}
          </ul>
        </>
      )}
      <div className="dialog-section-heading">
        <h3>{inviteOnly ? "Or invite by username" : "Members"}</h3>
        {!loading && !inviteOnly && <span>{members.length}</span>}
      </div>
      {canAdd && (
        <form
          className="member-add"
          onSubmit={(event) => {
            event.preventDefault();
            if (submitting.current || pending) return;
            const invalid = usernameError(username);
            if (invalid) return setError(invalid);
            if (invitations && members.some((member) => member.username === username))
              return setError(
                channel ? "This person already has access to this channel." : "This person is already in the space.",
              );
            if (invitations?.some((member) => member.username === username))
              return setError("This person already has a pending invitation.");
            submitting.current = true;
            refocus.current = true;
            setError(undefined);
            setSuccess(undefined);
            void onAdd(username)
              .then(() => {
                setUsername("");
                setSuccess(invitations ? "Invitation sent. They must accept before joining." : "Added to channel.");
              })
              .catch((reason) => setError(errorMessage(reason)))
              .finally(() => {
                submitting.current = false;
              });
          }}
        >
          <label className="sr-only" htmlFor="member-username">
            Exact username
          </label>
          <input
            ref={input}
            id="member-username"
            value={username}
            autoComplete="off"
            autoCapitalize="none"
            autoCorrect="off"
            spellCheck={false}
            minLength={3}
            maxLength={32}
            pattern="[a-z0-9_]{3,32}"
            required
            disabled={pending}
            placeholder="Exact username"
            {...matches.input}
            onChange={(event) => {
              setUsername(normalizeUsername(event.target.value));
              setError(undefined);
              setSuccess(undefined);
            }}
          />
          <button type="submit" disabled={pending}>
            {invitations ? "Invite" : "Add"}
          </button>
          {matches.list}
        </form>
      )}
      {canAdd && (
        <p className="channel-name-guidance">
          3–32 lowercase letters, numbers, or underscores.{invitations && " Invitations expire after 7 days."}
        </p>
      )}
      {success && (
        <p className="channel-name-guidance" role="status">
          {success}
        </p>
      )}
      {error && (
        <p className="space-form-error" role="alert">
          {error}
        </p>
      )}
      {loading && (
        <p className="channel-name-guidance" role="status">
          Loading members…
        </p>
      )}
      {!inviteOnly && (
        <ul>
          {members.map((member) => {
            const roles = renderRoles?.(member);
            return (
              <Fragment key={member.id}>
                <li>
                  {/* TODO show status indicator */}
                  <span className="member-avatar" aria-hidden="true">
                    <Avatar person={member} name={member.displayName} />
                  </span>
                  <span>
                    <strong style={{ color: nameColor?.(member) }}>{member.displayName}</strong>
                    <small>
                      @{member.username}
                      {member.owner ? " · Owner" : ""}
                    </small>
                  </span>
                  <span className="member-manager-actions">
                    {roles && (
                      <button
                        type="button"
                        aria-expanded={rolesOpen === member.id}
                        aria-label={`Roles for ${member.displayName}`}
                        onClick={() => setRolesOpen((open) => (open === member.id ? undefined : member.id))}
                      >
                        Roles
                      </button>
                    )}
                    {canRemove(member) && (
                      <button
                        type="button"
                        disabled={pending}
                        aria-label={`Remove ${member.displayName}`}
                        onClick={() => setRemoving(member)}
                      >
                        Remove
                      </button>
                    )}
                  </span>
                </li>
                {roles && rolesOpen === member.id && <li className="member-roles-row">{roles}</li>}
              </Fragment>
            );
          })}
        </ul>
      )}
      {removing && (
        <RemoveMemberDialog
          {...removalCopy(removing)}
          onClose={() => setRemoving(undefined)}
          onRemove={async () => {
            await onRemove(removing);
            // The removed row (and its button) is gone; continue in the username field.
            refocus.current = true;
          }}
        />
      )}
    </section>
  );
}

function ManageSpaceDialog({
  detail,
  account,
  inviteOnly = false,
  inviteChannelId,
  people,
  onClose,
  onChanged,
  onDeleted,
}: {
  detail: SpaceDetail;
  account: Account | undefined;
  inviteOnly?: boolean;
  inviteChannelId?: string;
  /** Known accounts (`GET /api/people`) the invite field suggests; undefined until loaded. */
  people?: Person[];
  onClose: () => void;
  onChanged: (detail: SpaceDetail) => void;
  onDeleted: () => void;
}) {
  const [name, setName] = useState(detail.space.name);
  const [members, setMembers] = useState(detail.members);
  const [invitations, setInvitations] = useState<Member[]>([]);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [error, setError] = useState<string>();
  const [pending, setPending] = useState(false);
  const nameForm = useRef<HTMLFormElement>(null);
  const refocusName = useNameRefocus(nameForm, pending);
  // Every control follows the viewer's space permissions; only the owner deletes the space.
  const bits = spaceBits(detail.space, account?.id);
  const owner = !!account && detail.space.ownerId === account.id;
  const roles = detail.roles ?? [];
  const rank = viewerRank(owner, detail.members.find((member) => member.id === account?.id)?.roleIds, roles);
  const authority: RoleAuthority = { bits, rank };
  const manageSpace = has(bits, "MANAGE_SPACE");
  const createInvites = has(bits, "CREATE_INVITES");
  const manageInvites = has(bits, "MANAGE_INVITES");
  const viewSettings = has(bits, "VIEW_SETTINGS");
  const seesInvites = createInvites || manageInvites || viewSettings;
  const assignable = assignableRoles(authority, roles);
  useEffect(() => {
    if (!seesInvites) return;
    let current = true;
    void listSpaceInvitations(detail.space.id)
      .then((result) => {
        if (current) setInvitations(result.members);
      })
      .catch((reason) => {
        if (current) setError(errorMessage(reason));
      });
    return () => {
      current = false;
    };
  }, [detail.space.id, seesInvites]);
  const run = async (action: () => Promise<void>) => {
    setPending(true);
    setError(undefined);
    try {
      await action();
    } finally {
      setPending(false);
    }
  };
  return (
    <Dialog
      title={inviteOnly ? `Invite people to ${detail.space.name}` : "Space settings"}
      description={
        inviteOnly
          ? "Share a link or invite someone by username."
          : "Manage this space’s name, icon, emoji, roles, invite links, and members."
      }
      onClose={onClose}
      width="wide"
      // A stray click outside must not throw away an unsaved name.
      dismissOnBackdrop={!pending && name === detail.space.name}
    >
      {!inviteOnly && manageSpace && (
        <form
          ref={nameForm}
          onSubmit={(event) => {
            event.preventDefault();
            const invalid = spaceNameError(name);
            if (invalid) return setError(invalid);
            refocusName.current = true;
            void run(async () => {
              const space = await updateSpace(detail.space.id, name);
              setName(space.name);
              onChanged({ ...detail, space, members });
            }).catch((reason) => setError(errorMessage(reason)));
          }}
        >
          <fieldset disabled={pending}>
            <NameField
              label="Space name"
              focus={false}
              value={name}
              onChange={(value) => {
                setName(value);
                setError(undefined);
              }}
            />
            <div className="inline-save">
              <button className="secondary" disabled={pending || name.trim() === detail.space.name} type="submit">
                Save name
              </button>
            </div>
          </fieldset>
        </form>
      )}
      {error && (
        <p className="space-form-error" role="alert">
          {error}
        </p>
      )}
      {!inviteOnly && manageSpace && (
        <div className="space-icon-section">
          <LazyBoundary>
            <SpaceIconSettings
              space={detail.space}
              onChanged={(space) => onChanged({ ...detail, space: withSpaceIcon(detail.space, space), members })}
            />
          </LazyBoundary>
        </div>
      )}
      {!inviteOnly && (
        <LazyBoundary>
          <SpaceEmojiSettings spaceId={detail.space.id} selfId={getRememberedAccount()?.id} />
        </LazyBoundary>
      )}
      {(inviteOnly ? createInvites : seesInvites) && (
        <LazyBoundary>
          <InviteLinkManager
            key={`${detail.space.id}-${inviteChannelId ?? "default"}`}
            spaceId={detail.space.id}
            channels={detail.channels}
            prepareDefault={inviteOnly}
            channelId={inviteChannelId}
          />
        </LazyBoundary>
      )}
      {!inviteOnly && (manageInvites || viewSettings) && (
        <LazyBoundary>
          <VanityLinkSettings spaceId={detail.space.id} />
        </LazyBoundary>
      )}
      {!inviteOnly && manageSpace && (
        <JoinMessageSettings detail={detail} onChanged={(joinChannelId) => onChanged({ ...detail, joinChannelId })} />
      )}
      {!inviteOnly && !!roles.length && (
        <LazyBoundary>
          <RolesSection
            spaceId={detail.space.id}
            roles={roles}
            members={members}
            complete={members.length >= (detail.memberCount ?? members.length)}
            authority={authority}
            onChanged={(next) => onChanged({ ...detail, roles: next, members })}
          />
        </LazyBoundary>
      )}
      <MemberManager
        inviteOnly={inviteOnly}
        canAdd={createInvites}
        canCancel={manageInvites}
        canRemove={(member) =>
          has(bits, "REMOVE_MEMBERS") &&
          !member.owner &&
          member.id !== account?.id &&
          viewerRank(false, member.roleIds, roles) < rank
        }
        nameColor={(member) => memberColor(member.roleIds, roles)}
        renderRoles={
          assignable.length
            ? (member) => (
                <LazyBoundary>
                  <MemberRoles
                    spaceId={detail.space.id}
                    member={member}
                    roles={roles}
                    authority={authority}
                    onChanged={(roleIds) => {
                      const next = members.map((item) => (item.id === member.id ? { ...item, roleIds } : item));
                      setMembers(next);
                      onChanged({ ...detail, members: next });
                    }}
                  />
                </LazyBoundary>
              )
            : undefined
        }
        members={members}
        invitations={invitations}
        suggestions={withInvited(excludePeople(people ?? [], members, invitations), invitations)}
        pending={pending}
        onAdd={(username) =>
          run(async () => {
            const member = await addSpaceMember(detail.space.id, username);
            setInvitations((current) => [...current.filter((item) => item.id !== member.id), member]);
          })
        }
        onCancel={(member) =>
          run(async () => {
            await cancelSpaceInvitation(detail.space.id, member.id);
            setInvitations((current) => current.filter((item) => item.id !== member.id));
          })
        }
        removalCopy={(member) => ({
          title: `Remove ${member.displayName}?`,
          description: `They’ll lose access to ${detail.space.name} and its channels and can’t rejoin with an invite link. You can invite them again by username later.`,
        })}
        onRemove={async (member) =>
          run(async () => {
            await removeSpaceMember(detail.space.id, member.id);
            const next = members.filter((item) => item.id !== member.id);
            setMembers(next);
            onChanged({ ...detail, members: next });
          })
        }
      />
      {!inviteOnly && has(bits, "VIEW_AUDIT_LOG") && (
        <LazyBoundary>
          <AuditLog spaceId={detail.space.id} channels={detail.channels} />
        </LazyBoundary>
      )}
      {!inviteOnly && owner && (
        <section className="danger-zone">
          <h3>Delete space</h3>
          <p>Delete this space and all its channels for every member.</p>
          <button className="danger-outline" type="button" disabled={pending} onClick={() => setConfirmDelete(true)}>
            <Trash2 aria-hidden="true" />
            Delete space
          </button>
        </section>
      )}
      {confirmDelete && (
        <DeleteConfirmation
          kind="space"
          name={detail.space.name}
          onClose={() => setConfirmDelete(false)}
          onDelete={async () => {
            await deleteSpace(detail.space.id);
            onDeleted();
          }}
        />
      )}
    </Dialog>
  );
}

function ManageChannelDialog({
  detail,
  account,
  channel,
  onClose,
  onChanged,
  onDeleted,
}: {
  detail: SpaceDetail;
  account: Account | undefined;
  channel: Channel;
  onClose: () => void;
  onChanged: (channel: Channel) => void;
  onDeleted: () => void;
}) {
  const [name, setName] = useState(channel.name);
  const [privateChannel, setPrivateChannel] = useState(channel.private);
  const liveCategory = detail.categories?.some((item) => item.id === channel.categoryId)
    ? channel.categoryId
    : undefined;
  const [category, setCategory] = useState(liveCategory);
  const [members, setMembers] = useState<Member[]>([]);
  const [invitations, setInvitations] = useState<Member[]>([]);
  const [membersLoaded, setMembersLoaded] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [error, setError] = useState<string>();
  const [pending, setPending] = useState(false);
  const overview = useRef<HTMLFormElement>(null);
  const refocusName = useNameRefocus(overview, pending);
  const dirty = name !== channel.name || privateChannel !== channel.private || category !== liveCategory;
  const bits = spaceBits(detail.space, account?.id);
  const manageChannels = has(bits, "MANAGE_CHANNELS");
  const manageRoles = has(bits, "MANAGE_ROLES");
  const viewPermissions = manageRoles || has(bits, "VIEW_SETTINGS");
  const run = async (action: () => Promise<void>) => {
    setPending(true);
    setError(undefined);
    try {
      await action();
    } finally {
      setPending(false);
    }
  };
  useEffect(() => {
    if (!channel.private || !viewPermissions) return;
    let current = true;
    void listChannelMembers(detail.space.id, channel.id)
      .then((value) => {
        if (!current) return;
        setMembers(value.members);
        setInvitations(value.invitations ?? []);
      })
      .catch((reason) => {
        if (current) setError(errorMessage(reason));
      })
      .finally(() => {
        if (current) setMembersLoaded(true);
      });
    return () => {
      current = false;
    };
  }, [channel.id, channel.private, detail.space.id, viewPermissions]);
  return (
    <Dialog title="Channel settings" onClose={onClose} width="wide" dismissOnBackdrop={!dirty && !pending}>
      <form
        ref={overview}
        id="channel-overview"
        onSubmit={(event) => {
          event.preventDefault();
          if (pending || !dirty) return;
          const channelName = name.replace(/-$/, "");
          const invalid = channelNameError(channelName);
          if (invalid) return setError(invalid);
          refocusName.current = true;
          void run(async () => {
            if (category !== liveCategory) await setChannelCategory(detail.space.id, channel.id, category);
            const updated =
              channelName !== channel.name || privateChannel !== channel.private
                ? await updateChannel(detail.space.id, channel.id, channelName, privateChannel)
                : channel;
            setName(updated.name);
            onChanged({ ...updated, categoryId: category });
          }).catch((reason) => setError(errorMessage(reason)));
        }}
      >
        <fieldset disabled={pending || !manageChannels}>
          <NameField
            channel
            focus={false}
            label="Channel name"
            value={name}
            onChange={(value) => {
              setName(value);
              setError(undefined);
            }}
          />
          <CategorySelect categories={detail.categories ?? []} value={category} onChange={setCategory} />
          <ChannelPrivacy spaceName={detail.space.name} checked={privateChannel} onChange={setPrivateChannel} />
        </fieldset>
      </form>
      {error && (
        <p className="space-form-error" role="alert">
          {error}
        </p>
      )}
      {channel.private && viewPermissions && (
        <MemberManager
          canAdd={manageRoles}
          canCancel={manageRoles}
          canRemove={(member) => manageRoles && !member.owner}
          loading={!membersLoaded}
          members={members}
          invitations={invitations}
          // Grants require space membership; the owner always has access.
          suggestions={
            membersLoaded
              ? withInvited(
                  excludePeople(detail.members, members, invitations, [{ id: detail.space.ownerId }]),
                  invitations,
                )
              : undefined
          }
          channel
          pending={pending}
          onAdd={async (username) =>
            run(async () => {
              const member = await addChannelMember(detail.space.id, channel.id, username);
              setInvitations((current) => [...current.filter((item) => item.id !== member.id), member]);
            })
          }
          onCancel={(member) =>
            run(async () => {
              await removeChannelMember(detail.space.id, channel.id, member.id);
              setInvitations((items) => items.filter((item) => item.id !== member.id));
            })
          }
          removalCopy={(member) => ({
            title: `Remove ${member.displayName} from #${channel.name}?`,
            description: "They’ll lose access to this private channel. You can add them again later.",
          })}
          onRemove={async (member) =>
            run(async () => {
              await removeChannelMember(detail.space.id, channel.id, member.id);
              setMembers((current) => current.filter((item) => item.id !== member.id));
            })
          }
        />
      )}
      {viewPermissions && !!detail.roles?.length && (
        <LazyBoundary>
          <ChannelPermissions
            spaceId={detail.space.id}
            channelId={channel.id}
            roles={detail.roles}
            members={detail.members}
            canEdit={manageRoles}
            bits={bits}
          />
        </LazyBoundary>
      )}
      {manageChannels && (
        <section className="danger-zone">
          <h3>Delete channel</h3>
          <p>Delete this channel for everyone in the space.</p>
          <button className="danger-outline" type="button" disabled={pending} onClick={() => setConfirmDelete(true)}>
            <Trash2 aria-hidden="true" />
            Delete channel
          </button>
        </section>
      )}
      <footer className="channel-save-bar" aria-hidden={!dirty} inert={!dirty}>
        <span role="status">You have unsaved changes.</span>
        <div>
          <button
            type="button"
            className="secondary"
            disabled={pending}
            onClick={() => {
              setName(channel.name);
              setPrivateChannel(channel.private);
              setCategory(liveCategory);
              setError(undefined);
            }}
          >
            Reset
          </button>
          <button type="submit" form="channel-overview" className="primary" disabled={pending}>
            {pending ? "Saving…" : "Save changes"}
          </button>
        </div>
      </footer>
      {confirmDelete && (
        <DeleteConfirmation
          kind="channel"
          name={channel.name}
          onClose={() => setConfirmDelete(false)}
          onDelete={async () => {
            await deleteChannel(detail.space.id, channel.id);
            onDeleted();
          }}
        />
      )}
    </Dialog>
  );
}

/**
 * Starts a DM with one person, or a group with several. Chosen people become
 * pills inside the field, ahead of the text you type next. Anyone can be found
 * by exact username for a DM; groups take people you have an accepted DM with,
 * and the server refuses anyone else.
 */
function StartDirectDialog({
  people,
  account,
  directs,
  onClose,
  onCreated,
}: {
  /** Known accounts (`GET /api/people`) the field suggests; undefined until loaded. */
  people?: Person[];
  account: Account | undefined;
  directs: DirectConversation[];
  onClose: () => void;
  onCreated: (conversation: DirectConversation) => void;
}) {
  const fieldId = useId();
  const input = useRef<HTMLInputElement>(null);
  const [username, setUsername] = useState("");
  const [pending, setPending] = useState<"find" | "open">();
  const [error, setError] = useState<string>();
  const [chosen, setChosen] = useState<Person[]>([]);
  // An existing group has exactly these people: open it, or start another.
  const [existing, setExisting] = useState<DirectConversation>();
  const full = chosen.length >= GROUP_MEMBER_LIMIT - 1;
  // You may message yourself, but the server leaves you out of groups.
  const others = (list: Person[]) => list.filter((person) => person.id !== account?.id);
  const typed = people?.find((person) => person.username === username);
  const typedCounts = !!username && !(typed && (typed.id === account?.id || chosen.some((p) => p.id === typed.id)));
  const group = others(chosen).length + (typedCounts ? 1 : 0) > 1;
  const edited = () => {
    setError(undefined);
    setExisting(undefined);
  };
  const add = (person: Person) => {
    setChosen((current) =>
      current.some((item) => item.id === person.id) || current.length >= GROUP_MEMBER_LIMIT - 1
        ? current
        : [...current, person],
    );
    setUsername("");
    edited();
    input.current?.focus();
  };
  const matches = usePeopleSuggestions({
    value: username,
    people: pending
      ? undefined
      : people?.filter((person) => person.id !== account?.id && !chosen.some((item) => item.id === person.id)),
    onChoose: (value) => {
      const person = people?.find((item) => item.username === value);
      if (person) add(person);
    },
  });
  /** The typed username's person: a known one at once, anyone else by lookup. */
  const resolve = async () => {
    const invalid = usernameError(username);
    if (invalid) return void setError(invalid);
    if (typed) return typed;
    setPending("find");
    setError(undefined);
    try {
      return await lookupDirectPerson(username);
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setPending(undefined);
    }
  };
  const start = (list: Person[], separate: boolean) => {
    const targets = others(list);
    if (targets.length > 1 && !separate && account) {
      const match = groupWith(directs, [account.id, ...targets.map((person) => person.id)]);
      if (match) return setExisting(match);
    }
    setPending("open");
    setError(undefined);
    const action =
      targets.length > 1
        ? createGroupConversation(
            targets.map((person) => person.username),
            separate,
          )
        : createDirectConversation((targets[0] ?? list[0]).username);
    void action
      .then(onCreated)
      .catch((reason) => setError(errorMessage(reason)))
      .finally(() => setPending(undefined));
  };
  return (
    <Dialog
      title="New message"
      description="Message one person, or add more to start a group of up to 10."
      dismissOnBackdrop={!pending}
      closeDisabled={!!pending}
      onClose={onClose}
    >
      <form
        className="start-direct-form"
        onSubmit={(event) => {
          event.preventDefault();
          if (pending) return;
          // A username still in the field joins the conversation too.
          void (async () => {
            let list = chosen;
            if (username) {
              const person = await resolve();
              if (!person) return;
              add(person);
              if (!list.some((item) => item.id === person.id)) list = [...list, person];
            }
            if (list.length) start(list, false);
          })();
        }}
      >
        <div className="space-field">
          <label htmlFor={fieldId}>To</label>
          {/* Clicking the field's empty space types into it, as on a real input. */}
          <div
            className="start-direct-field"
            onPointerDown={(event) => {
              if (event.target !== event.currentTarget) return;
              event.preventDefault();
              input.current?.focus();
            }}
          >
            {chosen.length > 0 && (
              <ul aria-label="People in this conversation">
                {chosen.map((person) => (
                  <li key={person.id}>
                    <span className="direct-avatar" aria-hidden="true">
                      <Avatar person={person} name={person.displayName} />
                    </span>
                    <span title={`@${person.username}`}>{person.displayName}</span>
                    <button
                      type="button"
                      aria-label={`Remove ${person.displayName}`}
                      title="Remove"
                      disabled={!!pending}
                      onClick={() => {
                        setChosen((current) => current.filter((item) => item.id !== person.id));
                        edited();
                        input.current?.focus();
                      }}
                    >
                      <X aria-hidden="true" />
                    </button>
                  </li>
                ))}
              </ul>
            )}
            <input
              ref={input}
              id={fieldId}
              autoFocus
              data-initial-focus
              autoComplete="off"
              value={username}
              readOnly={!!pending || full}
              placeholder={full ? "Groups hold up to 10 people" : chosen.length ? "Add someone else" : "@username"}
              {...matches.input}
              onKeyDown={(event) => {
                matches.input.onKeyDown(event);
                if (event.defaultPrevented || event.nativeEvent.isComposing || pending) return;
                if (event.key === "Enter" && username) {
                  // Enter turns the typed name into a pill; on an empty field it opens the conversation.
                  event.preventDefault();
                  void resolve().then((person) => person && add(person));
                } else if (event.key === "Backspace" && !username && chosen.length) {
                  event.preventDefault();
                  setChosen((current) => current.slice(0, -1));
                  edited();
                }
              }}
              onChange={(event) => {
                setUsername(normalizeUsername(event.target.value));
                edited();
              }}
            />
          </div>
        </div>
        {matches.list}
        <div className="start-direct-error" aria-live="polite" aria-atomic="true">
          {error ? (
            <p className="space-form-error">{error}</p>
          ) : existing ? (
            <div className="start-direct-existing">
              <p>You already have a group with these people.</p>
              <div>
                <button type="button" className="secondary" disabled={!!pending} onClick={() => onCreated(existing)}>
                  Open {directTitle(existing)}
                </button>
                <button type="button" className="secondary" disabled={!!pending} onClick={() => start(chosen, true)}>
                  Start a new group
                </button>
              </div>
            </div>
          ) : null}
        </div>
        <SubmitRow
          pending={!!pending}
          label={group ? "Start group" : "Open conversation"}
          pendingLabel={pending === "find" ? "Finding…" : "Opening…"}
          disabled={username ? !!usernameError(username) : !chosen.length}
          onCancel={onClose}
        />
      </form>
    </Dialog>
  );
}

/** A group's name, members and who joins or leaves. Any member renames and adds; only the owner removes. */
function GroupSettingsDialog({
  conversation,
  account,
  people,
  onClose,
  onChanged,
  onLeave,
}: {
  conversation: DirectConversation;
  account: Account;
  people?: Person[];
  onClose: () => void;
  onChanged: (conversation: DirectConversation) => void;
  onLeave: () => void;
}) {
  const group = conversation.group!;
  const owner = group.ownerId === account.id;
  const [name, setName] = useState(group.name ?? "");
  const [username, setUsername] = useState("");
  const [pending, setPending] = useState<"name" | "add" | string>();
  const [error, setError] = useState<string>();
  const full = group.members.length >= GROUP_MEMBER_LIMIT;
  const matches = usePeopleSuggestions({
    value: username,
    people: people?.filter((person) => !group.members.some((member) => member.id === person.id)),
    onChoose: (value) => {
      setUsername(value);
      setError(undefined);
    },
  });
  const run = (key: string, task: () => Promise<DirectConversation | void>) => {
    if (pending) return;
    setPending(key);
    setError(undefined);
    void task()
      .then((updated) => {
        if (updated) onChanged(updated);
        if (key === "add") setUsername("");
      })
      .catch((reason) => setError(errorMessage(reason)))
      .finally(() => setPending(undefined));
  };
  return (
    <Dialog title="Group settings" dismissOnBackdrop={!pending} onClose={onClose}>
      <form
        className="group-name-form"
        onSubmit={(event) => {
          event.preventDefault();
          if (name.trim() === (group.name ?? "")) return;
          run("name", () => renameGroup(conversation.id, name));
        }}
      >
        <label className="space-field">
          Group name
          <input
            value={name}
            maxLength={80}
            placeholder={group.name ? undefined : group.title}
            disabled={!!pending}
            onChange={(event) => setName(event.target.value)}
          />
        </label>
        <p className="channel-name-guidance">Leave it empty to show members’ names. Everyone in the group sees it.</p>
        <div className="space-dialog-actions">
          <button type="submit" className="primary" disabled={!!pending || name.trim() === (group.name ?? "")}>
            {pending === "name" ? "Saving…" : "Save name"}
          </button>
        </div>
      </form>
      <section className="member-manager">
        <div className="dialog-section-heading">
          <h3>Members</h3>
          <span>
            {group.members.length} of {GROUP_MEMBER_LIMIT}
          </span>
        </div>
        <form
          className="member-add"
          onSubmit={(event) => {
            event.preventDefault();
            const invalid = usernameError(username);
            if (invalid) return setError(invalid);
            run("add", () => addGroupMembers(conversation.id, [username]));
          }}
        >
          <label className="sr-only" htmlFor="group-username">
            Exact username
          </label>
          <input
            id="group-username"
            value={username}
            autoComplete="off"
            autoCapitalize="none"
            spellCheck={false}
            disabled={!!pending || full}
            placeholder={full ? "Groups hold up to 10 people" : "Add by username"}
            {...matches.input}
            onChange={(event) => {
              setUsername(normalizeUsername(event.target.value));
              setError(undefined);
            }}
          />
          <button type="submit" disabled={!!pending || full || !username}>
            {pending === "add" ? "Adding…" : "Add"}
          </button>
          {matches.list}
        </form>
        <p className="channel-name-guidance">You can add people you already have a DM with.</p>
        {error && (
          <p className="space-form-error" role="alert">
            {error}
          </p>
        )}
        <ul>
          {group.members.map((member) => (
            <li key={member.id}>
              <span className="member-avatar" aria-hidden="true">
                <Avatar person={member} name={member.displayName} />
              </span>
              <span>
                <strong>{member.displayName}</strong>
                <small>
                  @{member.username}
                  {member.id === group.ownerId && " · Owner"}
                  {member.id === account.id && " · You"}
                </small>
              </span>
              {owner && member.id !== account.id && (
                <button
                  type="button"
                  disabled={!!pending}
                  aria-label={`Remove ${member.displayName} from the group`}
                  onClick={() =>
                    run(member.id, async () => {
                      await removeGroupMember(conversation.id, member.id);
                      const members = group.members.filter((item) => item.id !== member.id);
                      const updated: DirectConversation = {
                        ...conversation,
                        peer: undefined,
                        group: { ...group, members },
                      };
                      return updated;
                    })
                  }
                >
                  {pending === member.id ? "Removing…" : "Remove"}
                </button>
              )}
            </li>
          ))}
        </ul>
      </section>
      <section className="danger-zone">
        <button type="button" className="danger-outline" disabled={!!pending} onClick={onLeave}>
          Leave group
        </button>
      </section>
    </Dialog>
  );
}

/** Confirms leaving a group. Your messages stay; someone in it can add you back. */
function LeaveGroupDialog({
  conversation,
  account,
  onClose,
  onLeft,
}: {
  conversation: DirectConversation;
  account: Account;
  onClose: () => void;
  onLeft: () => void;
}) {
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string>();
  return (
    <Dialog
      title={`Leave ${directTitle(conversation)}?`}
      description="You’ll stop getting its messages and it leaves your list. Your messages stay, and anyone in the group can add you back."
      dismissOnBackdrop={!pending}
      onClose={onClose}
    >
      <form
        onSubmit={(event) => {
          event.preventDefault();
          setPending(true);
          void removeGroupMember(conversation.id, account.id)
            .then(onLeft)
            .catch((reason) => {
              setError(errorMessage(reason));
              setPending(false);
            });
        }}
      >
        {error && (
          <p className="space-form-error" role="alert">
            {error}
          </p>
        )}
        <SubmitRow pending={pending} label="Leave group" pendingLabel="Leaving…" destructive onCancel={onClose} />
      </form>
    </Dialog>
  );
}

/** Confirms a block. Blocking also declines any request they sent you. */
function BlockDialog({
  person,
  onClose,
  onBlocked,
}: {
  person: BlockedAccount;
  onClose: () => void;
  onBlocked: () => void;
}) {
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string>();
  return (
    <Dialog
      title={`Block ${person.displayName}?`}
      dismissOnBackdrop
      onClose={() => {
        if (!pending) onClose();
      }}
    >
      <div className="delete-confirmation">
        <p>
          You won’t see their messages unless you choose to, and they can’t send you DMs or requests. They aren’t told.
          You can unblock them in Edit profile.
        </p>
        {error && (
          <p className="space-form-error" role="alert">
            {error}
          </p>
        )}
        <div className="space-dialog-actions">
          <button type="button" className="secondary" data-initial-focus disabled={pending} onClick={onClose}>
            Cancel
          </button>
          <button
            type="button"
            className="danger"
            disabled={pending}
            onClick={() => {
              setPending(true);
              void block(person)
                .then(onBlocked)
                .catch((reason) => {
                  setError(errorMessage(reason));
                  setPending(false);
                });
            }}
          >
            <PendingLabel pending={pending} label="Block" pendingLabel="Blocking…" />
          </button>
        </div>
      </div>
    </Dialog>
  );
}

/** Shown instead of the composer while a request for you is open. */
function RequestBar({
  conversation,
  onAccept,
  onDecline,
  onBlock,
}: {
  conversation: PairConversation;
  onAccept: () => Promise<void>;
  onDecline: () => Promise<void>;
  onBlock: () => void;
}) {
  const [pending, setPending] = useState<"accept" | "decline">();
  const [error, setError] = useState<string>();
  const run = (action: "accept" | "decline", task: () => Promise<void>) => {
    if (pending) return;
    setPending(action);
    setError(undefined);
    void task()
      .catch((reason) => setError(errorMessage(reason)))
      .finally(() => setPending(undefined));
  };
  return (
    <div className="direct-request-bar" role="group" aria-label="Message request">
      <p>
        <strong>{conversation.peer.displayName}</strong> (@{conversation.peer.username}) wants to message you.
      </p>
      <div>
        <button type="button" className="primary" disabled={!!pending} onClick={() => run("accept", onAccept)}>
          {pending === "accept" ? "Accepting…" : "Accept"}
        </button>
        <button type="button" className="secondary" disabled={!!pending} onClick={() => run("decline", onDecline)}>
          {pending === "decline" ? "Declining…" : "Decline"}
        </button>
        {!conversation.peer.admin && !conversation.peer.team && (
          <button type="button" className="danger-outline" disabled={!!pending} onClick={onBlock}>
            Block
          </button>
        )}
      </div>
      {error && <p role="alert">{error}</p>}
    </div>
  );
}

function BlockedBar({ conversation }: { conversation: PairConversation }) {
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string>();
  return (
    <div className="direct-request-bar" role="group" aria-label="Blocked conversation">
      <p>You blocked @{conversation.peer.username}.</p>
      <div>
        <button
          type="button"
          className="secondary"
          disabled={pending}
          onClick={() => {
            setPending(true);
            setError(undefined);
            void unblock(conversation.peer.id)
              .catch((reason) => setError(errorMessage(reason)))
              .finally(() => setPending(false));
          }}
        >
          {pending ? "Unblocking…" : "Unblock"}
        </button>
      </div>
      {error && <p role="alert">{error}</p>}
    </div>
  );
}

function InvitationDialog({
  space,
  onClose,
  onAccepted,
  onDeclined,
}: {
  space: Space;
  onClose: () => void;
  onAccepted: (space: Space) => void;
  onDeclined: () => void;
}) {
  const [pending, setPending] = useState<"accept" | "decline">();
  const [error, setError] = useState<string>();
  const submitting = useRef(false);
  const respond = async (accept: boolean) => {
    if (submitting.current) return;
    submitting.current = true;
    setPending(accept ? "accept" : "decline");
    setError(undefined);
    try {
      if (accept) onAccepted(await acceptSpaceInvitation(space.id));
      else {
        await declineSpaceInvitation(space.id);
        onDeclined();
      }
    } catch (reason) {
      if (reason instanceof SpacesApiError && reason.status === 404) {
        setError("This invitation is no longer available. Close this dialog to refresh your spaces.");
      } else setError(errorMessage(reason));
    } finally {
      submitting.current = false;
      setPending(undefined);
    }
  };
  return (
    <Dialog
      title="You’re invited!"
      titleIcon={<img src="/images/invitation/1f4e8.png" width={32} height={32} alt="" />}
      dismissOnBackdrop
      onClose={() => {
        if (!submitting.current) onClose();
      }}
    >
      <div className="invitation-consent">
        <h3>Join {space.name}?</h3>
        {space.inviter && (
          <p>
            <strong>{space.inviter.displayName}</strong> (@{space.inviter.username}) invited you.
          </p>
        )}
        {error && (
          <p className="space-form-error" role="alert">
            {error}
          </p>
        )}
        <div className="space-dialog-actions">
          <button
            className="secondary"
            type="button"
            data-initial-focus
            disabled={!!pending}
            onClick={() => void respond(false)}
          >
            {pending === "decline" ? "Declining…" : "Decline"}
          </button>
          <button className="primary" type="button" disabled={!!pending} onClick={() => void respond(true)}>
            {pending === "accept" ? "Accepting…" : "Accept invitation"}
          </button>
        </div>
      </div>
    </Dialog>
  );
}

/** Where "joined the space" messages go, or Off. Only public channels: everyone in the space should see them. */
function JoinMessageSettings({
  detail,
  onChanged,
}: {
  detail: SpaceDetail;
  onChanged: (joinChannelId: string | null) => void;
}) {
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string>();
  const id = useId();
  const publicChannels = detail.channels.filter((channel) => !channel.private);
  return (
    <section className="member-manager join-messages">
      <div className="dialog-section-heading">
        <h3>Join messages</h3>
      </div>
      <p className="channel-name-guidance">
        Post a quiet notice when someone joins this space. Join messages don’t send notifications or mark channels
        unread.
      </p>
      <label htmlFor={id} className="join-messages-field">
        Post in
        <select
          id={id}
          value={detail.joinChannelId ?? ""}
          disabled={pending}
          onChange={(event) => {
            const next = event.target.value || null;
            setPending(true);
            setError(undefined);
            setJoinChannel(detail.space.id, next)
              .then((result) => onChanged(result.channelId))
              .catch((reason) => setError(friendlyError(reason)))
              .finally(() => setPending(false));
          }}
        >
          <option value="">Off</option>
          {publicChannels.map((channel) => (
            <option key={channel.id} value={channel.id}>
              #{channel.name}
            </option>
          ))}
        </select>
      </label>
      {error && (
        <p className="space-form-error" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}

function BrowseChannelsDialog({
  detail,
  unread,
  onClose,
  onPreview,
  onManage,
}: {
  detail: SpaceDetail;
  /** Includes channels you haven't joined, such as one where you were mentioned. */
  unread: (channelId: string) => boolean;
  onClose: () => void;
  onPreview: (channel: Channel) => void;
  onManage?: (channel: Channel) => void;
}) {
  const [query, setQuery] = useState("");
  // People often type the name as it is shown, with its `#`.
  const search = query.trim().replace(/^#+/, "").trim().toLowerCase();
  const channels = detail.channels.filter((item) => item.name.includes(search));
  return (
    <Dialog
      title="Browse channels"
      description={`Find conversations in ${detail.space.name}. Previewing a channel doesn’t join it.`}
      onClose={onClose}
      width="wide"
      dismissOnBackdrop
    >
      <div className="channel-directory">
        <label className="space-field">
          Search channels
          <input
            data-initial-focus
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="Search by name"
          />
        </label>
        <ul>
          {channels.map((item) => (
            <li key={item.id}>
              <button
                type="button"
                aria-label={`Preview #${item.name}${item.private ? ", private" : ""}${unread(item.id) ? ", unread activity" : ""}`}
                onClick={() => onPreview(item)}
              >
                {item.private ? <LockKeyhole aria-hidden="true" /> : <Hash aria-hidden="true" />}
                <span>
                  {item.name}
                  {item.joined !== false && <small>Joined</small>}
                </span>
                {unread(item.id) && <i className="channel-unread" aria-hidden="true" />}
              </button>
              {onManage && (
                <button
                  className="directory-manage"
                  type="button"
                  aria-label={`Manage ${item.name}`}
                  title="Channel settings"
                  onClick={() => onManage(item)}
                >
                  <Settings aria-hidden="true" />
                </button>
              )}
            </li>
          ))}
        </ul>
        {!channels.length && (
          <p role="status">{query.trim() ? "No channels match your search." : "This space has no channels yet."}</p>
        )}
      </div>
    </Dialog>
  );
}

function ChannelInvitationDialog({
  invitation,
  onClose,
  onRespond,
}: {
  invitation: ChannelInvitation;
  onClose: () => void;
  onRespond: (accept: boolean) => Promise<void>;
}) {
  const [pending, setPending] = useState<"accept" | "decline">();
  const [error, setError] = useState<string>();
  const submitting = useRef(false);
  const respond = async (accept: boolean) => {
    if (submitting.current) return;
    submitting.current = true;
    setPending(accept ? "accept" : "decline");
    setError(undefined);
    try {
      await onRespond(accept);
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      submitting.current = false;
      setPending(undefined);
    }
  };
  return (
    <Dialog
      title="Private channel invitation"
      dismissOnBackdrop
      onClose={() => {
        if (!submitting.current) onClose();
      }}
    >
      <div className="invitation-consent channel-invitation-consent">
        <LockKeyhole aria-hidden="true" />
        <h3>Join #{invitation.channel.name}?</h3>
        <p>
          <strong>{invitation.inviter.displayName}</strong> (@{invitation.inviter.username}) invited you to the private
          channel
          <strong> #{invitation.channel.name}</strong>.
        </p>
        {error && (
          <p className="space-form-error" role="alert">
            {error}
          </p>
        )}
        <div className="space-dialog-actions">
          <button
            type="button"
            className="secondary"
            data-initial-focus
            disabled={!!pending}
            onClick={() => void respond(false)}
          >
            {pending === "decline" ? "Declining…" : "Decline"}
          </button>
          <button type="button" className="primary" disabled={!!pending} onClick={() => void respond(true)}>
            {pending === "accept" ? "Accepting…" : "Accept invitation"}
          </button>
        </div>
      </div>
    </Dialog>
  );
}

function LeaveChannelDialog({
  channel,
  owner,
  onClose,
  onLeave,
}: {
  channel: Channel;
  owner: boolean;
  onClose: () => void;
  onLeave: () => Promise<void>;
}) {
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string>();
  const submitting = useRef(false);
  return (
    <Dialog
      title="Leave channel"
      dismissOnBackdrop={!pending}
      onClose={() => {
        if (!submitting.current) onClose();
      }}
    >
      <div className="delete-confirmation leave-channel-consent">
        <p>
          Leave <strong>#{channel.name}</strong>?{" "}
          {channel.private && !owner
            ? "You’ll lose access and need another invitation to return."
            : owner && channel.private
              ? "It will be removed from your sidebar. You keep access and can rejoin from Browse channels."
              : "It will be removed from your sidebar. You can still preview it and rejoin from Browse channels."}{" "}
          If you’re in its voice call, you’ll disconnect.
        </p>
        {error && (
          <p className="space-form-error" role="alert">
            {error}
          </p>
        )}
        <div className="space-dialog-actions">
          <button type="button" className="secondary" data-initial-focus disabled={pending} onClick={onClose}>
            Cancel
          </button>
          <button
            type="button"
            className="primary"
            disabled={pending}
            onClick={() => {
              if (submitting.current) return;
              submitting.current = true;
              setPending(true);
              setError(undefined);
              void onLeave()
                .catch((reason) => setError(errorMessage(reason)))
                .finally(() => {
                  submitting.current = false;
                  setPending(false);
                });
            }}
          >
            {pending ? "Leaving…" : "Leave channel"}
          </button>
        </div>
      </div>
    </Dialog>
  );
}

const SpaceRailItem = memo(function SpaceRailItem({
  space,
  active,
  busy,
  muted,
  unread,
  mentionCount,
  connected,
  voiceActive,
  shift,
  onChoose,
  onPrefetch,
  onMenu,
}: {
  space: Space;
  active: boolean;
  busy: boolean;
  muted: boolean;
  unread: boolean;
  mentionCount: number;
  connected: boolean;
  voiceActive: boolean;
  /** While dragging: how far this tile is moved from its place, or "lifted" for the dragged one. */
  shift?: number | { lifted: number };
  onChoose: (spaceId: string) => void;
  onPrefetch: (spaceId: string) => void;
  onMenu?: (space: Space, tile: DOMRect) => void;
}) {
  // Touch: press and hold opens the menu (iOS Safari fires no contextmenu),
  // and the release that follows must not also open the space.
  const hold = useRef<{ timer?: number; opened: boolean }>({ opened: false });
  const openMenu = (button: HTMLElement) => {
    window.clearTimeout(hold.current.timer);
    hold.current.opened = true;
    onMenu?.(space, button.getBoundingClientRect());
  };
  const label = [
    space.name,
    space.official && "official",
    unread && "unread messages",
    mentionCount > 0 && `${mentionCount} ${mentionCount === 1 ? "mention" : "mentions"}`,
    muted && "muted",
    voiceActive && (connected ? "connected to voice" : "voice active"),
  ]
    .filter(Boolean)
    .join(", ");
  return (
    <div
      className="space-rail-item"
      data-active={active}
      data-space-id={space.id}
      data-icon={pictureSource(space.iconAsset, space.iconUrl)}
      data-muted={muted ? "" : undefined}
      data-voice={voiceActive ? "" : undefined}
      data-lifted={typeof shift === "object" ? "" : undefined}
      style={
        shift === undefined
          ? undefined
          : { transform: `translateY(${typeof shift === "object" ? shift.lifted : shift}px)` }
      }
    >
      {unread && <i className="space-unread" aria-hidden="true" />}
      <button
        type="button"
        title={label}
        aria-label={label}
        aria-current={active ? "page" : undefined}
        aria-busy={busy}
        aria-haspopup={onMenu ? "menu" : undefined}
        onMouseEnter={() => onPrefetch(space.id)}
        onFocus={() => onPrefetch(space.id)}
        onClick={(event) => {
          // A drag ended on this tile: it moved the space rather than opening it.
          if (event.currentTarget.closest(".space-rail")?.hasAttribute("data-dropped")) return;
          if (hold.current.opened) hold.current.opened = false;
          else onChoose(space.id);
        }}
        onContextMenu={(event) => {
          if (!onMenu) return;
          event.preventDefault();
          if (!hold.current.opened) openMenu(event.currentTarget);
        }}
        onPointerDown={(event) => {
          hold.current.opened = false;
          if (!onMenu || event.pointerType === "mouse") return;
          const button = event.currentTarget;
          hold.current.timer = window.setTimeout(() => openMenu(button), 500);
        }}
        onPointerUp={() => window.clearTimeout(hold.current.timer)}
        onPointerLeave={() => window.clearTimeout(hold.current.timer)}
        onPointerCancel={() => window.clearTimeout(hold.current.timer)}
        onKeyDown={(event) => {
          // The keyboard's menu key or Shift+F10, as for native context menus.
          if (onMenu && (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10"))) {
            event.preventDefault();
            openMenu(event.currentTarget);
          }
        }}
      >
        <SpaceIcon space={space} />
        {space.official && <BadgeCheck className="space-rail-official" aria-hidden="true" />}
        {mentionCount > 0 && (
          <i className="space-mentions" aria-hidden="true">
            {mentionCount > 99 ? "99+" : mentionCount}
          </i>
        )}
        {muted && <BellOff className="space-rail-muted" aria-hidden="true" />}
        {voiceActive && (
          <Volume2 className="space-rail-voice" data-connected={connected ? "" : undefined} aria-hidden="true" />
        )}
      </button>
    </div>
  );
});

const SpaceRail = memo(function SpaceRail({
  spaces,
  invitations,
  unreadSpaces,
  notifications,
  voiceActivity,
  connectedSpaceId,
  activeSpaceId,
  activeRowKey,
  inDirect,
  navigationOpen,
  busySpaceId,
  signedIn,
  canCreateSpace,
  limits,
  onChoose,
  onPrefetch,
  onOpenInvitation,
  onCreateSpace,
  onSpaceMenu,
  onReorder,
  onDragStart,
  footer,
}: {
  spaces: Space[];
  invitations: Space[];
  unreadSpaces: UnreadSpace[];
  notifications: ReturnType<typeof useNotificationSettings>;
  voiceActivity: string[];
  connectedSpaceId: string | undefined;
  activeSpaceId: string;
  activeRowKey?: string;
  inDirect?: boolean;
  navigationOpen?: boolean;
  busySpaceId: string | undefined;
  signedIn: boolean;
  canCreateSpace: boolean;
  limits: SpaceLimits | undefined;
  onChoose: (spaceId: string) => void;
  onPrefetch: (spaceId: string) => void;
  onOpenInvitation: (space: Space) => void;
  onCreateSpace: () => void;
  onSpaceMenu?: (space: Space, tile: DOMRect) => void;
  /** Moves spaces by dragging their tiles, or Alt+Arrow keys; absent when signed out. */
  onReorder?: (spaceIds: string[]) => void;
  /** A drag began, so a menu opened by the same press should close. */
  onDragStart?: () => void;
  /** Account-wide utility buttons pinned to the bottom of the rail (Notifications, Feedback). */
  footer?: ReactNode;
}) {
  const nav = useRef<HTMLElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const [drag, showDrag] = useState<{ index: number; target: number; delta: number }>();
  const dragging = useRef(drag);
  const setDrag = (next: typeof drag) => {
    dragging.current = next;
    showDrag(next);
  };
  // The press that may become a drag: where it started and each tile's place then.
  const press = useRef<{
    id: number;
    index: number;
    y: number;
    scroll: number;
    tops: number[];
    armed: boolean;
    dragging: boolean;
    timer?: number;
  }>(undefined);
  const latest = useRef({ spaces, onReorder, onDragStart });
  latest.current = { spaces, onReorder, onDragStart };
  const unreadBySpace = useMemo(() => new Map(unreadSpaces.map((item) => [item.id, item])), [unreadSpaces]);
  const voiceActivitySet = useMemo(() => new Set(voiceActivity), [voiceActivity]);

  useEffect(() => {
    const rail = nav.current;
    const scroller = list.current;
    if (!rail || !scroller) return;
    // Once a touch drag holds, the finger moves the tile instead of scrolling the rail.
    const hold = (event: TouchEvent) => {
      if (press.current?.armed) event.preventDefault();
    };
    const updateOverflow = () => {
      const hasOverflow = Boolean(footer) && scroller.scrollTop + scroller.clientHeight < scroller.scrollHeight - 2;
      if (hasOverflow) rail.setAttribute("data-rail-overflow", "");
      else rail.removeAttribute("data-rail-overflow");
    };
    updateOverflow();
    const resize = new ResizeObserver(updateOverflow);
    resize.observe(scroller);
    scroller.addEventListener("scroll", updateOverflow, { passive: true });
    rail.addEventListener("touchmove", hold, { passive: false });
    return () => {
      resize.disconnect();
      scroller.removeEventListener("scroll", updateOverflow);
      rail.removeEventListener("touchmove", hold);
    };
  }, [footer, spaces.length, invitations.length]);

  const tiles = () => [...(list.current?.querySelectorAll<HTMLElement>(":scope > .space-rail-item") ?? [])];
  const end = (commit: boolean) => {
    const current = press.current;
    press.current = undefined;
    if (!current) return;
    window.clearTimeout(current.timer);
    if (!current.dragging) return;
    const state = dragging.current;
    setDrag(undefined);
    if (commit && state && state.target !== state.index) {
      const ids = latest.current.spaces.map((space) => space.id);
      const [moved] = ids.splice(state.index, 1);
      ids.splice(state.target, 0, moved);
      latest.current.onReorder?.(ids);
    }
    // The click that ends a mouse drag must not also open the space.
    nav.current?.setAttribute("data-dropped", "");
    window.setTimeout(() => nav.current?.removeAttribute("data-dropped"));
  };
  const move = (clientY: number) => {
    const current = press.current;
    const scroller = list.current;
    if (!current?.dragging || !scroller) return;
    // Near an edge, a long rail scrolls toward the pointer.
    const bounds = scroller.getBoundingClientRect();
    if (clientY < bounds.top + 32) scroller.scrollTop -= 8;
    else if (clientY > bounds.bottom - 32) scroller.scrollTop += 8;
    const { tops, index } = current;
    const delta = Math.min(
      Math.max(clientY - current.y + scroller.scrollTop - current.scroll, tops[0] - tops[index]),
      tops[tops.length - 1] - tops[index],
    );
    let target = 0;
    for (let i = 1; i < tops.length; i++)
      if (Math.abs(tops[i] - tops[index] - delta) < Math.abs(tops[target] - tops[index] - delta)) target = i;
    setDrag({ index, target, delta });
  };
  const startDrag = (pointerId: number) => {
    const current = press.current;
    if (!current || current.dragging) return;
    current.dragging = current.armed = true;
    nav.current?.setPointerCapture(pointerId);
    latest.current.onDragStart?.();
    setDrag({ index: current.index, target: current.index, delta: 0 });
  };
  const shiftOf = (index: number) => {
    if (!drag) return undefined;
    if (index === drag.index) return { lifted: drag.delta };
    const tops = press.current?.tops;
    if (!tops) return undefined;
    // Tiles between the dragged one's place and its target step into the gap.
    if (drag.index < index && index <= drag.target) return tops[index - 1] - tops[index];
    if (drag.target <= index && index < drag.index) return tops[index + 1] - tops[index];
    return 0;
  };

  return (
    <nav
      ref={nav}
      className="space-rail"
      aria-label="Spaces"
      data-dragging={drag ? "" : undefined}
      onDragStart={(event) => event.preventDefault()}
      onPointerDown={(event) => {
        if (!onReorder || press.current || (event.pointerType === "mouse" && event.button !== 0)) return;
        const items = tiles();
        const index = items.findIndex((item) => item.contains(event.target as Node));
        if (index < 0 || spaces[index]?.demo) return;
        press.current = {
          id: event.pointerId,
          index,
          y: event.clientY,
          scroll: list.current?.scrollTop ?? 0,
          tops: items.map((item) => item.offsetTop),
          armed: event.pointerType === "mouse",
          dragging: false,
        };
        // Touch: press and hold lifts the tile (the same hold that opens its menu).
        if (event.pointerType !== "mouse") {
          const pointerId = event.pointerId;
          press.current.timer = window.setTimeout(() => {
            if (press.current?.id !== pointerId) return;
            press.current.armed = true;
            haptics.hold();
          }, 500);
        }
      }}
      onPointerMove={(event) => {
        const current = press.current;
        if (current?.id !== event.pointerId) return;
        const distance = Math.abs(event.clientY - current.y);
        if (!current.dragging) {
          if (!current.armed) {
            // Moving before the hold is a scroll, not a drag.
            if (distance > 8) end(false);
            return;
          }
          if (distance < (event.pointerType === "mouse" ? 5 : 8)) return;
          startDrag(event.pointerId);
        }
        move(event.clientY);
      }}
      onPointerUp={(event) => {
        if (press.current?.id === event.pointerId) end(true);
      }}
      onPointerCancel={(event) => {
        if (press.current?.id === event.pointerId) end(false);
      }}
      onLostPointerCapture={(event) => {
        // Only the rail's own capture: a touched tile's implicit capture moves to the rail.
        if (event.target === event.currentTarget && press.current?.id === event.pointerId) end(true);
      }}
      onKeyDown={(event) => {
        // Alt+Up and Alt+Down move the focused space, as dragging does.
        if (!onReorder || !event.altKey || (event.key !== "ArrowUp" && event.key !== "ArrowDown")) return;
        const index = tiles().findIndex((item) => item.contains(event.target as Node));
        const target = index + (event.key === "ArrowUp" ? -1 : 1);
        if (index < 0 || target < 0 || target >= spaces.length || spaces[index].demo) return;
        event.preventDefault();
        const ids = spaces.map((space) => space.id);
        [ids[index], ids[target]] = [ids[target], ids[index]];
        onReorder(ids);
      }}
    >
      <SpaceGlow
        spaces={spaces}
        activeSpaceId={activeSpaceId}
        activeRowKey={activeRowKey}
        inDirect={inDirect}
        navigationOpen={navigationOpen}
      />
      <div ref={list} className="space-rail-list">
        {spaces.map((space, index) => {
          const muted = isMuted(overrideFor(notifications, { spaceId: space.id })?.mutedUntil);
          const unread = unreadBySpace.get(space.id);
          // The dot means anything new; the count is only mentions and replies to you.
          const mentionCount = unread?.channels.reduce((total, channel) => total + (channel.mentionCount ?? 0), 0) ?? 0;
          const connected = connectedSpaceId === space.id;
          const voiceActive = connected || voiceActivitySet.has(space.id);
          return (
            <SpaceRailItem
              key={space.id}
              space={space}
              active={space.id === activeSpaceId}
              busy={busySpaceId === space.id}
              muted={muted}
              unread={!!unread}
              mentionCount={mentionCount}
              connected={connected}
              voiceActive={voiceActive}
              shift={shiftOf(index)}
              onChoose={onChoose}
              onPrefetch={onPrefetch}
              onMenu={space.demo ? undefined : onSpaceMenu}
            />
          );
        })}
        {invitations.map((space) => (
          <button
            key={space.id}
            className="invited-space"
            type="button"
            title={`Invitation to ${space.name}`}
            aria-label={`Invitation to ${space.name}`}
            onClick={() => onOpenInvitation(space)}
          >
            {/* The space's initial (or icon) in a dashed tile, as on Apple, Android and desktop. */}
            <SpaceIcon space={space} />
          </button>
        ))}
        <button
          className="add-space"
          type="button"
          title={
            !signedIn
              ? "Sign in to create a space"
              : canCreateSpace
                ? "Create space"
                : `Space limit reached (${limits?.ownedSpaces ?? 20} owned, ${limits?.totalSpaces ?? 100} total)`
          }
          aria-label="Create space"
          disabled={signedIn && !canCreateSpace}
          onClick={onCreateSpace}
        >
          <Plus aria-hidden="true" />
        </button>
        {busySpaceId && (
          <span className="sr-only" role="status">
            Opening {spaces.find((space) => space.id === busySpaceId)?.name}…
          </span>
        )}
      </div>
      {footer && <div className="space-rail-footer">{footer}</div>}
    </nav>
  );
});

const DirectNavigation = memo(function DirectNavigation({
  account,
  directs,
  activeDirectId,
  pendingDirect,
  selfDirectPending,
  requestsShown,
  blockedIds,
  notifications,
  notificationError,
  directError,
  onStartDirect,
  onOpenSelfDirect,
  onToggleRequests,
  onOpenDirect,
  onPrefetchDirect,
  onSaveNotifications,
  onDismissNotificationError,
  onRefreshDirects,
  onLeaveGroup,
}: {
  account: Account | undefined;
  directs: DirectConversation[];
  activeDirectId: string | undefined;
  pendingDirect: string | undefined;
  selfDirectPending: boolean;
  requestsShown: boolean;
  blockedIds: ReadonlySet<string>;
  notifications: ReturnType<typeof useNotificationSettings>;
  notificationError: string | undefined;
  directError: string | undefined;
  onStartDirect: () => void;
  onOpenSelfDirect: () => void;
  onToggleRequests: () => void;
  onOpenDirect: (conversation: DirectConversation) => void;
  onPrefetchDirect: (conversation?: DirectConversation) => void;
  onSaveNotifications: (key: string, save: () => Promise<void>) => void;
  onDismissNotificationError: () => void;
  onRefreshDirects: () => void;
  onLeaveGroup: (conversation: DirectConversation) => void;
}) {
  const selfDirect = directs.find((conversation) => isSelfDirect(conversation, account?.id));
  const incomingRequests = directs.filter(
    (conversation): conversation is PairConversation =>
      !!conversation.peer && directStatus(conversation) === "incoming",
  );
  return (
    <section className="direct-section" aria-label="Direct messages">
      <div className="channel-section-heading">
        <span className="direct-section-title">
          <MessageCircle aria-hidden="true" />
          Direct messages
        </span>
        <span className="channel-section-actions">
          <button type="button" aria-label="New direct message" title="New direct message" onClick={onStartDirect}>
            <Plus aria-hidden="true" />
          </button>
        </span>
      </div>
      <ul>
        {account && (
          <li>
            <button
              type="button"
              className="channel-select direct-select direct-self"
              data-icon={pictureSource(account.avatarAsset, account.avatarUrl)}
              data-unread={selfDirect && directUnread(selfDirect) ? "" : undefined}
              disabled={selfDirectPending}
              aria-busy={selfDirectPending || (!!selfDirect && pendingDirect === selfDirect.id)}
              aria-current={selfDirect && selfDirect.id === activeDirectId ? "page" : undefined}
              title="Your private notes"
              onMouseEnter={() => onPrefetchDirect(selfDirect)}
              onFocus={() => onPrefetchDirect(selfDirect)}
              onClick={onOpenSelfDirect}
            >
              <span className="direct-avatar">
                <Avatar person={account} name={account.displayName ?? account.username ?? "You"} />
              </span>
              <span>{account.displayName ?? account.username ?? "You"}</span>
              <small>you</small>
              {selfDirect && directUnread(selfDirect) && (
                <span className="direct-unread" aria-label="Unread messages" />
              )}
            </button>
          </li>
        )}
        {incomingRequests.length > 0 && (
          <li>
            <button
              type="button"
              className="channel-select direct-select direct-requests"
              aria-expanded={requestsShown}
              aria-controls="direct-request-list"
              onClick={onToggleRequests}
            >
              {/* Turns like the Channels chevron instead of swapping icons. */}
              <ChevronDown aria-hidden="true" />
              <span>Message requests</span>
              <span
                className="direct-request-count"
                aria-label={`${incomingRequests.length} ${incomingRequests.length === 1 ? "request" : "requests"}`}
              >
                {incomingRequests.length}
              </span>
            </button>
          </li>
        )}
        {requestsShown && incomingRequests.length > 0 && (
          <li className="direct-request-group">
            <ul id="direct-request-list" aria-label="Message requests">
              {incomingRequests.map((conversation) => (
                <li key={conversation.id}>
                  <button
                    type="button"
                    className="channel-select direct-select"
                    data-icon={pictureSource(conversation.peer.avatarAsset, conversation.peer.avatarUrl)}
                    aria-current={conversation.id === activeDirectId ? "page" : undefined}
                    aria-busy={pendingDirect === conversation.id}
                    onMouseEnter={() => onPrefetchDirect(conversation)}
                    onFocus={() => onPrefetchDirect(conversation)}
                    onClick={() => onOpenDirect(conversation)}
                  >
                    <span className="direct-avatar">
                      <Avatar person={conversation.peer} name={conversation.peer.displayName} />
                    </span>
                    <span>{conversation.peer.displayName}</span>
                    <small>@{conversation.peer.username}</small>
                  </button>
                </li>
              ))}
            </ul>
          </li>
        )}
        {directs
          .filter(
            (conversation) => !isSelfDirect(conversation, account?.id) && directStatus(conversation) !== "incoming",
          )
          .map((conversation) => {
            const conversationNotifications = overrideFor(notifications, { conversationId: conversation.id });
            const muted = isMuted(conversationNotifications?.mutedUntil);
            const blocked = !!conversation.peer && blockedIds.has(conversation.peer.id);
            const title = directTitle(conversation);
            const unread = !muted && !blocked && directUnread(conversation);
            const detail = blocked ? "Blocked" : directStatus(conversation) === "outgoing" ? "Request sent" : undefined;
            const errorKey = `dm:${conversation.id}`;
            const dmIcon = conversation.group
              ? conversation.group.members
                  .filter((member) => member.id !== account?.id)
                  .map((member) => pictureSource(member.avatarAsset, member.avatarUrl))
                  .find((url): url is string => !!url)
              : pictureSource(conversation.peer.avatarAsset, conversation.peer.avatarUrl);
            return (
              <li key={conversation.id} data-muted={muted ? "" : undefined}>
                <div className="direct-line">
                  <button
                    type="button"
                    className="channel-select direct-select"
                    data-icon={dmIcon}
                    data-unread={unread ? "" : undefined}
                    data-detail={detail ? "" : undefined}
                    aria-current={conversation.id === activeDirectId ? "page" : undefined}
                    title={
                      conversation.group
                        ? conversation.group.members.map((member) => `@${member.username}`).join(", ")
                        : `@${conversation.peer.username}`
                    }
                    aria-busy={pendingDirect === conversation.id}
                    onMouseEnter={() => onPrefetchDirect(conversation)}
                    onFocus={() => onPrefetchDirect(conversation)}
                    onClick={() => onOpenDirect(conversation)}
                  >
                    <span className="direct-avatar" aria-hidden="true">
                      {conversation.group ? (
                        <GroupAvatar members={conversation.group.members} accountId={account?.id} />
                      ) : (
                        <Avatar person={conversation.peer} name={title} />
                      )}
                    </span>
                    <span>{title}</span>
                    {detail && <small>{detail}</small>}
                    {/* Muted DMs keep their quiet presentation. */}
                    {muted ? (
                      <>
                        <BellOff className="muted-icon" aria-hidden="true" />
                        <span className="sr-only">, muted</span>
                      </>
                    ) : (
                      unread && (
                        <span
                          className={conversation.unreadCount === undefined ? "direct-unread" : "direct-unread-count"}
                          aria-label={
                            conversation.unreadCount === undefined
                              ? "Unread messages"
                              : `${conversation.unreadCount} unread ${conversation.unreadCount === 1 ? "message" : "messages"}`
                          }
                        >
                          {conversation.unreadCount === undefined
                            ? null
                            : conversation.unreadCount > 99
                              ? "99+"
                              : conversation.unreadCount}
                        </span>
                      )
                    )}
                  </button>
                  <LazyChannelMenu
                    className="channel-menu direct-menu"
                    summaryLabel={`Options for ${title}`}
                    summaryTitle={`Conversation options for ${title}`}
                  >
                    {() => (
                      <>
                        <DirectNotificationItems
                          loaded={notifications.loaded}
                          off={conversationNotifications?.level === "nothing"}
                          mutedUntil={conversationNotifications?.mutedUntil ?? null}
                          onChange={(change) =>
                            onSaveNotifications(errorKey, () => changeDirectNotifications(conversation.id, change))
                          }
                        />
                        {conversation.group && (
                          <button
                            type="button"
                            aria-haspopup="dialog"
                            onClick={(event) => {
                              const menu = event.currentTarget.closest("details")!;
                              menu.open = false;
                              menu.querySelector("summary")?.focus();
                              onLeaveGroup(conversation);
                            }}
                          >
                            <LogOut aria-hidden="true" />
                            Leave group
                          </button>
                        )}
                      </>
                    )}
                  </LazyChannelMenu>
                </div>
                {notificationError === errorKey && (
                  <p className="space-sidebar-error notification-error" role="alert">
                    Couldn’t save your changes. Try again.
                    <button type="button" onClick={onDismissNotificationError}>
                      Dismiss
                    </button>
                  </p>
                )}
              </li>
            );
          })}
      </ul>
      <button type="button" className="channel-select direct-action" onClick={onStartDirect}>
        <Plus aria-hidden="true" />
        <span>New message</span>
      </button>
      {directError && (
        <p className="space-sidebar-error" role="alert">
          {directError}
          <button type="button" onClick={onRefreshDirects}>
            Retry direct messages
          </button>
        </p>
      )}
    </section>
  );
});

export default function Spaces({
  embedded = false,
  initialAccount,
  initialSpaceList,
  initialDirects,
  initialSelection,
  initialView,
  initialSpaceError,
  stale = false,
  engaged = true,
  onChatOnlineChange,
}: {
  embedded?: boolean;
  initialAccount?: Account;
  initialSpaceList?: { spaces: Space[]; invitations?: Space[]; limits: SpaceLimits };
  initialDirects?: DirectConversation[];
  initialSelection?: SpaceLanding;
  initialView?: PreparedSpace;
  initialSpaceError?: string;
  /** The initial props are this browser's saved last screen: draw them, then refresh. */
  stale?: boolean;
  engaged?: boolean;
  onChatOnlineChange?: (online: boolean) => void;
} = {}) {
  const [loadedAccount, setAccount] = useState<Account | undefined>(initialAccount);
  const rememberedAccount = useSyncExternalStore(subscribeAccount, getRememberedAccount, () => undefined);
  const account = rememberedAccount ?? loadedAccount;
  // Other people's live name and picture changes, over every retained copy.
  const profiles = useSyncExternalStore(subscribeProfiles, getProfiles, getServerProfiles);
  const [spaces, setSpaces] = useState<Space[]>(initialSpaceList?.spaces ?? []);
  const [invitations, setInvitations] = useState<Space[]>(initialSpaceList?.invitations ?? []);
  /** The one-time official space offer, once the server says to show it. */
  const [officialOffer, setOfficialOffer] = useState<OfficialSpace & { space: Space }>();
  const [unreadSpaces, setUnreadSpaces] = useState<UnreadSpace[]>([]);
  const [feedbackWaiting, setFeedbackWaiting] = useState(0);
  const [inboxOpen, setInboxOpen] = useState(false);
  const [feedbackOpen, setFeedbackOpen] = useState(false);
  const doNotDisturb = useDoNotDisturb();
  const [badgeCount, setBadgeCount] = useState(0);
  // Stored in a ref rather than state so background inbox preloads never trigger
  // a full Spaces re-render while the inbox is closed; read fresh on open.
  const inboxAheadRef = useRef<(PreloadedInbox & { accountId: string }) | undefined>(undefined);
  const inboxFocus = useRef<FocusTarget | undefined>(undefined);
  const unreadRevision = useRef(0);
  const channelReads = useRef(new Map<string, string>());
  /** Acknowledgements waiting out `channelReadAt`'s second, by channel. */
  const channelReadsPending = useRef(new Map<string, { seq: string; timer: ReturnType<typeof setTimeout> }>());
  /** When each channel's read was last acknowledged (`performance.now()`). */
  const channelReadAt = useRef(new Map<string, number>());
  const unreadAccount = useRef(account?.id);
  unreadAccount.current = account?.id;
  // What a read acknowledgement can still change: an unread snapshot in
  // flight may predate it, and only counted conversations change the counts.
  const unreadLoads = useRef(0);
  const unreadCounted = useRef({ unreadSpaces, badgeCount });
  unreadCounted.current = { unreadSpaces, badgeCount };
  const readChangesUnread = (channelId?: string) =>
    unreadLoads.current > 0 ||
    unreadCounted.current.badgeCount > 0 ||
    (channelId !== undefined &&
      unreadCounted.current.unreadSpaces.some((space) => space.channels.some((item) => item.id === channelId)));
  const refreshUnread = useCallback(
    async (starting = false) => {
      const accountId = account?.id;
      if (!accountId) return;
      const revision = ++unreadRevision.current;
      unreadLoads.current++;
      try {
        const result = await (starting ? startingUnreadSpaces() : listUnreadSpaces());
        if (unreadAccount.current === accountId && unreadRevision.current === revision) {
          setUnreadSpaces(unlessSame(result.spaces));
          setFeedbackWaiting(result.feedbackWaiting ?? 0);
          if (result.badgeCount !== undefined) {
            setApplicationBadge(result.badgeCount);
            setBadgeCount(result.badgeCount);
          }
        }
      } catch (error) {
        if (
          unreadAccount.current === accountId &&
          unreadRevision.current === revision &&
          error instanceof SpacesApiError &&
          error.status === 401
        )
          setApplicationBadge(0);
        /* Keep the last known indicators during an outage. */
      } finally {
        unreadLoads.current--;
      }
    },
    [account?.id],
  );
  // A closed inbox loads ahead whenever its count changes, so opening it shows
  // these notifications at once instead of a loading state.
  useEffect(() => {
    const accountId = account?.id;
    if (!accountId || inboxOpen) return;
    // Nothing unread, or not known yet: the inbox loads when it opens.
    if (badgeCount === 0) {
      inboxAheadRef.current = undefined;
      return;
    }
    let current = true;
    // A hidden tab can't open the inbox: load ahead once it shows again.
    const load = () => {
      if (document.hidden) return;
      document.removeEventListener("visibilitychange", load);
      listInbox("all", true).then(
        (page) => {
          if (current) inboxAheadRef.current = { ...page, loadedAt: Date.now(), accountId };
        },
        () => {},
      );
    };
    document.addEventListener("visibilitychange", load);
    load();
    return () => {
      current = false;
      document.removeEventListener("visibilitychange", load);
    };
  }, [account?.id, badgeCount, inboxOpen]);
  useEffect(() => {
    unreadRevision.current++;
    channelReads.current.clear();
    for (const { timer } of channelReadsPending.current.values()) clearTimeout(timer);
    channelReadsPending.current.clear();
    setUnreadSpaces([]);
    setFeedbackWaiting(0);
    setBadgeCount(0);
    setInboxOpen(false);
    // Background tabs still need to update their title and installed-app icon.
    const refresh = () => void refreshUnread();
    // Let read callbacks finish updating local cursors before starting a
    // snapshot. Reading a busy channel acknowledges every few hundred
    // milliseconds; those share one snapshot a second.
    let readRefresh: ReturnType<typeof setTimeout> | undefined;
    let readRefreshed = -Infinity;
    const onRead = () => {
      unreadRevision.current++;
      clearTimeout(readRefresh);
      readRefresh = setTimeout(
        () => {
          readRefreshed = performance.now();
          refresh();
        },
        Math.max(100, readRefreshed + 1_000 - performance.now()),
      );
    };
    // Returning to the tab fires both events: one snapshot serves them, and
    // hiding it needs none. Focus arriving as the page loads is served by the
    // first snapshot below.
    let woke = performance.now();
    const wake = () => {
      if (document.hidden || performance.now() - woke < wakeGapMs()) return;
      woke = performance.now();
      refresh();
    };
    void refreshUnread(true);
    const stopPoll = shellPoll(refresh, { background: true });
    window.addEventListener("focus", wake);
    window.addEventListener(UNREAD_CHANGED, onRead);
    document.addEventListener("visibilitychange", wake);
    return () => {
      unreadRevision.current++;
      stopPoll();
      clearTimeout(readRefresh);
      window.removeEventListener("focus", wake);
      window.removeEventListener(UNREAD_CHANGED, onRead);
      document.removeEventListener("visibilitychange", wake);
    };
  }, [refreshUnread]);
  // From the rail an invitation opens over the room instead of navigating away,
  // which would unmount the room and end a call in progress.
  const [railInvitation, setRailInvitation] = useState<Space>();
  const [limits, setLimits] = useState<SpaceLimits | undefined>(initialSpaceList?.limits);
  const [view, setView] = useState<PreparedSpace | undefined>(initialView);
  // The screen the next visit draws first: the rail, the DM list and the open channel's latest messages.
  const startupState = useRef({ account, spaces, invitations, limits, view, directs: initialDirects });
  // A saved screen is saved again only once the server confirms whose it is.
  const [verified, setVerified] = useState(!stale);
  const startupFlushRef = useRef<{ timer?: ReturnType<typeof setTimeout>; pending?: PreparedSpace }>({});
  const flushStartup = useCallback(() => {
    const pending = startupFlushRef.current.pending;
    if (startupFlushRef.current.timer !== undefined) {
      clearTimeout(startupFlushRef.current.timer);
      startupFlushRef.current.timer = undefined;
    }
    if (!pending) return;
    startupFlushRef.current.pending = undefined;
    const { account: owner, spaces: rail, invitations: invited, limits: caps, directs } = startupState.current;
    if (!embedded && verified && owner?.username && caps)
      saveStartup(owner, { spaces: rail, invitations: invited, limits: caps }, pending, directs);
  }, [embedded, verified]);
  const persistStartup = useCallback(
    (shown: PreparedSpace) => {
      if (embedded || !verified) return;
      startupFlushRef.current.pending = shown;
      if (startupFlushRef.current.timer !== undefined) return;
      startupFlushRef.current.timer = setTimeout(flushStartup, 1_000);
    },
    [embedded, verified, flushStartup],
  );
  useEffect(() => {
    const onHidden = () => {
      if (document.hidden) flushStartup();
    };
    document.addEventListener("visibilitychange", onHidden);
    window.addEventListener("pagehide", flushStartup);
    return () => {
      document.removeEventListener("visibilitychange", onHidden);
      window.removeEventListener("pagehide", flushStartup);
      flushStartup();
    };
  }, [flushStartup]);
  const [directSnapshots, setDirects] = useState<DirectConversation[]>(initialDirects ?? []);
  const directs = useMemo(
    () =>
      sameOrMapped(directSnapshots, (conversation): DirectConversation => {
        if (conversation.group) {
          const members = sameOrMapped(conversation.group.members, (member) =>
            withLatestProfile(member, account, profiles),
          );
          return members === conversation.group.members
            ? conversation
            : { ...conversation, group: { ...conversation.group, members } };
        }
        const peer = withLatestProfile(conversation.peer, account, profiles);
        return peer === conversation.peer ? conversation : { ...conversation, peer };
      }),
    [directSnapshots, account, profiles],
  );
  const [directsLoading, setDirectsLoading] = useState(!initialDirects);
  startupState.current = {
    account,
    spaces,
    invitations,
    limits,
    view,
    directs: directsLoading ? startupState.current.directs : directSnapshots,
  };
  useEffect(() => {
    if (view) persistStartup(view);
  }, [account, spaces, invitations, limits, view, directSnapshots, directsLoading, persistStartup]);
  const [directError, setDirectError] = useState<string>();
  const [selfDirectPending, setSelfDirectPending] = useState(false);
  const [requestsOpen, setRequestsOpen] = useState<boolean>();
  const [blockTarget, setBlockTarget] = useState<BlockedAccount>();
  const [groupSettings, setGroupSettings] = useState<DirectConversation>();
  const [leavingGroup, setLeavingGroup] = useState<DirectConversation>();
  const blockedIds = useBlockedIds();
  const notifications = useNotificationSettings();
  // Shown under the row whose notification change failed; the store has already reverted it.
  const [notificationError, setNotificationError] = useState<string>();
  const saveNotifications = useCallback((key: string, save: () => Promise<void>) => {
    setNotificationError(undefined);
    void save().catch(() => setNotificationError(key));
  }, []);
  const dismissNotificationError = useCallback(() => setNotificationError(undefined), []);
  const notificationAlert = (key: string) =>
    notificationError === key && (
      <p className="space-sidebar-error notification-error" role="alert">
        Couldn’t save your changes. Try again.
        <button type="button" onClick={() => setNotificationError(undefined)}>
          Dismiss
        </button>
      </p>
    );
  const [directView, setDirectView] = useState<PreparedDirect & { conversation: DirectConversation }>();
  const [pendingDirect, setPendingDirect] = useState<string>();
  const directCache = useRef<ReturnType<typeof createDirectNavigation>>(undefined as never);
  directCache.current ??= createDirectNavigation();
  useEffect(() => {
    const cache = directCache.current;
    return () => cache.clear();
  }, [account?.id]);
  const [dialog, setDialog] = useState<
    "space" | "channel" | "category" | "manage-space" | "invite-people" | "leave-space" | "direct"
  >();
  const [inviteChannelId, setInviteChannelId] = useState<string>();
  // DM `@` suggestions, mention profile cards, and the invite and new-DM
  // username fields; the previous list stays while a refresh is in flight.
  // Loaded once signed in and again whenever a DM or one of those dialogs opens.
  const [peopleSnapshot, setPeople] = useState<Person[]>();
  const people = useMemo(
    () => peopleSnapshot && sameOrMapped(peopleSnapshot, (person) => withLatestProfile(person, account, profiles)),
    [peopleSnapshot, account, profiles],
  );
  const directId = directView?.conversation.id;
  const peopleDialog = dialog === "manage-space" || dialog === "invite-people" || dialog === "direct";
  const peopleLoadedFor = useRef<string>(undefined);
  useEffect(() => {
    if (!account?.id) {
      peopleLoadedFor.current = undefined;
      return;
    }
    const needsInitial = peopleLoadedFor.current !== account.id;
    const enteringDmWithoutList = !!directId && needsInitial;
    if (!needsInitial && !peopleDialog && !enteringDmWithoutList) return;
    let current = true;
    void listPeople()
      .then((result) => {
        if (current) {
          peopleLoadedFor.current = account.id;
          setPeople(result.people);
        }
      })
      .catch(() => {});
    return () => {
      current = false;
    };
  }, [directId, account?.id, peopleDialog]);
  const detailSnapshot = view?.detail ?? (!spaces.length ? EMPTY_SPACE_DETAIL : undefined);
  const detail = useMemo(() => {
    if (!detailSnapshot) return undefined;
    const members = sameOrMapped(detailSnapshot.members, (member) => withLatestProfile(member, account, profiles));
    return members === detailSnapshot.members ? detailSnapshot : { ...detailSnapshot, members };
  }, [detailSnapshot, account, profiles]);
  const unreadChannelIds = useMemo(() => {
    const ids = new Set<string>();
    for (const space of unreadSpaces) {
      for (const entry of space.channels) ids.add(entry.id);
    }
    return ids;
  }, [unreadSpaces]);
  const { joinedChannels, uncategorized, channelsByCategory } = useMemo(() => {
    const joined: Channel[] = [];
    const categoryIds = new Set(detail?.categories?.map((category) => category.id));
    const uncat: Channel[] = [];
    const byCategory = new Map<string, Channel[]>();
    for (const item of detail?.channels ?? []) {
      if (item.joined === false) continue;
      joined.push(item);
      if (!item.categoryId || !categoryIds.has(item.categoryId)) {
        uncat.push(item);
      } else {
        let bucket = byCategory.get(item.categoryId);
        if (!bucket) byCategory.set(item.categoryId, (bucket = []));
        bucket.push(item);
      }
    }
    return { joinedChannels: joined, uncategorized: uncat, channelsByCategory: byCategory };
  }, [detail?.channels, detail?.categories]);
  const navigation = useRef<ReturnType<typeof createSpaceNavigation>>(undefined as never);
  navigation.current ??= createSpaceNavigation();
  useEffect(() => {
    const cache = navigation.current;
    return () => cache.clear();
  }, [account?.id]);
  const activeConversationRef = useRef<{ spaceId?: string; channelId?: string; directId?: string }>({});
  activeConversationRef.current = { spaceId: view?.detail.space.id, channelId: view?.channelId, directId };
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const cancel = () => {
      if (timer !== undefined) {
        clearTimeout(timer);
        timer = undefined;
      }
    };
    const onVisibility = () => {
      if (!document.hidden) {
        cancel();
        return;
      }
      cancel();
      timer = setTimeout(() => {
        timer = undefined;
        if (!document.hidden) return;
        const { spaceId, channelId, directId: activeDirect } = activeConversationRef.current;
        navigation.current.trim(spaceId, channelId);
        directCache.current.trim(activeDirect);
      }, 30_000);
    };
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      cancel();
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, []);
  // Keep roster snapshots across panel unmounts, but never across accounts.
  const presenceSnapshots = useMemo(() => new Map<string, Record<string, PresenceStatus>>(), [account?.id]);
  // Names, usernames, pictures and space names/icons changed elsewhere arrive
  // live; people are applied where they render (see `profiles` above).
  useEffect(() => {
    if (!account?.id) return;
    const accountId = account.id;
    return watchLiveUpdates(
      (update: SpaceUpdate) => {
        setSpaces((current) => withSpaceUpdates(current, update));
        setInvitations((current) => withSpaceUpdates(current, update));
        setRailInvitation((current) => current && withSpaceUpdate(current, update));
        // The feedback team sees space names on inbox rows and on the conversation being visited.
        setFeedback((current) =>
          current?.reports.some((report) => report.space?.id === update.id)
            ? {
                ...current,
                reports: current.reports.map((report) =>
                  report.space?.id === update.id
                    ? { ...report, space: { ...report.space, name: update.name } }
                    : report,
                ),
              }
            : current,
        );
        setVisitView((current) =>
          current?.history?.space.id === update.id
            ? { ...current, history: { ...current.history, space: { ...current.history.space, name: update.name } } }
            : current,
        );
        setView((current) => {
          if (!current || current.detail.space.id !== update.id) return current;
          const updated = {
            ...current,
            detail: { ...current.detail, space: withSpaceUpdate(current.detail.space, update) },
          };
          navigation.current.remember(updated);
          return updated;
        });
      },
      accountId,
      {
        onPermissions: (spaceId) => {
          // Roles or overwrites changed: fresh bits for this space and the spaces list.
          navigation.current.forget(spaceId);
          refreshMembership.current();
        },
        onDirect: () => {
          void listDirectConversations().then(
            (result) => setDirects(result.conversations),
            () => undefined,
          );
        },
        onRead: (update) => {
          if (!update.spaceId && !update.threadRootId) {
            setDirects((current) =>
              current.map((conversation) =>
                conversation.id === update.channelId ? { ...conversation, readSeq: update.seq } : conversation,
              ),
            );
          }
          void refreshUnread();
        },
      },
    );
  }, [account?.id, refreshUnread]);
  // The shown detail as the server sent it, for the poll below whose effect
  // tracks only the space id. Not `detail`: applying the saved account and live
  // profiles reorders picture fields, so it never equals a fresh response.
  const shownDetail = useRef(detailSnapshot);
  const shownChannel = useRef(view?.channelId);
  useEffect(() => {
    shownDetail.current = detailSnapshot;
    shownChannel.current = view?.channelId;
  });
  const [selected, setSelected] = useState<Selection>(() =>
    embedded ? {} : { ...selectedFromUrl(), ...initialSelection },
  );
  const preparedLanding = useRef(!!initialView || !!initialSpaceError);
  const [focusMessage, setFocusMessage] = useState<FocusTarget>();
  // The feedback team's inbox and the conversation being visited from it.
  const feedbackTeam = !!account?.feedbackTeam;
  // `archived`: which list these reports are. Show archived keeps the current list until the other arrives.
  const [feedback, setFeedback] = useState<{ reports: FeedbackReport[]; cursor: string | null; archived: boolean }>();
  const [feedbackLoading, setFeedbackLoading] = useState(false);
  const [feedbackError, setFeedbackError] = useState<string>();
  const [visitView, setVisitView] = useState<{
    target: VisitTarget;
    history?: GeneralChatHistory;
    historyError?: string;
  }>();
  const navigationRevision = useRef(0);
  const activeSpace = useRef(selected.spaceId);
  activeSpace.current = selected.spaceId;
  // Effects that outlive a render (requests, polls) read the latest rail and selection.
  const latestSpaces = useRef(spaces);
  latestSpaces.current = spaces;
  const orderRevision = useRef(0);
  const reorderSpaces = useCallback((ids: string[]) => {
    orderRevision.current++;
    const byId = new Map(latestSpaces.current.map((space) => [space.id, space]));
    setSpaces(ids.flatMap((id) => byId.get(id) ?? []));
    orderSpaces(ids).catch(() => setNotice("Couldn't save the new order of your spaces."));
  }, []);
  const closeRailMenu = useCallback(() => setRailMenu(undefined), []);
  const latestSelected = useRef(selected);
  latestSelected.current = selected;
  /** A profile card's open conversation, resolved once that DM is shown (or can't be). */
  const directShown = useRef<{ id: string; done: () => void }>(undefined);
  const settleDirectShown = () => {
    directShown.current?.done();
    directShown.current = undefined;
  };
  const membershipRevision = useRef(0);
  const membershipSubmitting = useRef(false);
  const [membershipPending, setMembershipPending] = useState(false);
  const [membershipError, setMembershipError] = useState<string>();
  const [browseOpen, setBrowseOpen] = useState(false);
  const [channelInvitation, setChannelInvitation] = useState<ChannelInvitation>();
  const notificationInvite = useRef(
    embedded || typeof window === "undefined" ? null : new URLSearchParams(window.location.search).get("invite"),
  );
  useEffect(() => {
    if (!view || view.detail.space.id !== selected.spaceId || !notificationInvite.current) return;
    const invite = view.detail.channelInvitations?.find((item) => item.channel.id === notificationInvite.current);
    notificationInvite.current = null;
    if (invite) setChannelInvitation(invite);
    else setNotice("This invitation is no longer available.");
  }, [view, selected.spaceId]);
  const [leavingChannel, setLeavingChannel] = useState<Channel>();
  const [loading, setLoading] = useState(!initialSpaceList);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | undefined>(initialSpaceError);
  const [notice, setNotice] = useState<string>();
  useEffect(() => {
    if (!notice) return;
    const timeout = setTimeout(() => setNotice(undefined), 5_000);
    return () => clearTimeout(timeout);
  }, [notice]);
  const invitation = invitations.find((item) => item.id === selected.spaceId);
  const [manageChannel, setManageChannel] = useState<Channel>();
  const [editCategory, setEditCategory] = useState<ChannelCategory>();
  const [newChannelCategory, setNewChannelCategory] = useState<string>();
  // A rail tile's menu, beside the tile, and an action from it that waits
  // for its space to open.
  const [railMenu, setRailMenu] = useState<{ space: Space; top: number; left: number }>();
  const [railAction, setRailAction] = useState<{ spaceId: string; action: SpaceAction }>();
  const runSpaceAction = useRef<(action: SpaceAction) => void>(() => undefined);
  const openSpaceMenu = useCallback(
    (space: Space, tile: DOMRect) => setRailMenu({ space, top: tile.top, left: tile.right + 8 }),
    [],
  );
  useEffect(() => {
    if (!railAction || pending || view?.detail.space.id !== railAction.spaceId) return;
    setRailAction(undefined);
    runSpaceAction.current(railAction.action);
  }, [railAction, pending, view]);
  const [navigationOpen, showNavigation] = useState(false);
  // Where Browse is headed: it changes inside a slide's view transition, after the request.
  const navigationTarget = useRef(false);
  const notificationConversation = useRef<string | undefined>(undefined);
  notificationConversation.current =
    engaged && !navigationOpen ? (visitView?.target.channelId ?? directId ?? view?.channelId) : undefined;
  const feedbackRevision = useRef(0);
  const [feedbackArchived, setFeedbackArchived] = useState(false);
  const refreshFeedback = useCallback(
    async (before?: string, quiet = false) => {
      if (!feedbackTeam) return;
      const revision = ++feedbackRevision.current;
      if (!quiet) setFeedbackLoading(true);
      try {
        const page = await listFeedback(before, feedbackArchived);
        if (revision !== feedbackRevision.current) return;
        setFeedbackError(undefined);
        // A refresh replaces the newest page and keeps loaded older ones; "Show more" appends an older one.
        setFeedback((current) => {
          // The other list (Show archived) replaces this one whole, at once.
          const same = current?.archived === feedbackArchived ? current : undefined;
          if (before && same) {
            return { reports: [...same.reports, ...page.reports], cursor: page.cursor, archived: feedbackArchived };
          }
          const next = refreshedFeedback(same, page);
          if (
            same &&
            same.cursor === next.cursor &&
            same.reports.length === next.reports.length &&
            same.reports.every(
              (report, index) =>
                report.id === next.reports[index]?.id &&
                report.createdAt === next.reports[index]?.createdAt &&
                report.text === next.reports[index]?.text &&
                report.attachments === next.reports[index]?.attachments &&
                report.replyCount === next.reports[index]?.replyCount &&
                report.answered === next.reports[index]?.answered &&
                report.archived === next.reports[index]?.archived,
            )
          ) {
            return current;
          }
          return { ...next, archived: feedbackArchived };
        });
      } catch (reason) {
        if (revision === feedbackRevision.current) setFeedbackError(errorMessage(reason));
      } finally {
        if (revision === feedbackRevision.current) setFeedbackLoading(false);
      }
    },
    [feedbackTeam, feedbackArchived],
  );
  useEffect(() => {
    if (!feedbackTeam || !feedbackOpen) return;
    let timer: ReturnType<typeof setInterval> | undefined;
    const poll = () => {
      if (!document.hidden) void refreshFeedback(undefined, true);
    };
    const sync = () => {
      if (document.hidden) {
        if (timer !== undefined) {
          clearInterval(timer);
          timer = undefined;
        }
        return;
      }
      poll();
      timer ??= setInterval(poll, 30_000);
    };
    void refreshFeedback();
    if (!document.hidden) timer = setInterval(poll, 30_000);
    window.addEventListener("focus", sync);
    document.addEventListener("visibilitychange", sync);
    return () => {
      if (timer !== undefined) clearInterval(timer);
      window.removeEventListener("focus", sync);
      document.removeEventListener("visibilitychange", sync);
    };
  }, [refreshFeedback, feedbackTeam, feedbackOpen]);
  // Set below, once navigation is defined; read when a notification is clicked.
  const openNotification = useRef<(location: string) => boolean>(() => false);
  // Set by the polls below, so a notification can bring their next read forward.
  const [inboxRefresh, setInboxRefresh] = useState(0);
  const refreshVoiceActivity = useRef<() => void>(() => undefined);
  const leftVoice = useRef<(spaceId: string) => void>(() => undefined);
  const refreshMembership = useRef<() => void>(() => undefined);
  useEffect(() => {
    if (account?.id)
      return watchBrowserNotifications(
        account.id,
        () => notificationConversation.current,
        (kinds, direct) => {
          void refreshUnread();
          void refreshFeedback();
          setInboxRefresh((tick) => tick + 1);
          // A new conversation or request shows in the sidebar now, not at its next poll.
          if (direct || kinds.has("direct.request"))
            void listDirectConversations().then(
              (result) => setDirects(unlessSame(result.conversations)),
              () => undefined,
            );
          // So does a call that started, and an invitation in the rail.
          if (kinds.has("voice.started")) refreshVoiceActivity.current();
          if (kinds.has("space.invitation") || kinds.has("channel.invitation")) refreshMembership.current();
        },
        (location) => openNotification.current(location),
      );
  }, [account?.id, refreshUnread, refreshFeedback]);
  const changeNavigation = useCallback((open: boolean) => {
    navigationTarget.current = open;
    showNavigation(open);
  }, []);
  const setNavigationOpen = useCallback(
    (next: boolean | ((open: boolean) => boolean)) => {
      const open = typeof next === "function" ? next(navigationTarget.current) : next;
      if (open === navigationTarget.current) return;
      navigationTarget.current = open;
      transitionBrowse(open, changeNavigation);
    },
    [changeNavigation],
  );
  const spaceMenu = useRef<HTMLDetailsElement>(null);
  const channelMenu = useRef<HTMLDetailsElement>(null);
  const channelNavigationRef = useRef<HTMLElement>(null);
  const [channelsExpanded, setChannelsExpanded] = useState(true);
  const [collapsedCategories, setCollapsedCategories] = useCollapsedCategories();

  useEffect(() => {
    const openMenus = () =>
      [
        spaceMenu.current,
        channelMenu.current,
        ...document.querySelectorAll<HTMLDetailsElement>(
          ".channel-menu[open], .chat-title-menu[open], .rail-space-menu[open]",
        ),
      ].filter((menu): menu is HTMLDetailsElement => !!menu?.open);
    const dismiss = (event: PointerEvent) => {
      // Every menu, including DM rows outside the channel list and the phone
      // conversation title: Safari does not focus a tapped <summary>, so onBlur
      // alone never closes them on an outside tap.
      for (const menu of openMenus()) if (!menu.contains(event.target as Node)) menu.open = false;
    };
    // Safari and Firefox on macOS do not focus a clicked <summary> either, so
    // the menus' own Escape handlers never see the key after a mouse open.
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      const menus = openMenus();
      if (!menus.length) return;
      event.preventDefault();
      for (const menu of menus) closeMenu(menu);
    };
    document.addEventListener("pointerdown", dismiss);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", dismiss);
      document.removeEventListener("keydown", escape);
    };
  }, []);

  const choose = (
    spaceId?: string,
    channelId?: string,
    replace = false,
    dmId?: string,
    visit?: VisitTarget,
    reveal = false,
  ) => {
    navigationRevision.current++;
    // Settling the space under an open visit keeps its report in focus.
    if (!visit || !sameVisit(visit, selected.visit)) setFocusMessage(undefined);
    if (spaceMenu.current) spaceMenu.current.open = false;
    if (channelMenu.current) channelMenu.current.open = false;
    channelNavigationRef.current?.querySelectorAll<HTMLDetailsElement>(".channel-menu[open]").forEach((menu) => {
      menu.open = false;
    });
    // A repeated click must not replace `selected`: that would restart the
    // navigation effect and remount Chat, losing its draft and scroll state.
    // Comparing with the requested selection (rather than `view`) also folds
    // duplicate clicks into one pending request. If another channel is pending,
    // clicking the still-visible channel differs from `selected` and therefore
    // intentionally cancels that navigation.
    if (
      spaceId === selected.spaceId &&
      channelId === selected.channelId &&
      dmId === selected.dmId &&
      sameVisit(visit, selected.visit)
    ) {
      if (channelId || dmId || visit || reveal) setNavigationOpen(false);
      // Previewing the channel already on screen from Browse still closes it.
      setBrowseOpen(false);
      return;
    }
    activeSpace.current = spaceId;
    setRailAction(undefined);
    setMembershipError(undefined);
    setBrowseOpen(false);
    setChannelInvitation(undefined);
    setLeavingChannel(undefined);
    if (spaceId && !dmId && !visit && !invitations.some((item) => item.id === spaceId)) {
      const cached = navigation.current.peek(spaceId, channelId);
      if (cached) {
        setError(undefined);
        setPending(false);
        setView(cached);
        setDirectView(undefined);
        if (channelId) setNavigationOpen(false);
      }
    }
    const query = new URLSearchParams();
    if (spaceId) query.set("space", spaceId);
    if (channelId) query.set("channel", channelId);
    if (dmId) query.set("dm", dmId);
    if (visit) visitQuery(query, visit);
    if (!embedded)
      window.history[replace ? "replaceState" : "pushState"]({}, "", `/spaces${query.size ? `?${query}` : ""}`);
    setSelected({ spaceId, channelId, dmId, visit, reveal });
  };

  const openVisit = (report: FeedbackReport) => {
    choose(detail?.space.id || undefined, undefined, false, undefined, {
      channelId: report.channel.id,
      messageId: report.messageId,
      threadRootId: report.threadRootId,
      reporter: report.reporter,
    });
    setFeedbackOpen(false);
    setNavigationOpen(false);
  };

  const openDirect = (conversation: DirectConversation) => {
    choose(detail?.space.id || undefined, undefined, false, conversation.id);
    setNavigationOpen(false);
  };

  // A call starting in one of your DMs rings here until you answer, decline, it
  // ends, or it gives up. Accepting opens the DM and joins its call.
  const [ringing, setRinging] = useState<Ringing>();
  const [answer, setAnswer] = useState<{ id: string; at: number }>();
  const callChannel = useRef<string | undefined>(undefined);
  const declined = useRef(new Set<string>());
  useEffect(() => {
    if (!account?.id || embedded) return;
    const subscription = appGateway().subscribe(
      { kind: "notifications" },
      {
        event: (value) => {
          const call = ringingFrom(value);
          if (!call || declined.current.has(call.notificationId) || callChannel.current === call.conversationId) return;
          setRinging(call);
        },
      },
    );
    void subscription.ready.catch(() => undefined);
    return () => subscription.unsubscribe();
  }, [account?.id, embedded]);
  const callSpace = useRef<string | undefined>(undefined);
  const onCallChange = useCallback((channelId: string | undefined, spaceId: string | undefined) => {
    callChannel.current = channelId;
    if (callSpace.current && callSpace.current !== spaceId) leftVoice.current(callSpace.current);
    callSpace.current = spaceId;
    if (channelId) setRinging((call) => (call?.conversationId === channelId ? undefined : call));
  }, []);
  const declineCall = () => {
    if (ringing) declined.current.add(ringing.notificationId);
    setRinging(undefined);
  };
  const acceptCall = () => {
    if (!ringing) return;
    const call = ringing;
    declined.current.add(call.notificationId);
    setRinging(undefined);
    const conversation = directs.find((item) => item.id === call.conversationId);
    if (conversation) {
      openDirect(conversation);
      setAnswer({ id: conversation.id, at: Date.now() });
      return;
    }
    // Refresh directs in place instead of reloading the whole page (which would drop answer intent).
    void listDirectConversations()
      .then((fresh) => {
        setDirects(fresh.conversations);
        const found = fresh.conversations.find((item) => item.id === call.conversationId);
        if (found) {
          openDirect(found);
          setAnswer({ id: found.id, at: Date.now() });
        } else {
          window.location.assign(`/spaces?dm=${call.conversationId}`);
        }
      })
      .catch(() => {
        window.location.assign(`/spaces?dm=${call.conversationId}`);
      });
  };

  // A clicked notification opens its conversation in place, like the sidebar
  // does: loading the page again would end a voice call and drop drafts.
  // Invitations, and conversations this page doesn't know yet, still load the
  // page, which reads them fresh.
  openNotification.current = (location) => {
    if (embedded || loading) return false;
    const url = new URL(location, window.location.origin);
    const query = url.searchParams;
    if (url.pathname !== "/spaces" || query.has("invite")) return false;
    const feedback = query.get("feedback");
    const dm = query.get("dm");
    const spaceId = query.get("space");
    const channelId = query.get("channel");
    const conversation = dm ? directs.find((item) => item.id === dm) : undefined;
    if (feedback && feedbackTeam)
      choose(detail?.space.id || undefined, undefined, false, undefined, {
        channelId: feedback,
        messageId: query.get("message") ?? undefined,
        threadRootId: query.get("thread") ?? undefined,
      });
    else if (conversation) choose(detail?.space.id || undefined, undefined, false, conversation.id);
    else if (spaceId && channelId && spaces.some((space) => space.id === spaceId)) choose(spaceId, channelId);
    else return false;
    // As Back does: dialogs belong to the view being left.
    setDialog(undefined);
    setManageChannel(undefined);
    setNavigationOpen(false);
    return true;
  };

  const selfDirect = directs.find((conversation) => isSelfDirect(conversation, account?.id));
  const openSelfDirect = async () => {
    if (!account?.username || selfDirectPending) return;
    if (selfDirect) return openDirect(selfDirect);
    const request = ++navigationRevision.current;
    setSelfDirectPending(true);
    setDirectError(undefined);
    try {
      const conversation = await createDirectConversation(account.username);
      setDirects((current) => [conversation, ...current.filter((item) => item.id !== conversation.id)]);
      if (request === navigationRevision.current) openDirect(conversation);
    } catch (reason) {
      setDirectError(errorMessage(reason));
    } finally {
      setSelfDirectPending(false);
    }
  };

  const refreshDirects = async () => {
    try {
      setDirects((await listDirectConversations()).conversations);
      setDirectError(undefined);
    } catch (reason) {
      setDirectError(errorMessage(reason));
    }
  };

  useEffect(() => {
    if (!account) return;
    let current = true;
    let refreshing = false;
    let lastAt = 0;
    const refresh = (force = false) => {
      if (document.visibilityState !== "visible" || refreshing) return;
      const now = Date.now();
      if (!force && now - lastAt < wakeGapMs()) return;
      refreshing = true;
      lastAt = now;
      void listDirectConversations()
        .then((result) => {
          if (current) {
            setDirects(unlessSame(result.conversations));
            setDirectError(undefined);
          }
        })
        .catch((reason) => {
          if (current) setDirectError(errorMessage(reason));
        })
        .finally(() => {
          refreshing = false;
        });
    };
    const onVisible = () => refresh(false);
    // Account initialization below owns the first read. Start only the poll
    // here, otherwise mounting the page fetches the same DM list twice.
    const stopPoll = shellPoll(() => refresh(true));
    document.addEventListener("visibilitychange", onVisible);
    // Blocked accounts' messages collapse in every chat.
    void refreshBlocks().catch(() => undefined);
    // Mutes dim sidebar rows; menus and settings read the same copy.
    void refreshNotificationSettings().catch(() => undefined);
    return () => {
      current = false;
      stopPoll();
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [account?.id]);

  const directAccessible = directs.some((item) => item.id === selected.dmId);
  useEffect(() => {
    // The "not accessible" notice belongs to the DM that was asked for; leaving it clears it.
    const clearInaccessible = () =>
      setDirectError((current) => (current === INACCESSIBLE_DIRECT ? undefined : current));
    // A profile card waiting on another DM (or on none) stops waiting.
    if (directShown.current && directShown.current.id !== selected.dmId) settleDirectShown();
    if (loading || directsLoading || !selected.dmId) {
      setPendingDirect(undefined);
      // Space navigation clears the DM when the target channel is ready.
      if (loading || !selected.spaceId) setDirectView(undefined);
      clearInaccessible();
      return;
    }
    const conversation = directs.find((item) => item.id === selected.dmId);
    if (!conversation) {
      directCache.current.forget(selected.dmId);
      setDirectView(undefined);
      setPendingDirect(undefined);
      setDirectError((current) => current ?? INACCESSIBLE_DIRECT);
      settleDirectShown();
      return;
    }
    // A refreshed list can restore access after an earlier failure.
    clearInaccessible();
    const cached = directCache.current.peek(conversation.id);
    if (cached?.history) {
      directCache.current.remember(conversation.id, cached);
      setDirectView({ conversation, ...cached });
      setPendingDirect(undefined);
      setNavigationOpen(false);
      settleDirectShown();
      return;
    }
    const controller = new AbortController();
    setPendingDirect(conversation.id);
    void directCache.current
      .take(conversation.id, controller.signal)
      .then((next) => {
        if (controller.signal.aborted) return;
        directCache.current.remember(conversation.id, next);
        // Commit the title and messages together; ChatClient receives this
        // exact snapshot, so it resumes replay without another history GET.
        setDirectView({ conversation, ...next });
        setPendingDirect(undefined);
        setNavigationOpen(false);
        settleDirectShown();
      })
      .catch((reason) => {
        if (controller.signal.aborted) return;
        directCache.current.forget(conversation.id);
        setPendingDirect(undefined);
        setDirectView((shown) => (shown?.conversation.id === conversation.id ? undefined : shown));
        setDirectError(errorMessage(reason));
        settleDirectShown();
      });
    return () => controller.abort();
  }, [selected.dmId, loading, directsLoading, directAccessible]);

  // Prepare the report's root context before replacing the visible conversation.
  const visit = selected.visit;
  useEffect(() => {
    if (!visit) {
      setVisitView(undefined);
      return;
    }
    const controller = new AbortController();
    // Keep the previous target and its messages together until context is ready.
    void loadChatHistory(visit.channelId, controller.signal, visit.threadRootId ?? visit.messageId)
      .then((history) => {
        if (controller.signal.aborted) return;
        setDirectView(undefined);
        setVisitView({ target: visit, history });
        setFocusMessage(
          visit.messageId
            ? {
                id: visit.messageId,
                channelId: visit.channelId,
                threadRootId: visit.threadRootId !== visit.messageId ? visit.threadRootId : undefined,
              }
            : undefined,
        );
        setNavigationOpen(false);
      })
      .catch((reason) => {
        if (controller.signal.aborted) return;
        setVisitView({
          target: visit,
          historyError:
            reason instanceof ChatHistoryError && reason.status === 404
              ? "This conversation is no longer available."
              : errorMessage(reason),
        });
        setNavigationOpen(false);
      });
    return () => controller.abort();
  }, [visit?.channelId, visit?.messageId, visit?.threadRootId]);

  const readDirect = (seq: string) => {
    const conversation = directView?.conversation;
    const accountId = account?.id;
    if (!accountId || !conversation) return;
    const latest = directs.find((item) => item.id === conversation.id);
    if (latest && BigInt(latest.readSeq) >= BigInt(seq)) return;
    const key = `dm:${conversation.id}`;
    if (BigInt(channelReads.current.get(key) ?? "0") >= BigInt(seq)) return;
    const pending = channelReadsPending.current.get(key);
    if (pending) {
      if (BigInt(seq) > BigInt(pending.seq)) pending.seq = seq;
      return;
    }
    const acknowledge = (ackSeq: string) => {
      channelReadAt.current.set(key, performance.now());
      void readDirectConversation(conversation.id, ackSeq)
        .then(() => {
          if (unreadAccount.current !== accountId) return;
          const previous = channelReads.current.get(key) ?? "0";
          channelReads.current.set(key, BigInt(previous) > BigInt(ackSeq) ? previous : ackSeq);
          // Reading along at the live end changes no count: skip the snapshot.
          if (readChangesUnread()) unreadChanged();
          setDirects((current) =>
            current.map((item) =>
              item.id === conversation.id
                ? {
                    ...item,
                    readSeq: BigInt(item.readSeq) > BigInt(ackSeq) ? item.readSeq : ackSeq,
                    lastSeq: BigInt(item.lastSeq) > BigInt(ackSeq) ? item.lastSeq : ackSeq,
                  }
                : item,
            ),
          );
        })
        .catch(() => undefined);
    };
    const wait = (channelReadAt.current.get(key) ?? -Infinity) + 1_000 - performance.now();
    if (wait <= 0) return acknowledge(seq);
    const read = {
      seq,
      timer: setTimeout(() => {
        channelReadsPending.current.delete(key);
        if (unreadAccount.current === accountId) acknowledge(read.seq);
      }, wait),
    };
    channelReadsPending.current.set(key, read);
  };

  const readSpaceChannel = (seq: string) => {
    const spaceId = view?.detail.space.id;
    const channelId = view?.channelId;
    const accountId = account?.id;
    if (!accountId || !spaceId || !channelId || BigInt(channelReads.current.get(channelId) ?? "0") >= BigInt(seq))
      return;
    // Every event in the open channel moves its read position. Acknowledge at
    // most once a second, sending the newest position when the second is up.
    const pending = channelReadsPending.current.get(channelId);
    if (pending) {
      if (BigInt(seq) > BigInt(pending.seq)) pending.seq = seq;
      return;
    }
    const acknowledge = (seq: string) => {
      channelReadAt.current.set(channelId, performance.now());
      void readChannel(spaceId, channelId, seq)
        .then(() => {
          if (unreadAccount.current !== accountId) return;
          const previous = channelReads.current.get(channelId) ?? "0";
          channelReads.current.set(channelId, BigInt(previous) > BigInt(seq) ? previous : seq);
          // Reading along at the live end changes no count: skip the snapshot.
          if (!readChangesUnread(channelId)) return;
          unreadRevision.current++;
          unreadChanged();
          setUnreadSpaces((current) =>
            current
              .map((space) =>
                space.id !== spaceId
                  ? space
                  : {
                      ...space,
                      channels: space.channels.filter(
                        (item) => item.id !== channelId || BigInt(item.lastSeq) > BigInt(seq),
                      ),
                    },
              )
              .filter((space) => space.channels.length),
          );
        })
        .catch(() => undefined);
    };
    const wait = (channelReadAt.current.get(channelId) ?? -Infinity) + 1_000 - performance.now();
    if (wait <= 0) return acknowledge(seq);
    const read = {
      seq,
      timer: setTimeout(() => {
        channelReadsPending.current.delete(channelId);
        if (unreadAccount.current === accountId) acknowledge(read.seq);
      }, wait),
    };
    channelReadsPending.current.set(channelId, read);
  };

  // Mark unread: the server moves the position back; the sidebar follows at once.
  const markDirectUnread = async (seq: string) => {
    const conversation = directView?.conversation;
    if (!conversation) return;
    const key = `dm:${conversation.id}`;
    // A read still waiting to go out would move the position forward again.
    clearTimeout(channelReadsPending.current.get(key)?.timer);
    channelReadsPending.current.delete(key);
    await readDirectConversation(conversation.id, seq, true);
    unreadChanged();
    channelReads.current.set(key, seq);
    setDirects((current) =>
      current.map((item) =>
        item.id === conversation.id && BigInt(item.readSeq) > BigInt(seq) ? { ...item, readSeq: seq } : item,
      ),
    );
    void refreshDirects();
  };
  const markChannelUnread = async (seq: string) => {
    const spaceId = view?.detail.space.id;
    const channelId = view?.channelId;
    if (!spaceId || !channelId) return;
    // A read still waiting to go out would move the position forward again.
    clearTimeout(channelReadsPending.current.get(channelId)?.timer);
    channelReadsPending.current.delete(channelId);
    await readChannel(spaceId, channelId, seq, true);
    unreadChanged();
    channelReads.current.set(channelId, seq);
    void refreshUnread();
  };

  // A message link opens its message in place once the API confirms the
  // reader can see it; anyone else learns nothing about it.
  const openMessageLink = async (link: MessageLink) => {
    const revision = navigationRevision.current;
    let resolved;
    try {
      resolved = await resolveMessageLink(link);
    } catch {
      setNotice("Couldn’t open that message. Try again.");
      return;
    }
    if (revision !== navigationRevision.current) return;
    if (!resolved) {
      setNotice("You can’t view that message.");
      return;
    }
    const { message } = resolved;
    if (resolved.spaceId) choose(resolved.spaceId, message.channelId);
    else {
      if (!directs.some((item) => item.id === message.channelId)) await refreshDirects();
      if (revision !== navigationRevision.current) return;
      choose(detail?.space.id || undefined, undefined, false, message.channelId);
    }
    if (message.deletedAt) setNotice("That message was deleted.");
    else {
      // Like an inbox row: highlight the message; only a reply opens its thread.
      const target = { id: message.id, channelId: message.channelId, threadRootId: message.threadRootId };
      inboxFocus.current = target;
      setFocusMessage(target);
    }
    setNavigationOpen(false);
  };
  const openMessageLinkRef = useRef(openMessageLink);
  openMessageLinkRef.current = openMessageLink;
  const openMessageLinkStable = useCallback((link: MessageLink) => void openMessageLinkRef.current(link), []);
  const openLinkFromUrl = useRef(true);
  useEffect(() => {
    if (loading || embedded || !account || !openLinkFromUrl.current) return;
    openLinkFromUrl.current = false;
    const value = new URLSearchParams(window.location.search).get("link");
    const link = value ? messageLink(`caper://m/${value}`) : undefined;
    if (link) void openMessageLink(link);
  }, [loading, account?.id]);

  // A pointer sweeping down the sidebar prefetches only the row it rests on,
  // not every row it crosses.
  const prefetchTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const prefetchSoon = (run: () => void) => {
    clearTimeout(prefetchTimer.current);
    prefetchTimer.current = setTimeout(run, 100);
  };
  const prefetch = (spaceId: string, channelId?: string) => {
    if (spaceId === detail?.space.id && (!channelId || channelId === view?.channelId)) return;
    prefetchSoon(() => void navigation.current.prepare(spaceId, channelId).catch(() => undefined));
  };
  const prefetchDirect = (conversation?: DirectConversation) => {
    if (conversation && conversation.id !== directId && conversation.id !== pendingDirect)
      prefetchSoon(() => directCache.current.prefetch(conversation.id));
  };

  useEffect(() => {
    if (!embedded && account?.id && view && !selected.dmId && !selected.visit) rememberSpaceLanding(account.id, view);
  }, [account?.id, view, selected.dmId, selected.visit, embedded]);

  useEffect(() => {
    if (embedded) return;
    const pop = () => {
      navigationRevision.current++;
      setFocusMessage(undefined);
      // Space and channel dialogs belong to the view being left; closing them
      // keeps a save from applying stale state to the space Back opens.
      setDialog(undefined);
      setManageChannel(undefined);
      setBrowseOpen(false);
      setChannelInvitation(undefined);
      setLeavingChannel(undefined);
      setSelected(selectedFromUrl());
    };
    window.addEventListener("popstate", pop);
    return () => window.removeEventListener("popstate", pop);
  }, []);

  useEffect(() => {
    let current = true;
    const spacesPromise = !stale && initialSpaceList ? Promise.resolve(initialSpaceList) : listSpaces();
    const inFlightStartupDirects = !stale && !initialDirects ? takeStartupDirects() : undefined;
    const directsPromise =
      !stale && initialDirects
        ? Promise.resolve({ conversations: initialDirects })
        : inFlightStartupDirects
          ? inFlightStartupDirects.then((conversations) =>
              conversations ? { conversations } : listDirectConversations(),
            )
          : listDirectConversations();
    // Avoid unhandled rejections if account validation redirects or reloads before these settle.
    spacesPromise.catch(() => undefined);
    directsPromise.catch(() => undefined);
    void (initialAccount && !stale ? Promise.resolve(initialAccount) : getAccount())
      .then(async (nextAccount) => {
        if (!current) return;
        if (nextAccount && (!nextAccount.username || !nextAccount.displayName))
          return void window.location.assign(beforeSpaces("/profile", window.location.search));
        if (!nextAccount) return void window.location.replace(beforeSpaces("/login", window.location.search));
        // A saved screen from another account is never refreshed into this one.
        if (stale && nextAccount.id !== initialAccount?.id) return void window.location.reload();
        const result = await spacesPromise;
        if (!current) return;
        setVerified(true);
        setAccount(nextAccount);
        setSpaces(result.spaces);
        setInvitations(result.invitations ?? []);
        setLimits(result.limits);
        // Opening the landing channel must not wait for the independent DM list.
        setLoading(false);
        // Best effort: without an answer the offer simply waits for the next visit.
        void getOfficialSpace()
          .then((official) => {
            if (current && official.offer && official.space) setOfficialOffer({ ...official, space: official.space });
          })
          .catch(() => undefined);
        if (![...result.spaces, ...(result.invitations ?? [])].some((space) => space.id === selected.spaceId))
          choose(result.spaces[0]?.id, undefined, true, selected.dmId, selected.visit);
        try {
          const conversations = (await directsPromise).conversations;
          if (current) setDirects(conversations);
        } catch (reason) {
          if (current) setDirectError(errorMessage(reason));
        } finally {
          if (current) setDirectsLoading(false);
        }
      })
      .catch((reason) => {
        // Offline, a saved screen stays up; its chat shows the connection state.
        if (current && !stale) {
          setError(errorMessage(reason));
          setLoading(false);
        }
      });
    return () => {
      current = false;
    };
  }, []);

  useEffect(() => {
    if (preparedLanding.current) {
      preparedLanding.current = false;
      if (initialView) {
        navigation.current.remember(initialView);
        const query = new URLSearchParams(window.location.search);
        query.set("space", initialView.detail.space.id);
        if (initialView.channelId) query.set("channel", initialView.channelId);
        else query.delete("channel");
        if (!embedded) window.history.replaceState({}, "", `/spaces?${query}`);
      }
      // A saved screen goes on to fetch the space again, keeping its messages.
      if (!stale) return;
    }
    if (invitation) {
      setView(undefined);
      setPending(false);
      setError(undefined);
      return;
    }
    if (loading || !selected.spaceId) {
      return;
    }
    // DMs are global conversations. Switching them inside the displayed space
    // must not reload its channels or flash the rail's busy highlight.
    if ((selected.dmId || selected.visit) && selected.spaceId === view?.detail.space.id) {
      setPending(false);
      return;
    }
    let current = true;
    setError(undefined);
    const cached = navigation.current.peek(selected.spaceId, selected.channelId);
    // Space tiles switch the channel list in Browse; revealing a conversation
    // requires an explicit channel/DM/visit selection or a joined space, including cached loads.
    const openConversation = !!(selected.channelId || selected.dmId || selected.visit || selected.reveal);
    let busyTimer: ReturnType<typeof setTimeout> | undefined;
    if (cached) {
      setPending(false);
      setView((shown) => (shown === cached ? shown : cached));
      if (!selected.dmId) setDirectView(undefined);
      if (openConversation) setNavigationOpen(false);
    } else {
      // Show the busy tile only when opening takes a moment, so fast switches never flash dim.
      busyTimer = setTimeout(() => {
        if (current) setPending(true);
      }, 150);
    }
    const spaceAbort = new AbortController();
    // A report prepares its own context; only the surrounding space metadata
    // is needed here, never a competing latest-page conversation.
    void (
      selected.visit
        ? getSpace(selected.spaceId, spaceAbort.signal).then((detail) => ({ detail }) as PreparedSpace)
        : navigation.current.take(selected.spaceId, selected.channelId, undefined, spaceAbort.signal)
    )
      .then((next) => {
        clearTimeout(busyTimer);
        if (!current) return;
        // Commit the channel list and first history together. Until this point,
        // the existing Call (including its draft and live connections) stays put.
        navigation.current.remember(next);
        setView((shown) => (samePreparedSpace(shown, next) ? shown : next));
        if (!selected.dmId) setDirectView(undefined);
        setPending(false);
        if (openConversation) setNavigationOpen(false);
        const query = new URLSearchParams({ space: next.detail.space.id });
        if (next.channelId) query.set("channel", next.channelId);
        if (selected.dmId) {
          query.delete("channel");
          query.set("dm", selected.dmId);
        }
        if (selected.visit) visitQuery(query, selected.visit);
        if (!embedded) window.history.replaceState({}, "", `/spaces?${query}`);
      })
      .catch((reason) => {
        clearTimeout(busyTimer);
        if (current) {
          if (
            (reason instanceof SpacesApiError || reason instanceof ChatHistoryError) &&
            [401, 403, 404].includes(reason.status)
          ) {
            navigation.current.forget(selected.spaceId!);
            if (reason instanceof SpacesApiError && reason.message === CHANNEL_GONE) {
              // Only the channel went, not the space: land on the space's own
              // channel and say why, instead of a page whose retry asks for
              // the same missing channel again.
              setNotice("This channel is no longer available.");
              choose(selected.spaceId, undefined, true);
              setPending(false);
              return;
            }
            setView((shown) => (shown?.detail.space.id === selected.spaceId ? undefined : shown));
            if (reason instanceof SpacesApiError && reason.status === 404 && reason.message === "resource not found") {
              const remaining = latestSpaces.current.filter((space) => space.id !== selected.spaceId);
              setSpaces(remaining);
              setDialog(undefined);
              setManageChannel(undefined);
              setNotice("This space is no longer available.");
              choose(remaining[0]?.id, undefined, true);
              setPending(false);
              return;
            }
          }
          setError(errorMessage(reason));
          setPending(false);
        }
      });
    return () => {
      current = false;
      spaceAbort.abort();
      clearTimeout(busyTimer);
    };
  }, [selected, loading, invitation?.id]);

  const [voiceActivity, setVoiceActivity] = useState<string[]>([]);
  useEffect(() => {
    setVoiceActivity([]);
    if (!account) return;
    let current = true;
    let refreshing = false;
    let lastAt = 0;
    const refresh = async (force = false) => {
      if (document.hidden || refreshing) return;
      const now = Date.now();
      if (!force && now - lastAt < wakeGapMs()) return;
      refreshing = true;
      lastAt = now;
      try {
        const result = await listSpaceVoiceActivity();
        if (current) setVoiceActivity(unlessSame(result.spaceIds));
      } catch {
        if (current) setVoiceActivity([]);
      } finally {
        refreshing = false;
      }
    };
    void refresh(true);
    refreshVoiceActivity.current = () => void refresh(true);
    // The rail stops showing voice in a space you just left at once, not at the
    // next poll; a read once your leave has landed restores it if others remain.
    let leftTimer: ReturnType<typeof setTimeout> | undefined;
    leftVoice.current = (spaceId) => {
      setVoiceActivity((spaces) => (spaces.includes(spaceId) ? spaces.filter((id) => id !== spaceId) : spaces));
      clearTimeout(leftTimer);
      leftTimer = setTimeout(() => void refresh(true), 2_000);
    };
    const onFocusOrVisible = () => void refresh(false);
    const stopPoll = shellPoll(() => void refresh(true));
    window.addEventListener("focus", onFocusOrVisible);
    document.addEventListener("visibilitychange", onFocusOrVisible);
    return () => {
      current = false;
      refreshVoiceActivity.current = () => undefined;
      leftVoice.current = () => undefined;
      clearTimeout(leftTimer);
      stopPoll();
      window.removeEventListener("focus", onFocusOrVisible);
      document.removeEventListener("visibilitychange", onFocusOrVisible);
    };
  }, [account?.id]);

  // Membership can change in another account/tab while this page is open.
  // Reconcile the rail on focus and on the shell poll; transport authorization
  // still enforces access independently of this UI refresh.
  const latestInvitationId = useRef(invitation?.id);
  latestInvitationId.current = invitation?.id;
  const latestChoose = useRef(choose);
  latestChoose.current = choose;
  const latestReplaceDetail = useRef<(incoming: SpaceDetail) => void>(() => undefined);
  useEffect(() => {
    if (loading || !account) return;
    let current = true;
    let refreshing = false;
    let lastAt = 0;
    // The space whose detail was last fetched here, and the feed connection
    // that fetch ran during. Every change to it arrives as `space.permissions`
    // on that connection, so the timer poll skips it until the feed reconnects
    // or another space is shown (it may come from the navigation cache).
    let checked: { spaceId: string; session: number | undefined } | undefined;
    const refresh = async (force = false, detail = true) => {
      if (document.hidden || refreshing) return;
      const now = Date.now();
      if (!force && now - lastAt < wakeGapMs()) return;
      refreshing = true;
      lastAt = now;
      try {
        const revision = membershipRevision.current;
        const ordered = orderRevision.current;
        const result = await listSpaces();
        if (!current) return;
        const available = new Set(result.spaces.map((space) => space.id));
        for (const space of latestSpaces.current) if (!available.has(space.id)) navigation.current.forget(space.id);
        // A list fetched before a drag still has the old order; the next poll has the new one.
        if (ordered === orderRevision.current) setSpaces(unlessSame(result.spaces));
        setInvitations(unlessSame(result.invitations ?? []));
        const currentDetailId = shownDetail.current?.space.id;
        const currentSelection = latestSelected.current;
        if (currentDetailId && !available.has(currentDetailId)) {
          setView(undefined);
          setDialog(undefined);
          setManageChannel(undefined);
          setNotice("This space is no longer available.");
          latestChoose.current(result.spaces[0]?.id, undefined, true, currentSelection.dmId, currentSelection.visit);
        }
        if (
          latestInvitationId.current &&
          !(result.invitations ?? []).some((item) => item.id === latestInvitationId.current)
        )
          latestChoose.current(result.spaces[0]?.id, undefined, true, currentSelection.dmId, currentSelection.visit);
        if (detail && currentDetailId && available.has(currentDetailId) && !membershipSubmitting.current) {
          const session = feedSession();
          const next = await getSpace(currentDetailId);
          checked = { spaceId: currentDetailId, session };
          // Replacing forgets every visited channel's saved history in the
          // space, so an unchanged poll result must not cost a refetch later.
          if (
            current &&
            revision === membershipRevision.current &&
            activeSpace.current === next.space.id &&
            !deepEqual(next, shownDetail.current)
          ) {
            const shown = shownChannel.current;
            latestReplaceDetail.current(next);
            // Behind an open DM the sidebar just updates: nothing on screen changed.
            if (shown && !latestSelected.current.dmId && !next.channels.some((item) => item.id === shown)) {
              // The open channel was deleted or closed to this account: say
              // so, and stop the address naming a channel that is gone.
              setNotice("This channel is no longer available.");
              setManageChannel((managed) => (managed?.id === shown ? undefined : managed));
              latestChoose.current(next.space.id, undefined, true, undefined, latestSelected.current.visit);
            }
          }
        }
      } catch {
        /* An outage is not revocation; keep known navigation. */
      } finally {
        refreshing = false;
      }
    };
    refreshMembership.current = () => void refresh(true);
    const onFocusOrVisible = () => void refresh(false);
    const stopPoll = shellPoll(() => {
      const session = feedSession();
      const fresh =
        session !== undefined && checked?.session === session && checked.spaceId === shownDetail.current?.space.id;
      void refresh(true, !fresh);
    });
    window.addEventListener("focus", onFocusOrVisible);
    document.addEventListener("visibilitychange", onFocusOrVisible);
    return () => {
      current = false;
      refreshMembership.current = () => undefined;
      stopPoll();
      window.removeEventListener("focus", onFocusOrVisible);
      document.removeEventListener("visibilitychange", onFocusOrVisible);
    };
  }, [loading, account?.id]);

  // The list is polled and updated on accept, so read the latest status from it.
  const currentDirect = directView
    ? (directs.find((conversation) => conversation.id === directView.conversation.id) ?? directView.conversation)
    : undefined;
  // A two-person DM; groups have no single peer to block or accept.
  const currentPair: PairConversation | undefined = currentDirect?.peer ? currentDirect : undefined;
  const currentGroup = currentDirect?.group ? currentDirect : undefined;
  const directBlocked = !!currentPair && blockedIds.has(currentPair.peer.id);
  const directCanBlock = !!currentPair && !currentPair.peer.admin && !currentPair.peer.team;
  const directLocked = !!currentDirect && (directBlocked || directStatus(currentDirect) === "incoming");
  const acceptRequest = async (request: DirectConversation) => {
    const accepted = await acceptDirectRequest(request.id);
    setDirects((current) => current.map((conversation) => (conversation.id === accepted.id ? accepted : conversation)));
  };
  const declineRequest = async (request: DirectConversation) => {
    await declineDirectRequest(request.id);
    leaveRequest(request);
  };
  const directPeer = (conversation: PairConversation): BlockedAccount => ({ ...conversation.peer });
  const directBridgeRef = useRef({
    acceptRequest,
    declineRequest,
    unblock,
  });
  directBridgeRef.current.acceptRequest = acceptRequest;
  directBridgeRef.current.declineRequest = declineRequest;
  directBridgeRef.current.unblock = unblock;
  const currentPairStatus = currentPair ? directStatus(currentPair) : undefined;
  // Keep blocking secondary: the name menu on phones and the profile menu elsewhere.
  const directMenuItems = useMemo(
    () =>
      currentGroup ? (
        <>
          <button type="button" aria-haspopup="dialog" onClick={() => setGroupSettings(currentGroup)}>
            <Users aria-hidden="true" />
            Group settings
          </button>
          <button type="button" aria-haspopup="dialog" onClick={() => setLeavingGroup(currentGroup)}>
            <LogOut aria-hidden="true" />
            Leave group
          </button>
        </>
      ) : currentPair && currentPair.peer.id !== account?.id && directBlocked ? (
        <button type="button" onClick={() => void directBridgeRef.current.unblock(currentPair.peer.id)}>
          <Ban aria-hidden="true" />
          Unblock @{currentPair.peer.username}
        </button>
      ) : currentPair &&
        currentPair.peer.id !== account?.id &&
        !directBlocked &&
        directCanBlock &&
        currentPairStatus !== "incoming" ? (
        <button type="button" aria-haspopup="dialog" onClick={() => setBlockTarget(directPeer(currentPair))}>
          <Ban aria-hidden="true" />
          Block @{currentPair.peer.username}
        </button>
      ) : undefined,
    [currentGroup, currentPair, account?.id, directBlocked, directCanBlock, currentPairStatus],
  );
  const directActions = useMemo(
    () =>
      !currentPair || currentPair.peer.id === account?.id ? undefined : directBlocked ? (
        <BlockedBar conversation={currentPair} />
      ) : currentPairStatus === "incoming" ? (
        <RequestBar
          key={currentPair.id}
          conversation={currentPair}
          onAccept={() => directBridgeRef.current.acceptRequest(currentPair)}
          onDecline={() => directBridgeRef.current.declineRequest(currentPair)}
          onBlock={() => setBlockTarget(directPeer(currentPair))}
        />
      ) : undefined,
    [currentPair, account?.id, directBlocked, currentPairStatus],
  );
  const visitHistory = visitView?.history;
  const channel = visitView
    ? {
        id: visitView.target.channelId,
        name: visitHistory?.channel.name ?? "",
        spaceId: "",
        private: true,
      }
    : directView
      ? // The listed copy carries the peer's latest name, as the sidebar shows it.
        {
          id: directView.conversation.id,
          name: directTitle(currentDirect ?? directView.conversation),
          spaceId: "",
          private: true,
        }
      : detail?.channels.find((item) => item.id === view?.channelId);
  // The owner as a person: owned-space limits and deleting the space. Every
  // management control follows the viewer's permission bits instead.
  const owner = !!account && detail?.space.ownerId === account.id;
  const permissions = detail ? spaceBits(detail.space, account?.id) : 0n;
  const manageChannels = has(permissions, "MANAGE_CHANNELS");
  const channelSettings = canOpenChannelSettings(permissions);
  // Leaving a private channel keeps access for the owner and administrators.
  const keepsPrivateAccess = owner || has(permissions, "ADMINISTRATOR");
  const ownedCount = account ? spaces.filter((space) => space.ownerId === account.id).length : 0;
  const canCreateSpace =
    !!limits && ownedCount < limits.ownedSpaces && spaces.filter((space) => !space.demo).length < limits.totalSpaces;
  const canCreateChannel = !!limits && !!detail && detail.channels.length < limits.channelsPerSpace;
  const replaceDetail = (incoming: SpaceDetail) => {
    navigation.current.forget(incoming.space.id);
    // A partial update (a rename's space, an older server) keeps the bits already known.
    const next = keepPermissions(incoming, shownDetail.current);
    setView((current) => {
      if (!current || current.detail.space.id !== next.space.id) return current;
      const merged = keepPermissions(next, current.detail);
      const retained = merged.channels.some((item) => item.id === current.channelId);
      const updated = retained
        ? { ...current, detail: merged }
        : { detail: merged, channelId: merged.channels.find((item) => item.joined !== false)?.id };
      navigation.current.remember(updated);
      return updated;
    });
    setSpaces((current) => current.map((space) => (space.id === next.space.id ? next.space : space)));
  };
  latestReplaceDetail.current = replaceDetail;
  const selfMemberRank = useMemo(
    () =>
      detail ? viewerRank(owner, detail.members.find((member) => member.id === account?.id)?.roleIds, detail.roles) : 0,
    [owner, detail, account?.id],
  );
  const memberRoleAuthority = useMemo(
    () => ({ bits: permissions, rank: selfMemberRank }),
    [permissions, selfMemberRank],
  );
  const channelMemberIds = channel?.private ? detail?.channelMembers?.[channel.id] : undefined;
  const memberPresenceChannel = useMemo(
    () => (channel?.private && channelMemberIds ? { name: channel.name, memberIds: channelMemberIds } : undefined),
    [channel?.private, channel?.name, channelMemberIds],
  );
  const detailRef = useRef(detail);
  detailRef.current = detail;
  const replaceDetailRef = useRef(replaceDetail);
  replaceDetailRef.current = replaceDetail;
  const onMemberRolesStable = useCallback((memberId: string, roleIds: string[]) => {
    const current = detailRef.current;
    if (!current) return;
    replaceDetailRef.current({
      ...current,
      members: current.members.map((member) => (member.id === memberId ? { ...member, roleIds } : member)),
    });
  }, []);
  const openDirectAction = useRef(openDirect);
  openDirectAction.current = openDirect;
  const messagePerson = useCallback(async (username: string) => {
    // Creating an existing incoming DM accepts it. Opening a profile's
    // conversation should show the request, leaving acceptance explicit.
    const existing = (await listDirectConversations()).conversations.find(
      (item) => item.peer?.username.toLowerCase() === username.toLowerCase(),
    );
    const conversation = existing ?? (await createDirectConversation(username));
    setDirects((current) => [conversation, ...current.filter((item) => item.id !== conversation.id)]);
    if (latestSelected.current.dmId === conversation.id) return openDirectAction.current(conversation);
    // The profile card stays until the DM replaces the channel, so the
    // channel never shows between them.
    await new Promise<void>((done) => {
      settleDirectShown();
      directShown.current = { id: conversation.id, done };
      openDirectAction.current(conversation);
    });
  }, []);
  const blockAuthor = useCallback(
    (author: ChatAuthor) =>
      !author.admin &&
      setBlockTarget({
        id: author.id,
        username: "",
        displayName: author.name,
        avatarId: author.avatarId ?? undefined,
        avatarAsset: author.avatarAsset,
        avatarUrl: author.avatarUrl,
      }),
    [],
  );
  // Spaces a profile card can invite to: where the viewer may create invites.
  const inviteSpaces = useMemo(
    () => (account ? spaces.filter((space) => !space.demo && has(spaceBits(space, account.id), "CREATE_INVITES")) : []),
    [account, spaces],
  );
  // Don't offer the open space to someone who is already in it.
  const detailSpaceId = detail?.space.id;
  const detailMembers = detail?.members;
  const profileSpaces = useCallback(
    (personId: string) =>
      directView || !detailSpaceId || !detailMembers?.some((member) => member.id === personId)
        ? inviteSpaces
        : inviteSpaces.filter((space) => space.id !== detailSpaceId),
    [directView, detailSpaceId, detailMembers, inviteSpaces],
  );
  // Preserve array identity when DM unread/timestamp refreshes do not change
  // any peer or group member's profile fields, keeping memo(Chat) intact.
  const directMembersRef = useRef<Person[]>([]);
  const directMembers = useMemo(() => {
    const next = directs.flatMap((conversation) =>
      conversation.group ? conversation.group.members : [conversation.peer],
    );
    const prev = directMembersRef.current;
    if (
      prev.length === next.length &&
      prev.every(
        (person, index) =>
          person.id === next[index].id &&
          person.username === next[index].username &&
          person.displayName === next[index].displayName &&
          person.avatarId === next[index].avatarId &&
          person.avatarUrl === next[index].avatarUrl &&
          person.admin === next[index].admin,
      )
    ) {
      return prev;
    }
    directMembersRef.current = next;
    return next;
  }, [directs]);
  const mentionDirectory = useMemo(
    () => [
      ...(visitView?.target.reporter ? [visitView.target.reporter] : []),
      ...(directView || visitView || !detail ? [] : detail.members),
      ...(people ?? []),
      ...directMembers,
    ],
    [visitView?.target.reporter, directView, visitView, detail?.members, people, directMembers],
  );
  const railMenuTopRef = useRef(0);
  railMenuTopRef.current = railMenu?.top ?? 0;
  const placeRailSpaceMenuRef = useRef<(() => void) | undefined>(undefined);
  const attachRailSpaceMenu = useCallback((menu: HTMLDetailsElement | null) => {
    if (!menu) {
      placeRailSpaceMenuRef.current = undefined;
      return;
    }
    // Keep it on screen, including when Notifications or Mute expand.
    const place = () => {
      menu.style.top = `${Math.max(8, Math.min(railMenuTopRef.current, window.innerHeight - menu.offsetHeight - 8))}px`;
    };
    placeRailSpaceMenuRef.current = place;
    place();
    const observer = new ResizeObserver(place);
    observer.observe(menu);
    return () => {
      if (placeRailSpaceMenuRef.current === place) placeRailSpaceMenuRef.current = undefined;
      observer.disconnect();
    };
  }, []);
  useLayoutEffect(() => {
    if (railMenu) placeRailSpaceMenuRef.current?.();
  }, [railMenu?.top, railMenu?.space.id]);
  const changeChannelMembership = async (action: () => Promise<unknown>, openChannel?: string, left?: Channel) => {
    if (!detail || membershipSubmitting.current) return;
    const spaceId = detail.space.id;
    const navigationRequest = navigationRevision.current;
    membershipSubmitting.current = true;
    membershipRevision.current++;
    setMembershipPending(true);
    setMembershipError(undefined);
    try {
      await action();
      navigation.current.forget(spaceId);
      // Stop local participation after the acknowledged leave even if the
      // subsequent metadata refresh fails. Do not stop another channel's call.
      if (left && activeSpace.current === spaceId)
        replaceDetail({
          ...detail,
          channels:
            left.private && !keepsPrivateAccess
              ? detail.channels.filter((item) => item.id !== left.id)
              : detail.channels.map((item) => (item.id === left.id ? { ...item, joined: false } : item)),
        });
      const next = await getSpace(spaceId);
      if (activeSpace.current !== spaceId) return;
      replaceDetail(next);
      if (navigationRequest !== navigationRevision.current) return;
      setChannelInvitation((current) => (current === channelInvitation ? undefined : current));
      setLeavingChannel((current) => (current === leavingChannel ? undefined : current));
      if (openChannel) choose(spaceId, openChannel, true);
    } catch (reason) {
      // The membership write still completes, but its error belongs only to
      // the navigation that started it, including an away-and-back round trip.
      if (navigationRequest === navigationRevision.current) throw reason;
    } finally {
      membershipRevision.current++;
      membershipSubmitting.current = false;
      setMembershipPending(false);
    }
  };
  const forgetSpace = () => {
    const remaining = spaces.filter((space) => space.id !== detail?.space.id);
    if (detail) navigation.current.forget(detail.space.id);
    // Explicit removal must tear down the old Call immediately, even if the
    // next space is slow. It is no longer a conversation we can keep showing.
    setView(undefined);
    setSpaces(remaining);
    setDialog(undefined);
    choose(remaining[0]?.id, undefined, true, selected.dmId, selected.visit);
  };

  const incomingRequests = directs.filter((conversation) => directStatus(conversation) === "incoming");
  const requestsShown =
    requestsOpen ?? incomingRequests.some((conversation) => conversation.id === directView?.conversation.id);
  const leaveRequest = (request: DirectConversation) => {
    directCache.current.forget(request.id);
    const next = incomingRequests.find((conversation) => conversation.id !== request.id);
    if (directView?.conversation.id === request.id) {
      setDirectView(undefined);
      if (next) openDirect(next);
      else choose(detail?.space.id || undefined);
    }
    setDirects((current) => current.filter((conversation) => conversation.id !== request.id));
  };
  const archiveFeedbackThread = (report: FeedbackReport, archived: boolean) => {
    // Optimistic: the thread leaves this list at once; a failure reloads it.
    feedbackRevision.current++;
    setFeedbackLoading(false);
    setFeedbackError(undefined);
    setFeedback(
      (current) =>
        current && {
          ...current,
          reports: current.reports.filter(
            (item) => item.channel.id !== report.channel.id || item.threadRootId !== report.threadRootId,
          ),
        },
    );
    void archiveFeedback(report.channel.id, report.threadRootId, archived)
      .catch(async (reason) => {
        await refreshFeedback();
        setFeedbackError(errorMessage(reason));
      })
      // Keep the remaining rows and older pages in place after a successful write.
      .finally(() => void refreshUnread());
  };
  const feedbackPanel = feedbackTeam && feedbackOpen && (
    <Dialog
      title={feedbackArchived ? "Archived feedback" : "Feedback"}
      titleIcon={<LifeBuoy aria-hidden="true" />}
      dismissOnBackdrop
      onClose={() => setFeedbackOpen(false)}
    >
      <LazyBoundary>
        <FeedbackInbox
          alwaysOpen
          waiting={feedbackWaiting}
          reports={(feedback?.reports ?? []).map((report) => ({
            ...report,
            reporter: withLatestProfile(report.reporter, account, profiles),
          }))}
          more={!!feedback?.cursor}
          loading={feedbackLoading}
          error={feedbackError}
          current={visitView && `${visitView.target.channelId}:${visitView.target.threadRootId}`}
          archived={feedback?.archived ?? feedbackArchived}
          switching={!!feedback && feedback.archived !== feedbackArchived}
          onShowArchived={setFeedbackArchived}
          onArchive={archiveFeedbackThread}
          onOpen={openVisit}
          onMore={() => feedback?.archived === feedbackArchived && void refreshFeedback(feedback.cursor ?? undefined)}
          onRetry={() => void refreshFeedback()}
        />
      </LazyBoundary>
    </Dialog>
  );
  const sidebarActions = useRef({
    chooseSpace: (spaceId: string) => choose(spaceId),
    prefetchSpace: (spaceId: string) => prefetch(spaceId),
    openInvitation: (space: Space) => (detail ? setRailInvitation(space) : choose(space.id)),
    createSpace: () => (account ? setDialog("space") : window.location.assign("/login")),
    startDirect: () => setDialog("direct"),
    openSelfDirect: () => void openSelfDirect(),
    toggleRequests: () => setRequestsOpen(!requestsShown),
    openDirect: (conversation: DirectConversation) => openDirect(conversation),
    prefetchDirect: (conversation?: DirectConversation) => prefetchDirect(conversation),
    refreshDirects: () => void refreshDirects(),
    leaveGroup: (conversation: DirectConversation) => setLeavingGroup(conversation),
  });
  sidebarActions.current = {
    // Choosing the space already shown keeps it, with its channel, instead of
    // reopening the space, which would remount the conversation.
    chooseSpace: (spaceId: string) => {
      if (spaceId === selected.spaceId && !selected.dmId && !selected.visit) setBrowseOpen(false);
      else choose(spaceId);
    },
    prefetchSpace: (spaceId: string) => prefetch(spaceId),
    openInvitation: (space: Space) => (detail ? setRailInvitation(space) : choose(space.id)),
    createSpace: () => (account ? setDialog("space") : window.location.assign("/login")),
    startDirect: () => setDialog("direct"),
    openSelfDirect: () => void openSelfDirect(),
    toggleRequests: () => setRequestsOpen(!requestsShown),
    openDirect: (conversation: DirectConversation) => openDirect(conversation),
    prefetchDirect: (conversation?: DirectConversation) => prefetchDirect(conversation),
    refreshDirects: () => void refreshDirects(),
    leaveGroup: (conversation: DirectConversation) => setLeavingGroup(conversation),
  };
  const onChooseSpace = useCallback((spaceId: string) => sidebarActions.current.chooseSpace(spaceId), []);
  const onPrefetchSpace = useCallback((spaceId: string) => sidebarActions.current.prefetchSpace(spaceId), []);
  const onOpenInvitation = useCallback((space: Space) => sidebarActions.current.openInvitation(space), []);
  const onCreateSpace = useCallback(() => sidebarActions.current.createSpace(), []);
  const onStartDirect = useCallback(() => sidebarActions.current.startDirect(), []);
  const onOpenSelfDirect = useCallback(() => sidebarActions.current.openSelfDirect(), []);
  const onToggleRequests = useCallback(() => sidebarActions.current.toggleRequests(), []);
  const onOpenDirect = useCallback(
    (conversation: DirectConversation) => sidebarActions.current.openDirect(conversation),
    [],
  );
  const onPrefetchDirect = useCallback(
    (conversation?: DirectConversation) => sidebarActions.current.prefetchDirect(conversation),
    [],
  );
  const onRefreshDirects = useCallback(() => sidebarActions.current.refreshDirects(), []);
  const onLeaveGroup = useCallback(
    (conversation: DirectConversation) => sidebarActions.current.leaveGroup(conversation),
    [],
  );
  const [switcherOpen, setSwitcherOpen] = useState(false);
  const [searchOpen, setSearchOpen] = useState(false);
  const [shortcutHelp, setShortcutHelp] = useState(false);
  // Other spaces' channels for the quick switcher, read again each time it opens.
  const [switcherDetails, setSwitcherDetails] = useState<Record<string, SpaceDetail>>({});
  const switcherDetailsRef = useRef(switcherDetails);
  switcherDetailsRef.current = switcherDetails;
  useEffect(() => {
    if (!switcherOpen) return;
    let current = true;
    const seeded: Record<string, SpaceDetail> = {};
    const toFetch: string[] = [];
    for (const space of spaces) {
      if (space.demo || space.id === activeSpace.current) continue;
      const cached = navigation.current.peek(space.id);
      if (cached) {
        if (!switcherDetailsRef.current[space.id]) seeded[space.id] = cached.detail;
        continue;
      }
      if (!switcherDetailsRef.current[space.id]) toFetch.push(space.id);
    }
    if (Object.keys(seeded).length > 0) {
      setSwitcherDetails((details) => ({ ...seeded, ...details }));
    }
    let nextIndex = 0;
    const workerCount = Math.min(4, toFetch.length);
    for (let i = 0; i < workerCount; i++) {
      void (async () => {
        while (current && nextIndex < toFetch.length) {
          const id = toFetch[nextIndex++];
          try {
            const loaded = await getSpace(id);
            if (current) setSwitcherDetails((details) => ({ ...details, [id]: loaded }));
          } catch {
            /* Keep partial switcher results when one space fails. */
          }
        }
      })();
    }
    return () => {
      current = false;
    };
  }, [switcherOpen, spaces]);
  // Set each render once the sidebar is known; a window listener reads the latest.
  const shortcutKeys = useRef<(event: KeyboardEvent) => void>(() => undefined);
  useEffect(() => {
    const keydown = (event: KeyboardEvent) => shortcutKeys.current(event);
    window.addEventListener("keydown", keydown);
    return () => window.removeEventListener("keydown", keydown);
  }, []);

  const directNavigation = (
    <DirectNavigation
      account={account}
      directs={directs}
      activeDirectId={directView?.conversation.id}
      pendingDirect={pendingDirect}
      selfDirectPending={selfDirectPending}
      requestsShown={requestsShown}
      blockedIds={blockedIds}
      notifications={notifications}
      notificationError={notificationError}
      directError={directError}
      onStartDirect={onStartDirect}
      onOpenSelfDirect={onOpenSelfDirect}
      onToggleRequests={onToggleRequests}
      onOpenDirect={onOpenDirect}
      onPrefetchDirect={onPrefetchDirect}
      onSaveNotifications={saveNotifications}
      onDismissNotificationError={dismissNotificationError}
      onRefreshDirects={onRefreshDirects}
      onLeaveGroup={onLeaveGroup}
    />
  );
  // Opened from messages, profiles and Members too, so they must not live in
  // the sidebar: phones hide it, which left a modal no one could see or close.
  const directDialogs = (
    <>
      {dialog === "direct" && (
        <StartDirectDialog
          people={people}
          account={account}
          directs={directs}
          onClose={() => setDialog(undefined)}
          onCreated={(conversation) => {
            setDirects((current) => [conversation, ...current.filter((item) => item.id !== conversation.id)]);
            setDialog(undefined);
            openDirect(conversation);
          }}
        />
      )}
      {groupSettings?.group && account && (
        <GroupSettingsDialog
          conversation={groupSettings}
          account={account}
          people={people}
          onClose={() => setGroupSettings(undefined)}
          onChanged={(conversation) => {
            setGroupSettings(conversation);
            setDirects((current) => current.map((item) => (item.id === conversation.id ? conversation : item)));
          }}
          onLeave={() => {
            setLeavingGroup(groupSettings);
            setGroupSettings(undefined);
          }}
        />
      )}
      {leavingGroup?.group && account && (
        <LeaveGroupDialog
          conversation={leavingGroup}
          account={account}
          onClose={() => setLeavingGroup(undefined)}
          onLeft={() => {
            const left = leavingGroup;
            setLeavingGroup(undefined);
            directCache.current.forget(left.id);
            setDirects((current) => current.filter((item) => item.id !== left.id));
            if (directView?.conversation.id === left.id) {
              setDirectView(undefined);
              choose(detail?.space.id || undefined);
            }
          }}
        />
      )}
      {blockTarget && (
        <BlockDialog
          person={blockTarget}
          onClose={() => setBlockTarget(undefined)}
          onBlocked={() => {
            const request = directs.find(
              (conversation) => conversation.peer?.id === blockTarget.id && directStatus(conversation) === "incoming",
            );
            setBlockTarget(undefined);
            // The server declines their request, so it leaves the list now.
            if (request) leaveRequest(request);
          }}
        />
      )}
    </>
  );
  const invitationButtons = invitations.map((space) => (
    <button
      key={space.id}
      type="button"
      className="pending-space-invite"
      aria-label={`Invitation to ${space.name}`}
      onClick={() => choose(space.id)}
    >
      <LockKeyhole aria-hidden="true" />
      <span>{space.name}</span>
      <small>Invited</small>
    </button>
  ));

  // Closing an invitation re-reads the rail: it may have been withdrawn meanwhile.
  const refreshInvitations = () =>
    void listSpaces()
      .then((result) => {
        setSpaces(result.spaces);
        setInvitations(result.invitations ?? []);
      })
      .catch(() => undefined);
  // Joining adds the official space to the rail; someone already in a space,
  // such as one an invite brought them to, stays where they are.
  const officialDialog = officialOffer && (
    <OfficialSpaceOffer
      offer={officialOffer}
      onClose={() => setOfficialOffer(undefined)}
      onJoined={(space, channelId) => {
        setOfficialOffer(undefined);
        setSpaces((items) => [...items.filter((item) => item.id !== space.id), space]);
        if (!spaces.length) choose(space.id, channelId ?? undefined);
        else setNotice(`You joined ${space.name}. Find it in your spaces.`);
      }}
    />
  );
  const acceptedInvitation = (space: Space, replace: boolean) => {
    setInvitations((items) => items.filter((item) => item.id !== space.id));
    setSpaces((items) => [...items.filter((item) => item.id !== space.id), space]);
    navigation.current.forget(space.id);
    choose(space.id, undefined, replace, undefined, undefined, true);
  };

  const openInboxItem = async (item: InboxItem) => {
    const accountId = account?.id;
    if (item.kind === "space.invitation" && item.spaceId) {
      const result = await listSpaces();
      if (unreadAccount.current !== accountId) return;
      const invite = result.invitations?.find((space) => space.id === item.spaceId);
      if (!invite) throw new Error("This invitation is no longer available.");
      setInvitations(result.invitations ?? []);
      if (detail) setRailInvitation(invite);
      else choose(invite.id);
    } else if (item.kind === "channel.invitation" && item.spaceId && item.channelId) {
      const next = await getSpace(item.spaceId);
      if (unreadAccount.current !== accountId) return;
      const invite = next.channelInvitations?.find((entry) => entry.channel.id === item.channelId);
      if (!invite) throw new Error("This invitation is no longer available.");
      if (detail?.space.id === item.spaceId) setChannelInvitation(invite);
      else {
        notificationInvite.current = item.channelId;
        navigation.current.forget(item.spaceId);
        choose(item.spaceId);
      }
    } else {
      if (item.conversationId) {
        // A conversation already listed opens at once; only an unknown one waits for the list.
        if (!directs.some((row) => row.id === item.conversationId)) {
          const result = await listDirectConversations();
          if (unreadAccount.current !== accountId) return;
          if (!result.conversations.some((row) => row.id === item.conversationId))
            throw new Error("This conversation is no longer available.");
          setDirects(result.conversations);
        }
        choose(detail?.space.id || undefined, undefined, false, item.conversationId);
      } else if (item.spaceId && item.channelId) choose(item.spaceId, item.channelId);
      const channelId = item.conversationId ?? item.channelId;
      if (item.messageId && channelId) {
        const target = { id: item.messageId, channelId, threadRootId: item.threadRootId ?? undefined };
        inboxFocus.current = target;
        setFocusMessage(target);
      }
      setNavigationOpen(false);
    }
    setInboxOpen(false);
  };
  const inboxEntry = account && !embedded && (
    <button className="notifications-entry" type="button" aria-haspopup="dialog" onClick={() => setInboxOpen(true)}>
      <Bell aria-hidden="true" />
      Notifications
      {badgeCount > 0 && (
        <small aria-label={`${badgeCount} unread notifications`}>{badgeCount > 99 ? "99+" : badgeCount}</small>
      )}
    </button>
  );
  const lazyDialogError = (onClose: () => void) => (
    <Dialog title="Couldn’t load" dismissOnBackdrop onClose={onClose}>
      <div className="delete-confirmation">
        <p>This view could not be loaded because Caper was updated or you are offline.</p>
        <div className="space-dialog-actions">
          <button type="button" className="secondary" data-initial-focus onClick={onClose}>
            Close
          </button>
          <button type="button" onClick={() => window.location.reload()}>
            Reload
          </button>
        </div>
      </div>
    </Dialog>
  );
  const inboxPanel = inboxOpen && account && (
    <LazyBoundary resetKey={account.id} errorFallback={lazyDialogError(() => setInboxOpen(false))}>
      <NotificationsInbox
        key={account.id}
        accountId={account.id}
        preloaded={inboxAheadRef.current?.accountId === account.id ? inboxAheadRef.current : undefined}
        refreshSignal={inboxRefresh}
        onClose={() => setInboxOpen(false)}
        onOpen={openInboxItem}
        onCount={setBadgeCount}
      />
    </LazyBoundary>
  );

  // Every hook runs before the early returns below, or the hook count changes once loading ends.
  const hasAccount = !!account;
  const railFooter = useMemo(
    () =>
      hasAccount && !embedded ? (
        <>
          <button
            className="space-rail-utility"
            type="button"
            title={
              doNotDisturb.on
                ? `Notifications · Do Not Disturb (${doNotDisturb.until})`
                : badgeCount > 0
                  ? `Notifications (${badgeCount} unread)`
                  : "Notifications"
            }
            aria-label={badgeCount > 0 ? `Notifications, ${badgeCount} unread` : "Notifications"}
            aria-haspopup="dialog"
            data-dnd={doNotDisturb.on ? "" : undefined}
            onClick={() => setInboxOpen(true)}
          >
            {doNotDisturb.on ? <BellOff aria-hidden="true" /> : <Bell aria-hidden="true" />}
            {badgeCount > 0 && (
              <span className="space-rail-badge" data-muted={doNotDisturb.on ? "" : undefined} aria-hidden="true">
                {badgeCount > 99 ? "99+" : badgeCount}
              </span>
            )}
          </button>
          {feedbackTeam && (
            <button
              className="space-rail-utility"
              type="button"
              title={feedbackWaiting > 0 ? `Feedback (${feedbackWaiting} waiting)` : "Feedback"}
              aria-label={
                feedbackWaiting > 0
                  ? `Feedback, ${feedbackWaiting} ${feedbackWaiting === 1 ? "conversation" : "conversations"} waiting for a reply`
                  : "Feedback"
              }
              aria-haspopup="dialog"
              onClick={() => {
                setFeedbackOpen(true);
                void refreshFeedback();
              }}
            >
              <LifeBuoy aria-hidden="true" />
              {feedbackWaiting > 0 && (
                <span className="space-rail-badge" data-muted="" aria-hidden="true">
                  {feedbackWaiting > 99 ? "99+" : feedbackWaiting}
                </span>
              )}
            </button>
          )}
        </>
      ) : (
        false
      ),
    [
      hasAccount,
      embedded,
      doNotDisturb.on,
      doNotDisturb.until,
      badgeCount,
      feedbackTeam,
      feedbackWaiting,
      refreshFeedback,
    ],
  );

  // Stable handlers and memoized values passed into Call -> memo(Chat) so sidebar/unread/voice renders stay isolated.
  const chatBridgeRef = useRef({
    readDirect,
    readSpaceChannel,
    markDirectUnread,
    markChannelUnread,
    openForward: async (_message: GeneralChatHistory["messages"][number]): Promise<boolean> => false,
    historyChange: (_history: GeneralChatHistory) => undefined as void,
    openGroupSettings: () => undefined as void,
    onVisitSent: () => undefined as void,
    openInvitePeople: () => undefined as void,
    openChannel: (_spaceId?: string, _channelId?: string) => undefined as void,
    joinPreviewChannel: (_spaceId: string, _channelId: string) => undefined as void,
  });
  chatBridgeRef.current.readDirect = readDirect;
  chatBridgeRef.current.readSpaceChannel = readSpaceChannel;
  chatBridgeRef.current.markDirectUnread = markDirectUnread;
  chatBridgeRef.current.markChannelUnread = markChannelUnread;
  chatBridgeRef.current.openForward = async (message) => {
    const revision = navigationRevision.current;
    const { source } = await forwardedConversation(message, AbortSignal.timeout(10_000));
    if (revision !== navigationRevision.current) return true;
    if (!source) return false;
    if (source.spaceId) choose(source.spaceId, source.message.channelId);
    else choose(view?.detail.space.id || undefined, undefined, false, source.message.channelId);
    setFocusMessage(source.message);
    setNavigationOpen(false);
    return true;
  };
  chatBridgeRef.current.historyChange = (history) => {
    navigation.current.rememberHistory(history);
    directCache.current.rememberHistory(history);
    const shown = startupState.current;
    if (shown.view?.channelId === history.channel.id) persistStartup({ ...shown.view, history });
  };
  chatBridgeRef.current.openGroupSettings = () => {
    if (currentGroup) setGroupSettings(currentGroup);
  };
  chatBridgeRef.current.onVisitSent = () => {
    void refreshFeedback();
    void refreshUnread();
  };
  chatBridgeRef.current.openInvitePeople = () => {
    setInviteChannelId(channel?.id);
    setDialog("invite-people");
  };
  chatBridgeRef.current.openChannel = (spaceId, channelId) => {
    // A DM call's card opens its conversation.
    const conversation = directs.find((item) => item.id === channelId);
    if (conversation) openDirect(conversation);
    else choose(spaceId ?? detail?.space.id, channelId);
  };
  chatBridgeRef.current.joinPreviewChannel = (spaceId, channelId) => {
    void changeChannelMembership(() => joinChannel(spaceId, channelId)).catch((reason) =>
      setMembershipError(errorMessage(reason)),
    );
  };
  const openInvitePeopleStable = useCallback(() => chatBridgeRef.current.openInvitePeople(), []);
  const openChannelStable = useCallback(
    (spaceId?: string, channelId?: string) => chatBridgeRef.current.openChannel(spaceId, channelId),
    [],
  );
  const readDirectStable = useCallback((seq: string) => chatBridgeRef.current.readDirect(seq), []);
  const readSpaceChannelStable = useCallback((seq: string) => chatBridgeRef.current.readSpaceChannel(seq), []);
  const markDirectUnreadStable = useCallback((seq: string) => chatBridgeRef.current.markDirectUnread(seq), []);
  const markChannelUnreadStable = useCallback((seq: string) => chatBridgeRef.current.markChannelUnread(seq), []);
  const openForwardStable = useCallback(
    (message: GeneralChatHistory["messages"][number]) => chatBridgeRef.current.openForward(message),
    [],
  );
  const historyChangeStable = useCallback(
    (history: GeneralChatHistory) => chatBridgeRef.current.historyChange(history),
    [],
  );
  const openSearchStable = useCallback(() => setSearchOpen(true), []);
  const prefetchSearchStable = useCallback(() => {
    void loadSearchDialog().catch(() => undefined);
  }, []);
  useEffect(() => {
    if (!account) return;
    const timer = window.setTimeout(() => {
      void loadSearchDialog().catch(() => undefined);
    }, 1200);
    return () => window.clearTimeout(timer);
  }, [account]);
  const openGroupSettingsStable = useCallback(() => chatBridgeRef.current.openGroupSettings(), []);
  const toggleNavigationStable = useCallback(() => setNavigationOpen((open) => !open), []);
  const onVisitSentStable = useCallback(() => chatBridgeRef.current.onVisitSent(), []);
  const directReadSeq = directView && !visitView ? directView.conversation.readSeq : undefined;
  const directLastSeq = directView && !visitView ? directView.conversation.lastSeq : undefined;
  const initialDirectUnread = useMemo(
    () =>
      directReadSeq !== undefined && directLastSeq !== undefined
        ? { readSeq: directReadSeq, lastSeq: directLastSeq }
        : undefined,
    [directReadSeq, directLastSeq],
  );
  const chatMentionMembers = useMemo(() => {
    if (visitView) return visitView.target.reporter ? [visitView.target.reporter] : [];
    if (directView) {
      if (currentGroup) return currentGroup.group.members.filter((member) => member.id !== account?.id);
      if (people) return people;
      return currentPair ? [currentPair.peer] : [];
    }
    return view?.detail ? detail?.members : undefined;
  }, [visitView, directView, currentGroup, account?.id, people, currentPair, view?.detail, detail?.members]);

  const callSpaceProp = useMemo(
    () => (detail ? { id: detail.space.id, name: detail.space.name, demo: detail.space.demo } : undefined),
    [detail?.space.id, detail?.space.name, detail?.space.demo],
  );
  const callVoiceChannelsProp = useMemo(
    () =>
      detail
        ? joinedChannels.map((item) => {
            const access = channelAccess(channelBits(item, detail.space, account?.id));
            return {
              id: item.id,
              name: item.name,
              private: item.private,
              connect: access.connect,
              speak: access.speak,
              stream: access.stream,
            };
          })
        : [],
    [detail, joinedChannels, account?.id],
  );
  const channelPermBits =
    !visitView && !directView && channel && detail ? channelBits(channel, detail.space, account?.id) : undefined;
  const currentDirectStatus = currentDirect ? directStatus(currentDirect) : undefined;
  const currentDirectSelf = currentDirect ? isSelfDirect(currentDirect, account?.id) : false;
  const callChannelProp = useMemo(() => {
    if (visitView) {
      return {
        id: visitView.target.channelId,
        name: visitHistory?.channel.name ?? "",
        spaceName: visitHistory?.space.name ?? "",
        direct: !!visitHistory?.channel.direct,
        joined: true,
        visitor: true,
      };
    }
    if (!channel || !detail) return undefined;
    return {
      id: channel.id,
      name: channel.name,
      spaceName: detail.space.name,
      spaceId: detail.space.id,
      demo: detail.space.demo,
      direct: !!directView,
      directPeerId: currentPair?.peer.id,
      directPeer: currentPair?.peer,
      directGroup: currentGroup?.group,
      team: currentPair?.peer.team,
      callable:
        !!currentDirect &&
        currentDirectStatus === "accepted" &&
        !directBlocked &&
        !currentPair?.peer.team &&
        !currentDirectSelf,
      // An open request or a blocked DM replaces the composer.
      joined: currentDirect ? !directLocked : channel.joined,
      access: channelPermBits !== undefined ? channelAccess(channelPermBits) : undefined,
    };
  }, [
    visitView,
    visitHistory?.channel.name,
    visitHistory?.space.name,
    visitHistory?.channel.direct,
    channel?.id,
    channel?.name,
    channel?.joined,
    detail?.space.name,
    detail?.space.id,
    detail?.space.demo,
    directView,
    currentPair?.peer,
    currentGroup?.group,
    currentDirect,
    currentDirectStatus,
    directBlocked,
    currentDirectSelf,
    directLocked,
    channelPermBits,
  ]);
  const callChannelActions = useMemo(() => {
    if (visitView) return undefined;
    if (currentDirect) return directActions;
    if (channel?.joined === false && detail) {
      const spaceId = detail.space.id;
      const channelId = channel.id;
      return (
        <div className="channel-preview">
          <div>
            <strong>Preview</strong>
            <span>
              Join <strong>#{channel.name}</strong> to send messages and join voice.
            </span>
          </div>
          <button
            type="button"
            className="primary"
            disabled={membershipPending}
            onClick={() => chatBridgeRef.current.joinPreviewChannel(spaceId, channelId)}
          >
            {membershipPending ? "Joining…" : "Join channel"}
          </button>
          {membershipError && <p role="alert">{membershipError}</p>}
        </div>
      );
    }
    return undefined;
  }, [
    visitView,
    currentDirect,
    directActions,
    channel?.joined,
    channel?.id,
    channel?.name,
    detail?.space.id,
    membershipPending,
    membershipError,
  ]);
  const callComposerBanner = useMemo(
    () =>
      visitView ? undefined : currentDirect && currentDirectStatus === "outgoing" && !directLocked ? (
        <p className="direct-waiting" role="status">
          Waiting for @{currentPair?.peer.username} to accept. They’ll see your messages when they do.
        </p>
      ) : undefined,
    [visitView, currentDirect, currentDirectStatus, directLocked, currentPair?.peer.username],
  );

  shortcutKeys.current = () => undefined;
  if (loading) return <SpacesLoading />;
  if (invitation)
    return (
      <>
        <main className="call-page">
          <header className="call-header">
            <Wordmark />
          </header>
          <section className="call-room spaces-room invitation-shell" aria-hidden="true" inert>
            <div className="space-rail" />
            <ChannelSidebar>
              <div className="sidebar-channels" />
            </ChannelSidebar>
            <div className="stage" />
          </section>
        </main>
        <InvitationDialog
          key={invitation.id}
          space={invitation}
          onClose={() => {
            choose(spaces[0]?.id, undefined, true);
            refreshInvitations();
          }}
          onAccepted={(space) => acceptedInvitation(space, true)}
          onDeclined={() => {
            setInvitations((items) => items.filter((item) => item.id !== invitation.id));
            choose(spaces[0]?.id, undefined, true);
          }}
        />
      </>
    );
  if (error && !spaces.length)
    return (
      <StatusPage className="spaces-state" title="Couldn’t load your spaces">
        <p role="alert">{error}</p>
        <div className="status-page-actions">
          <button type="button" className="primary" onClick={() => window.location.reload()}>
            Try again
          </button>
        </div>
      </StatusPage>
    );
  if (!spaces.length && !selected.dmId && !selected.visit)
    return (
      <main className="spaces-empty">
        <section>
          <Wordmark />
          {inboxEntry}
          {inboxPanel}
          {notice && <p role="status">{notice}</p>}
          {invitations.length > 0 && (
            <div className="pending-space-invites">
              <h2>Pending invitations</h2>
              {invitationButtons}
            </div>
          )}
          <SquishyCaper size={124} showCaption={false} reportClient="web" className="spaces-empty-squishy" />
          <h1>Name your space</h1>
          <p>Pick a name for your space. You can always change it later.</p>
          <CreateSpaceForm
            disabled={!canCreateSpace}
            onCreated={(space) => {
              setSpaces([space]);
              choose(space.id);
            }}
            onJoined={(space, channelId) => {
              setInvitations((items) => items.filter((item) => item.id !== space.id));
              setSpaces((items) => [...items.filter((item) => item.id !== space.id), space]);
              navigation.current.forget(space.id);
              choose(space.id, channelId ?? undefined, false, undefined, undefined, true);
            }}
          />
          {!canCreateSpace && <small>You have reached your space limit.</small>}
          {officialOffer && (
            <OfficialSpaceOffer
              inline
              offer={officialOffer}
              onClose={() => setOfficialOffer(undefined)}
              onJoined={(space, channelId) => {
                setOfficialOffer(undefined);
                setSpaces((items) => [...items.filter((item) => item.id !== space.id), space]);
                choose(space.id, channelId ?? undefined);
              }}
            />
          )}
          <FirstSpaceLogout onOpenDirects={() => void openSelfDirect()} openingDirects={selfDirectPending} />
        </section>
      </main>
    );
  if (!detail && !error) return <SpacesLoading />;
  if (!detail)
    return (
      <StatusPage className="spaces-state" title="Couldn’t load this space">
        <p role="alert">{error}</p>
        <div className="status-page-actions">
          <button type="button" className="primary" onClick={() => setSelected({ ...selected })}>
            Try again
          </button>
        </div>
      </StatusPage>
    );

  const collapsedCategorySet = new Set(collapsedCategories);
  const unreadSpaceIds = new Set(unreadSpaces.map((space) => space.id));
  const spaceNotifications = overrideFor(notifications, { spaceId: detail.space.id });
  const spaceMuted = isMuted(spaceNotifications?.mutedUntil);
  const directListed = (conversation: DirectConversation) =>
    !isMuted(overrideFor(notifications, { conversationId: conversation.id })?.mutedUntil) &&
    !(conversation.peer && blockedIds.has(conversation.peer.id)) &&
    directUnread(conversation);
  shortcutKeys.current = (event) => {
    if (event.defaultPrevented || event.isComposing || event.repeat) return;
    const key = event.key.toLowerCase();
    const modal = !!document.querySelector("dialog[open], [aria-modal='true']");
    if (primaryModifier(event) && !event.altKey && !event.shiftKey && key === "k") {
      event.preventDefault();
      if (switcherOpen || !modal) setSwitcherOpen((open) => !open);
      setSearchOpen(false);
      setShortcutHelp(false);
      return;
    }
    if (primaryModifier(event) && !event.altKey && key === "f") {
      event.preventDefault();
      if (searchOpen || !modal) setSearchOpen((open) => !open);
      setSwitcherOpen(false);
      setShortcutHelp(false);
      return;
    }
    if (primaryModifier(event) && !event.altKey && (key === "/" || event.code === "Slash")) {
      event.preventDefault();
      if (shortcutHelp || !modal) setShortcutHelp((open) => !open);
      setSwitcherOpen(false);
      setSearchOpen(false);
      return;
    }
    if (modal) return;
    if (event.altKey && !event.ctrlKey && !event.metaKey && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
      // The sidebar's conversations in its order: this space's channels, then your
      // notes and DMs (requests stay behind their toggle). Built lazily on shortcut press.
      const sidebarOrder = [
        ...joinedChannels.map((item) => ({
          id: item.id,
          unread: unreadChannelIds.has(item.id),
          open: () => choose(detail.space.id, item.id),
        })),
        ...[...(selfDirect ? [selfDirect] : []), ...directs.filter((item) => item !== selfDirect)]
          .filter((item) => directStatus(item) !== "incoming")
          .map((item) => ({ id: item.id, unread: directListed(item), open: () => openDirect(item) })),
      ];
      const currentId = directView?.conversation.id ?? (visitView ? undefined : channel?.id);
      const index = sidebarOrder.findIndex((item) => item.id === currentId);
      const next = adjacentConversation(
        sidebarOrder.map((item) => item.unread),
        index < 0 ? null : index,
        event.key === "ArrowDown",
        event.shiftKey,
      );
      event.preventDefault();
      if (next !== null) sidebarOrder[next].open();
      return;
    }
    // Escape marks the open conversation read up to its latest message, even
    // scrolled back in history. Menus, dialogs and suggestions take it first.
    if (
      event.key === "Escape" &&
      !event.defaultPrevented &&
      !event.isComposing &&
      !event.altKey &&
      !event.ctrlKey &&
      !event.metaKey &&
      !event.shiftKey
    ) {
      if (
        document.querySelector(
          ".chat-reaction-picker, .chat-message-actions, .chat-reactors, .chat-mention-card, .chat-forward-dialog, dialog[open], details[open], [popover]:popover-open, [role='listbox']",
        )
      )
        return;
      if (currentDirect) {
        if (BigInt(currentDirect.lastSeq) > BigInt(currentDirect.readSeq)) readDirect(currentDirect.lastSeq);
      } else if (channel && !visitView) {
        const entry = unreadSpaces
          .find((space) => space.id === detail.space.id)
          ?.channels.find((item) => item.id === channel.id);
        if (entry) readSpaceChannel(entry.lastSeq);
      }
    }
  };
  const switcherItems: SwitcherItem[] = [];
  if (switcherOpen) {
    const seen = new Set<string>();
    const spaceChannels = (spaceDetail: SpaceDetail) => {
      for (const item of spaceDetail.channels) {
        if (item.joined === false || seen.has(item.id)) continue;
        seen.add(item.id);
        switcherItems.push({
          key: `channel:${item.id}`,
          name: item.name,
          detail: spaceDetail.space.name,
          unread: unreadChannelIds.has(item.id),
          icon: item.private ? <LockKeyhole aria-hidden="true" /> : <Hash aria-hidden="true" />,
          open: () => choose(spaceDetail.space.id, item.id),
        });
      }
    };
    if (detail.space.id) spaceChannels(detail);
    for (const space of spaces) if (switcherDetails[space.id]) spaceChannels(switcherDetails[space.id]);
    const directPeers = new Set<string>();
    for (const conversation of directs) {
      if (conversation.group) {
        switcherItems.push({
          key: `dm:${conversation.id}`,
          name: conversation.group.title,
          alternates: conversation.group.members.map((member) => member.username),
          detail: "Group",
          unread: directListed(conversation),
          icon: <GroupAvatar members={conversation.group.members} accountId={account?.id} />,
          open: () => openDirect(conversation),
        });
        continue;
      }
      directPeers.add(conversation.peer.id);
      const self = conversation.peer.id === account?.id;
      switcherItems.push({
        key: `dm:${conversation.id}`,
        name: self ? `${conversation.peer.displayName} (you)` : conversation.peer.displayName,
        alternates: [conversation.peer.username],
        detail: `@${conversation.peer.username}`,
        unread: directStatus(conversation) === "incoming" || directListed(conversation),
        icon: <Avatar person={conversation.peer} name={conversation.peer.displayName} />,
        open: () => openDirect(conversation),
      });
    }
    for (const space of spaces) {
      if (space.demo) continue;
      switcherItems.push({
        key: `space:${space.id}`,
        name: space.name,
        detail: "Space",
        unread: unreadSpaceIds.has(space.id),
        icon: (
          <span className="quick-switcher-space">
            <SpaceIcon space={space} />
          </span>
        ),
        open: () => choose(space.id),
      });
    }
    // People you share a space with but have no DM with yet: opening one starts it.
    for (const person of people ?? []) {
      if (person.id === account?.id || directPeers.has(person.id) || blockedIds.has(person.id)) continue;
      switcherItems.push({
        key: `person:${person.id}`,
        name: person.displayName,
        alternates: [person.username],
        detail: `@${person.username}`,
        unread: false,
        icon: <Avatar person={person} name={person.displayName} />,
        open: () => void messagePerson(person.username).catch((reason) => setDirectError(errorMessage(reason))),
      });
    }
  }
  const channelDialogs = (
    <>
      {browseOpen && (
        <BrowseChannelsDialog
          detail={detail}
          unread={(channelId) => unreadChannelIds.has(channelId)}
          onClose={() => setBrowseOpen(false)}
          onPreview={(item) => choose(detail.space.id, item.id)}
          onManage={
            channelSettings
              ? (item) => {
                  setBrowseOpen(false);
                  setManageChannel(item);
                }
              : undefined
          }
        />
      )}
      {channelInvitation && (
        <ChannelInvitationDialog
          key={channelInvitation.channel.id}
          invitation={channelInvitation}
          onClose={() => setChannelInvitation(undefined)}
          onRespond={(accept) =>
            changeChannelMembership(
              () =>
                accept
                  ? acceptChannelInvitation(detail.space.id, channelInvitation.channel.id)
                  : declineChannelInvitation(detail.space.id, channelInvitation.channel.id),
              accept ? channelInvitation.channel.id : undefined,
            )
          }
        />
      )}
      {leavingChannel && (
        <LeaveChannelDialog
          key={leavingChannel.id}
          channel={leavingChannel}
          owner={keepsPrivateAccess}
          onClose={() => setLeavingChannel(undefined)}
          onLeave={() =>
            changeChannelMembership(() => leaveChannel(detail.space.id, leavingChannel.id), undefined, leavingChannel)
          }
        />
      )}
    </>
  );

  runSpaceAction.current = (action) => {
    if (action === "browse") setBrowseOpen(true);
    else if (action === "invite") {
      setInviteChannelId(undefined);
      setDialog("invite-people");
    } else setDialog(action === "settings" ? "manage-space" : "leave-space");
  };
  /** The space menu's items: Browse, Invite, notifications, then Space settings and Leave (the owner can't leave). */
  const spaceActions = (space: Space, run: (action: SpaceAction) => void) => {
    const isOwner = !!account && space.ownerId === account.id;
    const bits = spaceBits(space, account?.id);
    const override = overrideFor(notifications, { spaceId: space.id });
    const hasUnread = unreadSpaces.some((entry) => entry.id === space.id && entry.channels.length > 0);
    return (
      <div className="space-actions">
        {hasUnread && (
          <button
            type="button"
            onClick={() => {
              setRailMenu(undefined);
              if (spaceMenu.current?.open) closeMenu(spaceMenu.current);
              const accountId = account?.id;
              if (!accountId) return;
              void readSpace(space.id)
                .then(({ channels }) => {
                  if (unreadAccount.current !== accountId) return;
                  for (const ch of channels) {
                    const prev = channelReads.current.get(ch.id) ?? "0";
                    channelReads.current.set(ch.id, BigInt(prev) > BigInt(ch.seq) ? prev : ch.seq);
                  }
                  setUnreadSpaces((current) => current.filter((entry) => entry.id !== space.id));
                  unreadChanged();
                })
                .catch(() => setNotice("Couldn’t mark the space as read. Try again."));
            }}
          >
            <Check aria-hidden="true" />
            Mark as read
          </button>
        )}
        <button type="button" onClick={() => run("browse")}>
          <Search aria-hidden="true" />
          Browse channels
        </button>
        {has(bits, "CREATE_INVITES") && (
          <button type="button" onClick={() => run("invite")}>
            <UserPlus aria-hidden="true" />
            Invite people…
          </button>
        )}
        {space.iconAsset && pictureUrl(space.iconUrl) && (
          <button
            type="button"
            onClick={() => {
              // Copying needs no space change, so it closes whichever menu is open itself.
              setRailMenu(undefined);
              if (spaceMenu.current?.open) closeMenu(spaceMenu.current);
              navigator.clipboard.writeText(space.iconUrl!).then(
                () => setNotice("Space icon link copied."),
                () => setNotice("Couldn’t copy the space icon link. Check clipboard permissions."),
              );
            }}
          >
            <Link aria-hidden="true" />
            Copy space icon link
          </button>
        )}
        <LevelNotificationItems
          noun="space"
          loaded={notifications.loaded}
          voiceStarted={override?.voiceStarted ?? null}
          inheritedVoiceStarted={notifications.voiceStarted}
          level={override?.level ?? null}
          inherited={inheritedLevel(notifications, { spaceId: space.id })}
          mutedUntil={override?.mutedUntil ?? null}
          onChange={(change) =>
            saveNotifications(`space:${space.id}`, () => changeSpaceNotifications(space.id, change))
          }
        />
        {/* Stays open, like a checkbox, so the list can be watched changing. */}
        <button
          type="button"
          className="menu-toggle"
          aria-pressed={!!override?.hideMutedChannels}
          disabled={!notifications.loaded}
          onClick={() =>
            saveNotifications(`space:${space.id}`, () =>
              changeSpaceNotifications(space.id, { hideMutedChannels: override?.hideMutedChannels ? null : true }),
            )
          }
        >
          <EyeOff aria-hidden="true" />
          <span className="notification-item">Hide muted channels</span>
          <span className="menu-checkbox" aria-hidden="true">
            <Check />
          </span>
        </button>
        {canOpenSpaceSettings(bits) && (
          <button type="button" onClick={() => run("settings")}>
            <Settings aria-hidden="true" />
            Space settings
          </button>
        )}
        {!isOwner && (
          <button type="button" className="leave-space" onClick={() => run("leave")}>
            <LogOut aria-hidden="true" />
            Leave space
          </button>
        )}
      </div>
    );
  };
  // Press and hold (or right-click) a rail tile: the same menu, out from the rail.
  const onSpaceMenu = account ? openSpaceMenu : undefined;
  const railSpaceMenu = railMenu && (
    <details
      key={railMenu.space.id}
      open
      className="space-menu rail-space-menu"
      style={{ top: railMenu.top, left: railMenu.left }}
      ref={attachRailSpaceMenu}
      onToggle={(event) => {
        if (!event.currentTarget.open) setRailMenu(undefined);
      }}
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.preventDefault();
          setRailMenu(undefined);
        }
      }}
    >
      <summary hidden aria-label={`${railMenu.space.name} actions`} />
      {spaceActions(railMenu.space, (action) => {
        setRailMenu(undefined);
        if (detail.space.id === railMenu.space.id) runSpaceAction.current(action);
        else {
          choose(railMenu.space.id);
          setRailAction({ spaceId: railMenu.space.id, action });
        }
      })}
    </details>
  );

  const railSpaceId =
    selected.spaceId && spaces.some((space) => space.id === selected.spaceId) ? selected.spaceId : detail.space.id;
  const activeRowKey = directView
    ? `dm:${directView.conversation.id}`
    : channel
      ? `ch:${detail.space.id}:${channel.id}`
      : "";

  const rail = (connectedSpaceId: string | undefined) => (
    <SpaceRail
      spaces={spaces}
      invitations={invitations}
      unreadSpaces={unreadSpaces}
      notifications={notifications}
      voiceActivity={voiceActivity}
      connectedSpaceId={connectedSpaceId}
      activeSpaceId={directView ? "" : railSpaceId}
      activeRowKey={activeRowKey}
      inDirect={!!directView}
      navigationOpen={navigationOpen}
      busySpaceId={pending ? selected.spaceId : undefined}
      signedIn={!!account}
      canCreateSpace={canCreateSpace}
      limits={limits}
      onChoose={onChooseSpace}
      onPrefetch={onPrefetchSpace}
      onOpenInvitation={onOpenInvitation}
      onCreateSpace={onCreateSpace}
      onSpaceMenu={onSpaceMenu}
      onReorder={account ? reorderSpaces : undefined}
      onDragStart={closeRailMenu}
      footer={railFooter}
    />
  );
  // Outside the rail: phones hide the rail, and its tile styles must not apply.
  const accessNotice = notice && (
    <p className="space-access-notice" role="status">
      {notice}
      <button type="button" aria-label="Dismiss notice" title="Dismiss" onClick={() => setNotice(undefined)}>
        <X aria-hidden="true" />
      </button>
    </p>
  );
  const channelNavigation = (voiceFor: (channelId: string) => VoiceSlot | null, liveNow: ReactNode) => {
    // "Hide muted channels" leaves out muted rows, except the open channel and your call's.
    const listed = (item: Channel) =>
      item.id === channel?.id ||
      !hidesMutedChannel(notifications, detail.space.id, item.id) ||
      voiceFor(item.id)?.card === "call";
    const visibleUncategorized = uncategorized.filter(listed);
    const visibleByCategory = (detail.categories ?? []).map((category) => {
      const categoryChannels = channelsByCategory.get(category.id);
      return { category, items: categoryChannels ? categoryChannels.filter(listed) : [] };
    });
    const visibleChannelCount =
      visibleUncategorized.length + visibleByCategory.reduce((total, entry) => total + entry.items.length, 0);
    const channelRow = (item: Channel) => {
      const voice = voiceFor(item.id);
      const itemNotifications = overrideFor(notifications, { spaceId: detail.space.id, channelId: item.id });
      const itemMuted = isMuted(itemNotifications?.mutedUntil);
      const line = (
        <div className="channel-line">
          <button
            className="channel-select"
            type="button"
            aria-current={item.id === channel?.id ? "page" : undefined}
            aria-busy={pending && detail.space.id === selected.spaceId && item.id === selected.channelId}
            onMouseEnter={() => prefetch(detail.space.id, item.id)}
            onFocus={() => prefetch(detail.space.id, item.id)}
            onClick={() => choose(detail.space.id, item.id)}
          >
            {item.private ? <LockKeyhole aria-hidden="true" /> : <Hash aria-hidden="true" />}
            <span>{item.name}</span>
            {item.private && <span className="sr-only">, private</span>}
            {unreadChannelIds.has(item.id) && (
              <>
                <i className="channel-unread" aria-hidden="true" />
                <span className="sr-only">, unread activity</span>
              </>
            )}
            {itemMuted && (
              <>
                <BellOff className="muted-icon" aria-hidden="true" />
                <span className="sr-only">, muted</span>
              </>
            )}
            {voice?.live}
          </button>
          {voice?.join}
          {!detail.space.demo && (
            <LazyChannelMenu
              className="channel-menu"
              summaryLabel={`Manage ${item.name}`}
              summaryTitle={`Manage ${item.name}`}
            >
              {() => (
                <>
                  {has(permissions, "CREATE_INVITES") && !item.private && (
                    <button
                      type="button"
                      onClick={(event) => {
                        closeMenu(event.currentTarget.closest("details")!);
                        setInviteChannelId(item.id);
                        setDialog("invite-people");
                      }}
                    >
                      <UserPlus aria-hidden="true" />
                      Invite people…
                    </button>
                  )}
                  <LevelNotificationItems
                    noun="channel"
                    loaded={notifications.loaded}
                    level={itemNotifications?.level ?? null}
                    inherited={inheritedLevel(notifications, { spaceId: detail.space.id, channelId: item.id })}
                    mutedUntil={itemNotifications?.mutedUntil ?? null}
                    mutedWithSpace={spaceMuted}
                    onChange={(change) => {
                      const spaceId = detail.space.id;
                      saveNotifications(`channel:${item.id}`, () =>
                        changeChannelNotifications(spaceId, item.id, change),
                      );
                    }}
                  />
                  {channelSettings && (
                    <button
                      type="button"
                      onClick={(event) => {
                        const menu = event.currentTarget.closest("details")!;
                        menu.open = false;
                        menu.querySelector("summary")?.focus();
                        setManageChannel(item);
                      }}
                    >
                      <Settings aria-hidden="true" />
                      Channel settings
                    </button>
                  )}
                  <button
                    type="button"
                    disabled={membershipPending}
                    onClick={(event) => {
                      const menu = event.currentTarget.closest("details")!;
                      menu.open = false;
                      menu.querySelector("summary")?.focus();
                      setLeavingChannel(item);
                    }}
                  >
                    <LogOut aria-hidden="true" />
                    Leave channel
                  </button>
                </>
              )}
            </LazyChannelMenu>
          )}
        </div>
      );
      return (
        <li
          key={item.id}
          data-voice={voice ? "" : undefined}
          data-live={voice?.card ? "" : undefined}
          data-open={item.id === channel?.id ? "" : undefined}
          data-muted={itemMuted || spaceMuted ? "" : undefined}
        >
          {/* A live channel's row grows into its card: your call, or a room to join. */}
          {voice ? voice.frame(line) : line}
          {notificationAlert(`channel:${item.id}`)}
        </li>
      );
    };
    return (
      <nav
        ref={channelNavigationRef}
        className="channel-navigation"
        data-demo={detail.space.demo ? "" : undefined}
        aria-label={`${detail.space.name} channels`}
      >
        {(!detail.space.demo || navigationOpen) && (
          <header>
            {!detail.space.id && <h1 className="demo-space-title">Conversations</h1>}
            {!!detail.space.id && !detail.space.demo && (
              <details
                ref={spaceMenu}
                className="space-menu"
                onKeyDown={(event) => {
                  if (event.key === "Escape" && event.currentTarget.open) {
                    // Handled here, so an open thread does not also close.
                    event.preventDefault();
                    event.currentTarget.open = false;
                    event.currentTarget.querySelector("summary")?.focus();
                  }
                }}
                onBlur={leaveMenu}
              >
                <summary aria-label={`${detail.space.name} actions${spaceMuted ? ", muted" : ""}`}>
                  <h1 title={detail.space.name}>{detail.space.name}</h1>
                  {detail.space.official && <OfficialBadge compact />}
                  {spaceMuted && (
                    <span className="space-muted" title="Muted">
                      <BellOff aria-hidden="true" />
                    </span>
                  )}
                  <ChevronDown aria-hidden="true" />
                </summary>
                {spaceActions(detail.space, (action) => {
                  closeMenu(spaceMenu.current!);
                  runSpaceAction.current(action);
                })}
              </details>
            )}
            {navigationOpen && (
              <button
                type="button"
                aria-label="Close navigation"
                title="Close"
                onClick={() => setNavigationOpen(false)}
              >
                <X aria-hidden="true" />
              </button>
            )}
          </header>
        )}
        <SidebarSections resizable={!detail.space.demo} directs={directNavigation}>
          {notificationAlert(`space:${detail.space.id}`)}
          {/* Voice without a row below: your call in another space, or a visited room. */}
          {liveNow}
          {!!detail.space.id && !detail.space.demo && (
            <div className="channel-section-heading">
              <button
                className="channel-section-toggle"
                type="button"
                aria-expanded={channelsExpanded}
                aria-controls="space-channel-list"
                onClick={() => setChannelsExpanded(!channelsExpanded)}
              >
                <ChevronDown aria-hidden="true" />
                Channels<span className="section-count">{visibleChannelCount}</span>
              </button>
              {manageChannels && (
                <div className="channel-section-actions">
                  <button
                    type="button"
                    aria-label="Create channel"
                    title={
                      canCreateChannel ? "Create channel" : `Channel limit reached (${limits?.channelsPerSpace ?? 100})`
                    }
                    disabled={!canCreateChannel}
                    onClick={() => setDialog("channel")}
                  >
                    <Plus aria-hidden="true" />
                  </button>
                  <details
                    ref={channelMenu}
                    className="channel-section-menu"
                    onToggle={(event) => trackMenu(event.currentTarget)}
                    onKeyDown={(event) => {
                      if (event.key === "Escape" && event.currentTarget.open) {
                        // Handled here, so an open thread does not also close.
                        event.preventDefault();
                        event.currentTarget.open = false;
                        event.currentTarget.querySelector("summary")?.focus();
                      }
                    }}
                    onBlur={leaveMenu}
                  >
                    <summary aria-label="Channel options" title="Channel options">
                      <MoreHorizontal aria-hidden="true" />
                    </summary>
                    <div className="space-actions" popover="manual">
                      <button
                        type="button"
                        disabled={!canCreateChannel}
                        onClick={() => {
                          closeMenu(channelMenu.current!);
                          setDialog("channel");
                        }}
                      >
                        <Plus aria-hidden="true" />
                        Create channel
                      </button>
                      <button
                        type="button"
                        disabled={(detail.categories?.length ?? 0) >= CATEGORY_LIMIT}
                        onClick={() => {
                          closeMenu(channelMenu.current!);
                          setDialog("category");
                        }}
                      >
                        <FolderPlus aria-hidden="true" />
                        Create category
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          closeMenu(channelMenu.current!);
                          setChannelsExpanded((value) => !value);
                        }}
                      >
                        {/* Every item has an icon, so the labels line up. */}
                        {channelsExpanded ? (
                          <ChevronsDownUp aria-hidden="true" />
                        ) : (
                          <ChevronsUpDown aria-hidden="true" />
                        )}
                        {channelsExpanded ? "Collapse" : "Expand"} channels
                      </button>
                    </div>
                  </details>
                </div>
              )}
            </div>
          )}
          <ul id="space-channel-list" data-collapsed={detail.space.demo || channelsExpanded ? undefined : ""}>
            {visibleUncategorized.map(channelRow)}
          </ul>
          {visibleByCategory.map(({ category, items }) => {
            // Members see the categories that hold their channels; channel managers also see empty ones to fill.
            if (!items.length && !manageChannels) return null;
            const open = channelsExpanded && !collapsedCategorySet.has(category.id);
            return (
              <section className="channel-category" key={category.id} aria-label={category.name}>
                <div className="channel-section-heading">
                  <button
                    className="channel-section-toggle"
                    type="button"
                    aria-expanded={open}
                    aria-controls={`channel-category-${category.id}`}
                    title={category.name}
                    onClick={() => {
                      if (!channelsExpanded) {
                        setChannelsExpanded(true);
                        setCollapsedCategories((ids) => ids.filter((id) => id !== category.id));
                      } else
                        setCollapsedCategories((ids) =>
                          ids.includes(category.id) ? ids.filter((id) => id !== category.id) : [...ids, category.id],
                        );
                    }}
                  >
                    <ChevronDown aria-hidden="true" />
                    {category.emoji && (
                      <img
                        className="category-emoji"
                        src={emojiAsset(emojiCode(category.emoji))}
                        width={16}
                        height={16}
                        alt={category.emoji}
                      />
                    )}
                    <span className="category-name">{category.name}</span>
                    <span className="section-count">{items.length}</span>
                  </button>
                  {manageChannels && (
                    <div className="channel-section-actions">
                      <button
                        className="category-create-channel"
                        type="button"
                        aria-label={`Create channel in ${category.name}`}
                        title={
                          canCreateChannel
                            ? `Create channel in ${category.name}`
                            : `Channel limit reached (${limits?.channelsPerSpace ?? 100})`
                        }
                        disabled={!canCreateChannel}
                        onClick={() => {
                          setNewChannelCategory(category.id);
                          setDialog("channel");
                        }}
                      >
                        <Plus aria-hidden="true" />
                      </button>
                      <button
                        type="button"
                        aria-label={`Edit ${category.name}`}
                        title="Edit category"
                        onClick={() => setEditCategory(category)}
                      >
                        <Settings aria-hidden="true" />
                      </button>
                    </div>
                  )}
                </div>
                <ul id={`channel-category-${category.id}`} data-collapsed={open ? undefined : ""}>
                  {items.map(channelRow)}
                </ul>
              </section>
            );
          })}
          {!!detail.channelInvitations?.length && (
            <div className="pending-channel-invites">
              <h2>Invitations</h2>
              {detail.channelInvitations.map((item) => (
                <button
                  className="pending-channel-invite"
                  key={item.channel.id}
                  type="button"
                  onClick={() => setChannelInvitation(item)}
                >
                  <LockKeyhole aria-hidden="true" />
                  <span>{item.channel.name}</span>
                  <small>Invited</small>
                </button>
              ))}
            </div>
          )}
          {error && (
            <p className="space-sidebar-error" role="alert">
              {error}
              <button type="button" onClick={() => setSelected({ ...selected })}>
                Retry opening
              </button>
            </p>
          )}
        </SidebarSections>
      </nav>
    );
  };

  // A space with no joined channel replaces the conversation inside the room
  // instead of rendering its own page: unmounting the room would end a call
  // running in another space or channel.
  // A space with nothing to browse points people at whoever can add channels.
  const noChannels = spaces.length > 0 && !detail.channels.length && !detail.channelInvitations?.length;
  // The API lists the owner first.
  const spaceOwner = detail.members.find((member) => member.owner && member.id !== account?.id);
  const emptyStage = !channel && (
    <div className="empty-channel">
      <button
        className="navigation-toggle"
        type="button"
        aria-label="Back to Browse"
        aria-expanded={navigationOpen}
        onClick={() => setNavigationOpen((open) => !open)}
      >
        <ArrowLeft aria-hidden="true" />
      </button>
      <SquishyCaper
        key={detail.space.id || "no-space"}
        size={148}
        showCaption={false}
        reportClient="web"
        className="empty-channel-squishy"
      />
      <h2>{!spaces.length ? "Start a conversation" : noChannels ? "No channels yet" : "No joined channels"}</h2>
      <p>
        {!spaces.length
          ? "Create a space for your people, or start a direct message."
          : noChannels
            ? manageChannels
              ? "Create a channel to start a conversation."
              : `Ask ${spaceOwner?.displayName ?? "the space owner"} to create one.`
            : manageChannels
              ? "Browse channels or create one to start a conversation."
              : "Browse channels to find a conversation, or accept a private channel invitation."}
      </p>
      {/* One primary action; the rest are secondary. */}
      <div className="empty-channel-actions">
        {noChannels && !manageChannels && spaceOwner && (
          <button
            type="button"
            className="primary"
            onClick={() =>
              void messagePerson(spaceOwner.username).catch((reason) => setDirectError(errorMessage(reason)))
            }
          >
            <MessageCircle aria-hidden="true" />
            Message {spaceOwner.displayName}
          </button>
        )}
        {spaces.length > 0 && !noChannels && (
          <button
            type="button"
            className={manageChannels ? "secondary" : "primary"}
            onClick={() => setBrowseOpen(true)}
          >
            <Search aria-hidden="true" />
            Browse channels
          </button>
        )}
        {manageChannels && (
          <button type="button" className="primary" onClick={() => setDialog("channel")}>
            <Plus aria-hidden="true" />
            Create channel
          </button>
        )}
        {!spaces.length && (
          <button type="button" className="primary" onClick={() => setDialog("space")}>
            <Plus aria-hidden="true" />
            Create your first space
          </button>
        )}
        <button type="button" className="secondary" onClick={() => setDialog("direct")}>
          <Plus aria-hidden="true" />
          New direct message
        </button>
      </div>
    </div>
  );

  return (
    <MessageLinkContext value={openMessageLinkStable}>
      {inboxPanel}
      {feedbackPanel}
      {ringing && <IncomingCall call={ringing} onAccept={acceptCall} onDecline={declineCall} />}
      <Call
        answerCall={answer}
        onCallChange={onCallChange}
        embedded={embedded}
        engaged={engaged}
        chatReadActive={!inboxOpen}
        onChatOnlineChange={onChatOnlineChange}
        channel={callChannelProp}
        stage={emptyStage || undefined}
        space={callSpaceProp}
        voiceChannels={callVoiceChannelsProp}
        onOpenChannel={openChannelStable}
        headerMenuItems={visitView ? undefined : directMenuItems}
        onOpenSearch={account && !embedded && !visitView ? openSearchStable : undefined}
        onPrefetchSearch={account && !embedded && !visitView ? prefetchSearchStable : undefined}
        searchOpen={searchOpen}
        onGroupSettings={!visitView && currentGroup ? openGroupSettingsStable : undefined}
        channelActions={callChannelActions}
        composerBanner={callComposerBanner}
        onBlockAuthor={blockAuthor}
        initialAccount={account}
        initialHistory={
          visitView
            ? visitView.history
            : directView
              ? directView.history
              : channel && view?.history?.channel.id === channel.id
                ? view.history
                : undefined
        }
        initialHistoryError={
          visitView
            ? visitView.historyError
            : directView
              ? directView.historyError
              : channel && view?.channelId === channel.id
                ? view.historyError
                : undefined
        }
        // Visitors keep no read state in conversations they haven't joined.
        initialDirectUnread={initialDirectUnread}
        onReadCursor={visitView ? undefined : directView ? readDirectStable : readSpaceChannelStable}
        onMarkUnread={visitView ? undefined : directView ? markDirectUnreadStable : markChannelUnreadStable}
        mentionMembers={chatMentionMembers}
        mentionDirectory={mentionDirectory}
        onMessagePerson={messagePerson}
        profileSpaces={profileSpaces}
        onOpenForward={openForwardStable}
        focusMessage={focusMessage}
        // Reports focus the conversation; actual replies still reveal their thread.
        // Forwarded conversations retain their explicit source-thread behavior.
        focusThread={!visit && focusMessage !== inboxFocus.current}
        // A reply from the team answers the report in the inbox.
        onSent={visitView ? onVisitSentStable : undefined}
        onInvitePeople={
          !directView &&
          !visitView &&
          detail &&
          !detail.space.demo &&
          (detail.memberCount ?? detail.members.length) <= 1 &&
          has(detail.space.permissions, "CREATE_INVITES")
            ? openInvitePeopleStable
            : undefined
        }
        onHistoryChange={historyChangeStable}
        spaceRail={rail}
        channelNavigation={channelNavigation}
        membersPanel={
          directView || visitView || !channel || channel.joined === false
            ? undefined
            : (onClose) => (
                <MemberPresence
                  spaceId={detail.space.id}
                  snapshots={presenceSnapshots}
                  members={detail.members}
                  roles={detail.roles}
                  roleAuthority={memberRoleAuthority}
                  onMemberRoles={onMemberRolesStable}
                  memberCount={detail.memberCount}
                  channel={memberPresenceChannel}
                  demo={detail.space.demo}
                  accountId={account?.id}
                  onMessagePerson={messagePerson}
                  onBlockAuthor={blockAuthor}
                  profileSpaces={profileSpaces}
                  onInvitePeople={
                    !detail.space.demo && has(detail.space.permissions, "CREATE_INVITES")
                      ? openInvitePeopleStable
                      : undefined
                  }
                  onClose={onClose}
                />
              )
        }
        navigationOpen={navigationOpen}
        onNavigationToggle={toggleNavigationStable}
        onNavigationChange={changeNavigation}
      />
      {dialog === "space" && (
        <CreateSpaceDialog
          onClose={() => setDialog(undefined)}
          onCreated={(space) => {
            setSpaces((current) => [...current, space]);
            setDialog(undefined);
            choose(space.id);
          }}
          onJoined={(space, channelId) => {
            setInvitations((items) => items.filter((item) => item.id !== space.id));
            setSpaces((items) => [...items.filter((item) => item.id !== space.id), space]);
            navigation.current.forget(space.id);
            setDialog(undefined);
            choose(space.id, channelId ?? undefined, false, undefined, undefined, true);
          }}
        />
      )}
      {dialog === "channel" && (
        <CreateChannelDialog
          space={detail}
          initialCategory={newChannelCategory}
          onClose={() => {
            setDialog(undefined);
            setNewChannelCategory(undefined);
          }}
          onCreated={(created) => {
            replaceDetail({
              ...detail,
              channels: [...detail.channels, created],
            });
            setDialog(undefined);
            setNewChannelCategory(undefined);
            choose(detail.space.id, created.id);
            if (created.private) setManageChannel(created);
          }}
        />
      )}
      {(dialog === "manage-space" || dialog === "invite-people") && (
        <ManageSpaceDialog
          key={`${detail.space.id}-${dialog}`}
          detail={detail}
          account={account}
          inviteOnly={dialog === "invite-people"}
          inviteChannelId={dialog === "invite-people" ? inviteChannelId : undefined}
          people={people}
          onClose={() => setDialog(undefined)}
          onChanged={replaceDetail}
          onDeleted={forgetSpace}
        />
      )}
      {officialDialog}
      <AddEmojiDialogGate />
      {dialog === "leave-space" && account && (
        <LeaveSpaceDialog
          space={detail.space}
          account={account}
          onClose={() => setDialog(undefined)}
          onLeft={forgetSpace}
        />
      )}
      {(dialog === "category" || editCategory) && (
        <CategoryDialog
          spaceId={detail.space.id}
          category={editCategory}
          onClose={() => {
            setDialog(undefined);
            setEditCategory(undefined);
          }}
          onSaved={(saved) => {
            const categories = detail.categories ?? [];
            replaceDetail({
              ...detail,
              categories: categories.some((item) => item.id === saved.id)
                ? categories.map((item) => (item.id === saved.id ? saved : item))
                : [...categories, saved],
            });
            setDialog(undefined);
            setEditCategory(undefined);
          }}
          onDeleted={(id) => {
            replaceDetail({
              ...detail,
              categories: (detail.categories ?? []).filter((item) => item.id !== id),
              channels: detail.channels.map((item) =>
                item.categoryId === id ? { ...item, categoryId: undefined } : item,
              ),
            });
            setEditCategory(undefined);
          }}
        />
      )}
      {manageChannel && (
        <ManageChannelDialog
          detail={detail}
          account={account}
          channel={manageChannel}
          onClose={() => setManageChannel(undefined)}
          onChanged={(updated) => {
            replaceDetail({
              ...detail,
              channels: detail.channels.map((item) => (item.id === updated.id ? updated : item)),
            });
            setManageChannel(updated);
          }}
          onDeleted={() => {
            const remaining = detail.channels.filter((item) => item.id !== manageChannel.id);
            replaceDetail({ ...detail, channels: remaining });
            setManageChannel(undefined);
            // Deleting another channel keeps you where you are.
            if (manageChannel.id === channel?.id)
              choose(detail.space.id, remaining.find((item) => item.joined !== false)?.id, true);
          }}
        />
      )}
      {channelDialogs}
      {directDialogs}
      {switcherOpen && (
        <LazyBoundary resetKey="quick-switcher" errorFallback={lazyDialogError(() => setSwitcherOpen(false))}>
          <LazyQuickSwitcher items={switcherItems} onClose={() => setSwitcherOpen(false)} />
        </LazyBoundary>
      )}
      {searchOpen && account && (
        <LazyBoundary resetKey="search-dialog" errorFallback={lazyDialogError(() => setSearchOpen(false))}>
          <LazySearchDialog
            currentSpace={!directView && detail ? { id: detail.space.id, name: detail.space.name } : undefined}
            currentChannel={!directView && channel ? { id: channel.id, name: channel.name } : undefined}
            currentDirect={
              currentDirect
                ? currentDirect.group
                  ? { id: currentDirect.id, label: currentDirect.group.title, isGroup: true }
                  : {
                      id: currentDirect.id,
                      label: currentDirect.peer.displayName,
                      username: currentDirect.peer.username,
                      isGroup: false,
                    }
                : undefined
            }
            inDirect={!!directView}
            channels={detail?.channels ?? []}
            directs={directs.map((conversation) =>
              conversation.group
                ? { id: conversation.id, label: conversation.group.title, isGroup: true }
                : {
                    id: conversation.id,
                    label: conversation.peer.displayName,
                    username: conversation.peer.username,
                    isGroup: false,
                  },
            )}
            members={detail?.members ?? []}
            onClose={() => setSearchOpen(false)}
            onOpenHit={(hit: SearchHit) => {
              void openMessageLink({ channel: hit.channelId, message: hit.message.id });
            }}
            onOpenMemberProfile={(member) => {
              setSearchOpen(false);
              void createDirectConversation(member.username)
                .then((conversation) => openDirect(conversation))
                .catch(() => {});
            }}
          />
        </LazyBoundary>
      )}
      {shortcutHelp && (
        <LazyBoundary resetKey="shortcut-help" errorFallback={lazyDialogError(() => setShortcutHelp(false))}>
          <LazyShortcutHelp onClose={() => setShortcutHelp(false)} />
        </LazyBoundary>
      )}
      {accessNotice}
      {railSpaceMenu}
      {railInvitation && (
        <InvitationDialog
          key={railInvitation.id}
          space={railInvitation}
          onClose={() => {
            setRailInvitation(undefined);
            refreshInvitations();
          }}
          onAccepted={(space) => {
            setRailInvitation(undefined);
            acceptedInvitation(space, false);
          }}
          onDeclined={() => {
            setInvitations((items) => items.filter((item) => item.id !== railInvitation.id));
            setRailInvitation(undefined);
          }}
        />
      )}
    </MessageLinkContext>
  );
}
