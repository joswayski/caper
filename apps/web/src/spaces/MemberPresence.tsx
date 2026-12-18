import { lazy, memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Search, UserPlus, X } from "lucide-react";
import { LazyBoundary } from "../components/LazyBoundary";
import PresenceDot from "../components/PresenceDot";
import Avatar from "../components/Avatar";
import { watchPresence, type PresenceStatus } from "../gateway/client";
import { ownPresence, useOwnStatus, type OwnStatus } from "../account/DoNotDisturb";
import { listSpaceMembers, type Member, type Role, type Space } from "./client";
import { assignableRoles, memberColorLookup, type RoleAuthority } from "./permissions";
import type { ChatAuthor } from "../chat/types";
import MentionCard, { type MentionCardTarget } from "../chat/MentionCard";
import { mentionCardPerson } from "../chat/mentions";
import { MEMBERS_DEFAULT_WIDTH, MEMBERS_MAX_WIDTH, MEMBERS_MIN_WIDTH, MEMBERS_STORAGE_KEY } from "../layout-scripts";

const MemberRoles = lazy(() => import("./Roles").then((module) => ({ default: module.MemberRoles })));

type Status = PresenceStatus;

const PRESENCE_LABELS = ["Online", "Offline", "Status unavailable", "More members"] as const;
type PresenceLabel = (typeof PRESENCE_LABELS)[number];
type PresenceBuckets = readonly { label: PresenceLabel; members: Member[] }[];

function sameStatuses(a: Record<string, Status> | undefined, b: Record<string, Status> | undefined): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  const aKeys = Object.keys(a);
  if (aKeys.length !== Object.keys(b).length) return false;
  for (const key of aKeys) if (a[key] !== b[key]) return false;
  return true;
}

function withOwnPresence<T extends Record<string, Status> | undefined>(
  statuses: T,
  accountId: string | undefined,
  own: OwnStatus | undefined,
  connected: boolean,
): T {
  if (!statuses || !accountId) return statuses;
  const shown = ownPresence(own, statuses[accountId], connected);
  return shown === statuses[accountId] ? statuses : ({ ...statuses, [accountId]: shown } as T);
}

const MemberPresenceRow = memo(function MemberPresenceRow({
  member,
  status,
  live,
  color,
  onSelect,
}: {
  member: Member;
  status: Status | undefined;
  live: boolean;
  color: string | undefined;
  onSelect: (member: Member, anchor: HTMLElement) => void;
}) {
  return (
    <li className={status === "offline" ? "member-offline" : undefined}>
      <button
        type="button"
        className="member-profile-trigger"
        aria-label={`Open profile for ${member.displayName}`}
        aria-haspopup="dialog"
        onClick={(event) => onSelect(member, event.currentTarget)}
      >
        <span className="member-presence-avatar">
          <Avatar person={member} name={member.displayName} />
          <PresenceDot status={status} live={live} />
        </span>
        <strong title={member.displayName} style={{ color }}>
          {member.displayName}
        </strong>
      </button>
    </li>
  );
});

function bucketMembersByPresence(
  list: Member[],
  firstPage: ReadonlySet<string>,
  watchedIds: ReadonlySet<string>,
  statuses: Record<string, Status> | undefined,
  extraStatuses: Record<string, Status>,
): PresenceBuckets {
  const online: Member[] = [];
  const offline: Member[] = [];
  const unavailable: Member[] = [];
  const more: Member[] = [];
  for (const member of list) {
    const inFirst = firstPage.has(member.id);
    const inWatched = !inFirst && watchedIds.has(member.id);
    if (!inFirst && !inWatched) {
      more.push(member);
      continue;
    }
    const status = inFirst ? statuses?.[member.id] : extraStatuses[member.id];
    if (status === "online" || status === "idle" || status === "dnd") online.push(member);
    else if (status === "offline") offline.push(member);
    else unavailable.push(member);
  }
  return [
    { label: "Online", members: online },
    { label: "Offline", members: offline },
    { label: "Status unavailable", members: unavailable },
    { label: "More members", members: more },
  ];
}

/**
 * Live presence beyond the first page, in subscriptions of 100: a gateway
 * connection allows 32 subscriptions, so loaded members past this many show
 * without a status, under "More members".
 */
const EXTRA_WATCHED = 400;

/** A private channel's readers lead its member list; the rest of the space follows. */
export function memberGroups(members: Member[], channelMemberIds?: readonly string[]) {
  if (!channelMemberIds) return { inChannel: undefined, others: members };
  const ids = new Set(channelMemberIds);
  return {
    inChannel: members.filter((member) => ids.has(member.id)),
    others: members.filter((member) => !ids.has(member.id)),
  };
}

/** One space-scoped subscription; filtering never changes who has live presence. */
const MemberPresence = memo(function MemberPresence({
  spaceId,
  snapshots,
  members,
  roles,
  roleAuthority,
  onMemberRoles,
  memberCount,
  channel,
  demo,
  accountId,
  onMessagePerson,
  onBlockAuthor,
  profileSpaces,
  onInvitePeople,
  onClose,
}: {
  spaceId: string;
  snapshots: Map<string, Record<string, Status>>;
  /** The space payload's first page of members. */
  members: Member[];
  /** The space's roles, for name colors and assigning them from a profile. */
  roles?: Role[];
  roleAuthority?: RoleAuthority;
  onMemberRoles?: (memberId: string, roleIds: string[]) => void;
  /** Everyone in the space; more than `members` means later pages load from the server. */
  memberCount?: number;
  /** A private channel: its readers lead the list in their own group. */
  channel?: { name: string; memberIds: readonly string[] };
  demo?: boolean;
  accountId?: string;
  onMessagePerson: (username: string) => Promise<void>;
  onBlockAuthor: (author: ChatAuthor) => void;
  profileSpaces: (personId: string) => Space[];
  onInvitePeople?: () => void;
  onClose: () => void;
}) {
  const panel = useRef<HTMLElement>(null);
  const drag = useRef<
    { x: number; width: number; last?: number; frame?: number; cursor: string; userSelect: string } | undefined
  >(undefined);
  const [preference, setPreference] = useState<number>();
  const [maximum, setMaximum] = useState(MEMBERS_MAX_WIDTH);
  const width = preference === undefined ? undefined : Math.min(preference, maximum);

  useLayoutEffect(() => {
    try {
      const saved = Number(localStorage.getItem(MEMBERS_STORAGE_KEY));
      if (saved >= MEMBERS_MIN_WIDTH && saved <= MEMBERS_MAX_WIDTH) setPreference(saved);
    } catch {
      /* Storage may be unavailable in private browsing. */
    }
    const room = panel.current?.parentElement;
    if (!room) return;
    const measure = () => {
      if (window.innerWidth <= 760 || !room.clientWidth) return;
      const rail = room.querySelector(".space-rail")?.getBoundingClientRect().width ?? 0;
      const sidebar = room.querySelector(":scope > .people-panel")?.getBoundingClientRect().width ?? 0;
      const floating = room.classList.contains("members-float");
      const max = Math.max(
        MEMBERS_MIN_WIDTH,
        Math.min(MEMBERS_MAX_WIDTH, room.clientWidth - rail - sidebar - (floating ? 64 : 320)),
      );
      setMaximum(max);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(room);
    const sidebar = room.querySelector(":scope > .people-panel");
    if (sidebar) observer.observe(sidebar);
    return () => {
      observer.disconnect();
      if (drag.current) {
        if (drag.current.frame) cancelAnimationFrame(drag.current.frame);
        document.documentElement.style.cursor = drag.current.cursor;
        document.documentElement.style.userSelect = drag.current.userSelect;
        drag.current = undefined;
      }
    };
  }, []);

  const publishWidth = (value: number) => {
    document.documentElement.style.setProperty("--members-panel-width", `${value}px`);
    try {
      localStorage.setItem(MEMBERS_STORAGE_KEY, String(value));
    } catch {
      /* Optional preference. */
    }
  };
  const clampWidth = (value: number) => Math.round(Math.max(MEMBERS_MIN_WIDTH, Math.min(maximum, value)));
  const resize = (value: number, persist = true) => {
    const next = clampWidth(value);
    setPreference(next);
    if (persist) publishWidth(next);
    return next;
  };
  const endDrag = () => {
    const current = drag.current;
    if (!current) return;
    if (current.frame) cancelAnimationFrame(current.frame);
    if (current.last !== undefined) {
      if (panel.current) panel.current.style.width = `${current.last}px`;
      setPreference(current.last);
      publishWidth(current.last);
    }
    document.documentElement.style.cursor = current.cursor;
    document.documentElement.style.userSelect = current.userSelect;
    drag.current = undefined;
  };

  const [searching, setSearching] = useState(false);
  const [query, setQuery] = useState("");
  const searchButton = useRef<HTMLButtonElement>(null);
  const searchInput = useRef<HTMLInputElement>(null);
  const [presence, setPresence] = useState<{ spaceId: string; accountId?: string; statuses?: Record<string, Status> }>({
    spaceId,
    accountId,
    statuses: snapshots.get(spaceId),
  });
  const [live, setLive] = useState(false);
  const ownStatus = useOwnStatus();
  const serverStatuses =
    presence.accountId !== accountId
      ? undefined
      : presence.spaceId === spaceId
        ? presence.statuses
        : snapshots.get(spaceId);
  // Your own row follows the status you picked at once, like the account bar, before the server echoes it.
  const statuses = useMemo(
    () => withOwnPresence(serverStatuses, accountId, ownStatus, live),
    [serverStatuses, accountId, ownStatus, live],
  );
  const [profile, setProfile] = useState<MentionCardTarget>();
  const filter = query.trim().toLocaleLowerCase();
  // A large space lists one page at a time, like Discord's lazy member list:
  // later pages load as the list scrolls, and search asks the server.
  const paged = !demo && (memberCount ?? 0) > members.length;
  const [more, setMore] = useState<{ spaceId: string; members: Member[]; next: string | null; loading?: boolean }>();
  const extra = more?.spaceId === spaceId ? more : undefined;
  const next = extra ? extra.next : paged ? (members.at(-1)?.username ?? null) : null;
  const [found, setFound] = useState<{ query: string; members?: Member[] }>();
  const searched = paged && filter ? (found?.query === filter ? (found.members ?? []) : undefined) : undefined;
  const firstPage = useMemo(() => new Set(members.map((member) => member.id)), [members]);
  const all = useMemo(
    () => (extra ? [...members, ...extra.members.filter((member) => !firstPage.has(member.id))] : members),
    [members, extra, firstPage],
  );
  const visible = useMemo(
    () =>
      searched ??
      (filter
        ? all.filter(
            (member) =>
              member.displayName.toLocaleLowerCase().includes(filter) ||
              member.username.toLocaleLowerCase().includes(filter),
          )
        : all),
    [searched, filter, all],
  );
  const loadMore = () => {
    if (!next || extra?.loading) return;
    setMore({ spaceId, members: extra?.members ?? [], next, loading: true });
    listSpaceMembers(spaceId, { after: next })
      .then((page) =>
        setMore((current) =>
          current?.spaceId === spaceId
            ? { spaceId, members: [...current.members, ...page.members], next: page.next }
            : current,
        ),
      )
      .catch(() => setMore((current) => (current?.spaceId === spaceId ? { ...current, loading: false } : current)));
  };
  useEffect(() => {
    if (!paged || !filter) return;
    const controller = new AbortController();
    const timer = setTimeout(() => {
      listSpaceMembers(spaceId, { q: filter }, controller.signal)
        .then((page) => {
          if (!controller.signal.aborted) setFound({ query: filter, members: page.members });
        })
        .catch(() => {
          if (!controller.signal.aborted) setFound({ query: filter, members: [] });
        });
    }, 250);
    return () => {
      controller.abort();
      clearTimeout(timer);
    };
  }, [paged, filter, spaceId]);
  // Presence for members past the first page, which "all members" covers.
  const watched = useMemo(
    () =>
      (searched ?? extra?.members ?? [])
        .filter((member) => !firstPage.has(member.id))
        .slice(0, EXTRA_WATCHED)
        .map((member) => member.id),
    [searched, extra?.members, firstPage],
  );
  const watchedKey = watched.join(",");
  const [serverExtraStatuses, setExtraStatuses] = useState<Record<string, Status>>({});
  const extraStatuses = useMemo(
    () => withOwnPresence(serverExtraStatuses, accountId, ownStatus, live),
    [serverExtraStatuses, accountId, ownStatus, live],
  );
  useEffect(() => {
    if (!watchedKey) return;
    const ids = watchedKey.split(",");
    const stops: (() => void)[] = [];
    for (let start = 0; start < ids.length; start += 100)
      stops.push(
        watchPresence(spaceId, ids.slice(start, start + 100), (values) =>
          setExtraStatuses((current) => {
            let changed = false;
            for (const value of values) {
              if (current[value.userId] !== value.status) {
                changed = true;
                break;
              }
            }
            if (!changed) return current;
            const next = { ...current };
            for (const value of values) next[value.userId] = value.status;
            return next;
          }),
        ),
      );
    return () => stops.forEach((stop) => stop());
  }, [spaceId, watchedKey]);
  const watchedIds = useMemo(() => new Set(watched), [watched]);
  const statusOf = (member: Member) =>
    firstPage.has(member.id) ? statuses?.[member.id] : watchedIds.has(member.id) ? extraStatuses[member.id] : undefined;
  const loadMoreRef = useRef(loadMore);
  loadMoreRef.current = loadMore;
  // Mounted only when there is a next page; each page remounts it, so the
  // observer fires again if the list still ends in view.
  const sentinel = useCallback((element: HTMLDivElement | null) => {
    if (!element) return;
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((entry) => entry.isIntersecting)) loadMoreRef.current();
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  const { inChannel, others } = useMemo(() => memberGroups(visible, channel?.memberIds), [visible, channel?.memberIds]);
  const colorFor = useMemo(() => memberColorLookup(roles), [roles]);
  const inChannelBuckets = useMemo(
    () => (inChannel ? bucketMembersByPresence(inChannel, firstPage, watchedIds, statuses, extraStatuses) : undefined),
    [inChannel, firstPage, watchedIds, statuses, extraStatuses],
  );
  const othersBuckets = useMemo(
    () => (inChannel ? bucketMembersByPresence(others, firstPage, watchedIds, statuses, extraStatuses) : undefined),
    [inChannel, others, firstPage, watchedIds, statuses, extraStatuses],
  );
  const visibleBuckets = useMemo(
    () => (!inChannel ? bucketMembersByPresence(visible, firstPage, watchedIds, statuses, extraStatuses) : undefined),
    [inChannel, visible, firstPage, watchedIds, statuses, extraStatuses],
  );

  const closeSearch = () => {
    setQuery("");
    setSearching(false);
    requestAnimationFrame(() => searchButton.current?.focus());
  };

  useEffect(() => {
    if (searching) searchInput.current?.focus();
  }, [searching]);

  useEffect(() => {
    setSearching(false);
    setQuery("");
    setProfile(undefined);
    setExtraStatuses({});
  }, [spaceId]);

  useEffect(() => {
    setLive(false);
    if (presence.accountId !== accountId) snapshots.clear();
    setPresence((current) => {
      const next = snapshots.get(spaceId);
      return current.spaceId === spaceId && current.accountId === accountId && sameStatuses(current.statuses, next)
        ? current
        : { spaceId, accountId, statuses: next };
    });
    if (demo) return;
    let active = true;
    let attempt = 0;
    let retries = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let stop = () => {};
    const unavailable = () => {
      if (!active) return;
      snapshots.delete(spaceId);
      setLive(false);
      setPresence((current) =>
        current.spaceId === spaceId && current.accountId === accountId && sameStatuses(current.statuses, {})
          ? current
          : { spaceId, accountId, statuses: {} },
      );
    };
    // A stalled first snapshot or a feed the gateway ended subscribes again
    // with backoff, so a short outage never leaves the list blank until reload.
    const backoff = () => Math.min(5_000 * 2 ** Math.min(retries, 4), 60_000);
    const restart = (delay: number, current: number) => {
      clearTimeout(timer);
      timer = setTimeout(() => {
        if (!active || attempt !== current) return;
        if (!snapshots.has(spaceId)) unavailable();
        stop();
        retries += 1;
        start();
      }, delay);
    };
    const start = () => {
      const current = ++attempt;
      const fresh = () => active && attempt === current;
      let received = false;
      restart(retries === 0 ? 10_000 : backoff(), current);
      stop = watchPresence(
        spaceId,
        "all",
        (values) => {
          if (!fresh()) return;
          clearTimeout(timer);
          retries = 0;
          const nextStatuses = Object.fromEntries(values.map((value) => [value.userId, value.status]));
          snapshots.set(spaceId, nextStatuses);
          received = true;
          setLive(true);
          setPresence((prev) =>
            prev.spaceId === spaceId && prev.accountId === accountId && sameStatuses(prev.statuses, nextStatuses)
              ? prev
              : { spaceId, accountId, statuses: nextStatuses },
          );
        },
        (connected) => {
          if (!fresh()) return;
          if (!connected) received = false;
          setLive(connected && received);
        },
        (error) => {
          if (!fresh()) return;
          unavailable();
          // A removed member stays out; an outage subscribes again.
          if ([401, 403, 404].includes(error.status)) clearTimeout(timer);
          else restart(backoff(), current);
        },
      );
    };
    start();
    return () => {
      active = false;
      clearTimeout(timer);
      stop();
    };
  }, [spaceId, demo, accountId, snapshots]);

  const allRef = useRef(all);
  allRef.current = all;
  const selectMember = useCallback(
    (member: Member, anchor: HTMLElement) => {
      setProfile({
        person: mentionCardPerson(member, allRef.current, accountId),
        anchor,
        drawer: matchMedia("(max-width: 760px), (pointer: coarse)").matches,
      });
    },
    [accountId],
  );
  const presenceLive = presence.spaceId === spaceId && live;
  const row = (member: Member) => (
    <MemberPresenceRow
      key={member.id}
      member={member}
      status={statusOf(member)}
      live={presenceLive}
      color={colorFor(member.roleIds)}
      onSelect={selectMember}
    />
  );

  // Someone who can assign roles sets them from the profile, as from space settings.
  const profileRoles = (personId: string) => {
    const member = all.find((item) => item.id === personId);
    if (demo || !member || !roles || !roleAuthority || !assignableRoles(roleAuthority, roles).length) return;
    return (
      <LazyBoundary resetKey={member.id}>
        <MemberRoles
          key={member.id}
          spaceId={spaceId}
          member={member}
          roles={roles}
          authority={roleAuthority}
          onChanged={(roleIds) => onMemberRoles?.(member.id, roleIds)}
        />
      </LazyBoundary>
    );
  };

  const PresenceHeading = inChannel ? "h4" : "h3";
  const renderPresenceBuckets = (buckets: PresenceBuckets) =>
    buckets.map(({ label, members: grouped }) => {
      if (!grouped.length) return null;
      return (
        <section className="member-presence-group" aria-label={label} key={label}>
          <PresenceHeading className="member-group-label">
            <span>{label}</span>
            <span className="section-count">{grouped.length}</span>
          </PresenceHeading>
          <ul>{grouped.map(row)}</ul>
        </section>
      );
    });

  return (
    <aside
      ref={panel}
      id="space-member-list"
      className="space-member-presence"
      aria-label="Space members"
      style={{ width: width ?? `var(--members-panel-width, ${MEMBERS_DEFAULT_WIDTH}px)` }}
    >
      <div
        className="members-panel-resize"
        role="separator"
        aria-label="Member list width"
        aria-controls="space-member-list"
        aria-orientation="vertical"
        aria-valuemin={MEMBERS_MIN_WIDTH}
        aria-valuemax={maximum}
        aria-valuenow={width ?? MEMBERS_DEFAULT_WIDTH}
        aria-valuetext={`${width ?? MEMBERS_DEFAULT_WIDTH} pixels`}
        tabIndex={0}
        title="Drag to resize. Arrow keys to adjust. Double-click to reset."
        onPointerDown={(event) => {
          if (event.button !== 0 || !event.isPrimary) return;
          event.preventDefault();
          drag.current = {
            x: event.clientX,
            width: panel.current!.getBoundingClientRect().width,
            cursor: document.documentElement.style.cursor,
            userSelect: document.documentElement.style.userSelect,
          };
          document.documentElement.style.cursor = "col-resize";
          document.documentElement.style.userSelect = "none";
          event.currentTarget.setPointerCapture(event.pointerId);
        }}
        onPointerMove={(event) => {
          const current = drag.current;
          if (!current) return;
          current.last = clampWidth(current.width + current.x - event.clientX);
          if (!current.frame) {
            current.frame = requestAnimationFrame(() => {
              if (!drag.current) return;
              drag.current.frame = 0;
              if (panel.current && drag.current.last !== undefined)
                panel.current.style.width = `${drag.current.last}px`;
            });
          }
        }}
        onPointerUp={(event) => {
          endDrag();
          if (event.currentTarget.hasPointerCapture(event.pointerId))
            event.currentTarget.releasePointerCapture(event.pointerId);
        }}
        onPointerCancel={endDrag}
        onLostPointerCapture={endDrag}
        onDoubleClick={() => resize(MEMBERS_DEFAULT_WIDTH)}
        onKeyDown={(event) => {
          const sizes: Record<string, number> = {
            ArrowLeft: (width ?? MEMBERS_DEFAULT_WIDTH) + 10,
            ArrowRight: (width ?? MEMBERS_DEFAULT_WIDTH) - 10,
            Home: MEMBERS_MIN_WIDTH,
            End: maximum,
          };
          const next = sizes[event.key];
          if (next === undefined) return;
          event.preventDefault();
          resize(next);
        }}
      />
      <h2 className="member-presence-heading">
        <span>Members</span>
        {!demo && <span className="section-count">{memberCount ?? members.length}</span>}
        <button
          className="member-list-close"
          type="button"
          aria-label="Close member list"
          title="Close"
          onClick={onClose}
        >
          <X aria-hidden="true" />
        </button>
      </h2>
      <div className="member-presence-scroll">
        <div className={`member-roster${searching ? " member-roster-searching" : ""}`}>
          {!demo &&
            ((memberCount ?? members.length) > 1 || searching) &&
            (searching ? (
              <div
                className="member-search"
                onKeyDown={(event) => {
                  if (event.key === "Escape" && !event.nativeEvent.isComposing) {
                    event.preventDefault();
                    event.stopPropagation();
                    closeSearch();
                  }
                }}
              >
                <Search aria-hidden="true" />
                <input
                  ref={searchInput}
                  type="text"
                  aria-label="Filter members"
                  placeholder="Find a member…"
                  value={query}
                  onChange={(event) => setQuery(event.target.value)}
                />
                <button
                  type="button"
                  className="member-search-button"
                  aria-label="Clear and close member search"
                  title="Close search"
                  onClick={closeSearch}
                >
                  <X aria-hidden="true" />
                </button>
              </div>
            ) : (
              <button
                ref={searchButton}
                type="button"
                className="member-search-button member-search-open"
                aria-label="Search members"
                title="Search members"
                onClick={() => setSearching(true)}
              >
                <Search aria-hidden="true" />
              </button>
            ))}
          {!demo && !searching && (memberCount ?? members.length) <= 1 && onInvitePeople && (
            <div className="member-solo-invite">
              <button type="button" onClick={onInvitePeople}>
                <UserPlus aria-hidden="true" />
                Invite people
              </button>
            </div>
          )}
          {demo ? (
            <p className="member-presence-connecting">
              General is open to everyone. People in voice appear in the channel sidebar.
            </p>
          ) : (
            !visible.length && (
              <p className="member-presence-connecting" role="status">
                {searched === undefined && paged && filter
                  ? "Searching…"
                  : filter
                    ? "No members found."
                    : "No members to show."}
              </p>
            )
          )}
          {!demo && statuses === undefined && visible.length > 0 ? (
            <p className="member-presence-connecting" role="status">
              Loading members…
            </p>
          ) : inChannel ? (
            <>
              {inChannel.length > 0 && inChannelBuckets && (
                <section className="member-group member-group-channel" aria-label={`In #${channel!.name}`}>
                  <h3 className="member-group-label">
                    <span>In #{channel!.name}</span>
                    <span className="section-count">{inChannel.length}</span>
                  </h3>
                  {renderPresenceBuckets(inChannelBuckets)}
                </section>
              )}
              {others.length > 0 && othersBuckets && (
                <section className="member-group member-group-others" aria-label="Others in this space">
                  <h3 className="member-group-label">
                    <span>Others in this space</span>
                    <span className="section-count">{others.length}</span>
                  </h3>
                  {renderPresenceBuckets(othersBuckets)}
                </section>
              )}
            </>
          ) : (
            visibleBuckets && renderPresenceBuckets(visibleBuckets)
          )}
          {next && !filter && statuses !== undefined && (
            <div ref={sentinel} key={next} className="member-load-more">
              <button type="button" disabled={extra?.loading} onClick={loadMore}>
                {extra?.loading ? "Loading members…" : "Show more members"}
              </button>
            </div>
          )}
        </div>
      </div>
      {profile && (
        <MentionCard
          key={profile.person.id}
          target={profile}
          onClose={() => setProfile(undefined)}
          spaces={profileSpaces(profile.person.id)}
          onBlock={(author) => {
            setProfile(undefined);
            onBlockAuthor(author);
          }}
          onMessage={async (username) => {
            await onMessagePerson(username);
            onClose();
          }}
          extra={profileRoles(profile.person.id)}
        />
      )}
    </aside>
  );
});

export default MemberPresence;
