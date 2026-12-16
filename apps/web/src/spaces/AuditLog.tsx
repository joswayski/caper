import { useEffect, useId, useState } from "react";
import { listAuditLog, type AuditEntry, type Channel } from "./client";
import { friendlyError } from "./errors";
import { parseBits, PERMISSIONS, roleColor } from "./permissions";
import "./roles.css";

const AUDIT_CATEGORIES = [
  { value: "", label: "All events" },
  { value: "members", label: "Members" },
  { value: "channels", label: "Channels" },
  { value: "roles", label: "Roles" },
  { value: "invites", label: "Invites" },
  { value: "emoji", label: "Emoji" },
  { value: "messages", label: "Messages" },
  { value: "space", label: "Space" },
] as const;

const hashName = (target: string) => (target.startsWith("#") ? target : `#${target}`);
const onOff = (raw: unknown) => (raw === true || raw === "true" || raw === "on" ? "On" : "Off");

const ACTIONS: Record<string, (target: string, entry: AuditEntry) => string> = {
  "role.create": (target) => `created role ${target}`,
  "role.update": (target) => `updated role ${target}`,
  "role.delete": (target) => `deleted role ${target}`,
  "role.order": () => "reordered roles",
  "member.join": (_target, entry) => {
    const via = entry.changes.find((c) => c.key === "via")?.new;
    if (via === "vanity") return "joined the space via vanity link";
    if (via === "invite") return "joined the space via invite link";
    return "joined the space";
  },
  "member.leave": () => "left the space",
  "member.invite": (target) => `invited ${target}`,
  "member.invite.cancel": (target) => `cancelled invitation for ${target}`,
  "member.roles": (target) => `changed roles for ${target}`,
  "member.remove": (target) => `removed ${target}`,
  "channel.overwrite": (target) => `changed permissions in ${hashName(target)}`,
  "channel.create": (target) => `created channel ${hashName(target)}`,
  "channel.update": (target) => `updated channel ${hashName(target)}`,
  "channel.delete": (target) => `deleted channel ${hashName(target)}`,
  "channel.category": (target) => `moved channel ${hashName(target)}`,
  "channel.member.invite": (target) => `invited to ${hashName(target)}`,
  "channel.member.remove": (target) => `removed from ${hashName(target)}`,
  "channel.message.delete": (target, entry) =>
    entry.channelName
      ? `deleted a message by ${target} in ${hashName(entry.channelName)}`
      : `deleted a message by ${target}`,
  "channel.message.pin": (target) => `pinned a message in ${hashName(target)}`,
  "channel.message.unpin": (target) => `unpinned a message in ${hashName(target)}`,
  "category.create": (target) => `created category ${target}`,
  "category.update": (target) => `updated category ${target}`,
  "category.delete": (target) => `deleted category ${target}`,
  "invite.create": (target) => `created invite link ${target}`,
  "invite.revoke": (target) => `revoked invite link ${target}`,
  "invite.regenerate": (target) => `regenerated invite link ${target}`,
  "vanity.set": (target) => `set vanity link to /invite/${target}`,
  "vanity.remove": (target) => `removed vanity link /invite/${target}`,
  "emoji.create": (target) => `added emoji :${target}:`,
  "emoji.rename": (target) => `renamed emoji to :${target}:`,
  "emoji.delete": (target) => `removed emoji :${target}:`,
  "space.join_channel": (target) =>
    !target || target === "None" ? "turned off join messages" : `set join messages to ${hashName(target)}`,
  "space.icon.update": () => "updated the space icon",
  "space.icon.remove": () => "removed the space icon",
  "space.update": (_target, entry) => {
    const sharing =
      entry.changes.length === 1 && entry.changes[0].key === "emojiSharing" ? entry.changes[0] : undefined;
    if (sharing) return `changed Emoji sharing from ${onOff(sharing.old)} to ${onOff(sharing.new)}`;
    return "updated the space";
  },
};

/** "Alice updated role Moderator" */
export function auditSentence(entry: AuditEntry) {
  const who = entry.actor.displayName || entry.actor.username || "Someone";
  const target = entry.targetName ?? "";
  const action = ACTIONS[entry.action];
  return `${who} ${action ? action(target, entry) : `${entry.action}${target ? ` ${target}` : ""}`}`.trim();
}

const PERMISSION_KEYS = new Set(["permissions", "allow", "deny"]);

const CHANGE_LABELS: Record<string, string> = {
  permissions: "Permissions",
  allow: "Allowed",
  deny: "Denied",
  name: "Name",
  color: "Color",
  position: "Position",
  roleIds: "Roles",
  roles: "Roles",
  emojiSharing: "Emoji sharing",
  private: "Private",
  channelId: "Channel",
  category: "Category",
  via: "Joined via",
  code: "Invite code",
  vanity: "Vanity link",
  maxUses: "Max uses",
  expiresAt: "Expires",
  messageId: "Message",
  member: "Member",
  icon: "Icon",
  emoji: "Emoji",
};

function value(raw: unknown, key: string) {
  if (raw === null || raw === undefined || raw === "") return "none";
  if (key === "emojiSharing" && typeof raw === "boolean") return raw ? "On" : "Off";
  if (key === "private" && typeof raw === "boolean") return raw ? "Yes" : "No";
  if (key === "color" && typeof raw === "number") return roleColor(raw) ?? String(raw);
  if (Array.isArray(raw)) return raw.length ? raw.map((item) => String(item)).join(", ") : "none";
  return typeof raw === "string" ? raw : JSON.stringify(raw);
}

/** One change as a line; permission bits read as the labels added and removed. */
export function auditChange(change: AuditEntry["changes"][number]) {
  const before = parseBits(change.old) ?? (change.old === null ? 0n : undefined);
  const after = parseBits(change.new) ?? (change.new === null ? 0n : undefined);
  if (PERMISSION_KEYS.has(change.key) && before !== undefined && after !== undefined) {
    const named = (bits: bigint) =>
      PERMISSIONS.filter((permission) => bits & (1n << BigInt(permission.bit))).map((permission) => permission.label);
    const added = named(after & ~before);
    const removed = named(before & ~after);
    const parts = [added.length && `added ${added.join(", ")}`, removed.length && `removed ${removed.join(", ")}`];
    return `${CHANGE_LABELS[change.key] ?? change.key}: ${parts.filter(Boolean).join("; ") || "no change"}`;
  }
  const label = CHANGE_LABELS[change.key] ?? `${change.key.charAt(0).toUpperCase()}${change.key.slice(1)}`;
  return `${label}: ${value(change.old, change.key)} → ${value(change.new, change.key)}`;
}

const time = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

export function AuditLog({ spaceId, channels }: { spaceId: string; channels?: Channel[] }) {
  const [entries, setEntries] = useState<AuditEntry[]>();
  const [next, setNext] = useState<string | null>(null);
  const [pending, setPending] = useState(true);
  const [error, setError] = useState<string>();
  const [actionFilter, setActionFilter] = useState("");
  const [channelFilter, setChannelFilter] = useState("");
  const categoryId = useId();
  const channelSelectId = useId();

  const load = async (before?: string, action = actionFilter, channelId = channelFilter) => {
    setPending(true);
    setError(undefined);
    try {
      const page = await listAuditLog(spaceId, {
        before,
        action: action || undefined,
        channelId: channelId || undefined,
      });
      setEntries((current) => (before ? [...(current ?? []), ...page.entries] : page.entries));
      setNext(page.next);
    } catch (reason) {
      setError(friendlyError(reason));
    } finally {
      setPending(false);
    }
  };
  useEffect(() => {
    void load(undefined, actionFilter, channelFilter);
  }, [spaceId, actionFilter, channelFilter]);
  const filtered = Boolean(actionFilter || channelFilter);
  return (
    <section className="member-manager audit-log" aria-labelledby={`${spaceId}-audit`}>
      <div className="dialog-section-heading">
        <h3 id={`${spaceId}-audit`}>Audit log</h3>
      </div>
      <p className="channel-name-guidance">
        Joins, leaves, and changes to settings, channels, roles, invites and emoji, newest first.
      </p>
      <div className="audit-filters">
        <label htmlFor={categoryId}>
          <span className="sr-only">Filter by event type</span>
          <select
            id={categoryId}
            value={actionFilter}
            disabled={pending}
            onChange={(event) => setActionFilter(event.target.value)}
          >
            {AUDIT_CATEGORIES.map((category) => (
              <option key={category.value || "all"} value={category.value}>
                {category.label}
              </option>
            ))}
          </select>
        </label>
        {!!channels?.length && (
          <label htmlFor={channelSelectId}>
            <span className="sr-only">Filter by channel</span>
            <select
              id={channelSelectId}
              value={channelFilter}
              disabled={pending}
              onChange={(event) => setChannelFilter(event.target.value)}
            >
              <option value="">All channels</option>
              {channels.map((channel) => (
                <option key={channel.id} value={channel.id}>
                  #{channel.name}
                </option>
              ))}
            </select>
          </label>
        )}
      </div>
      {error && (
        <p className="space-form-error" role="alert">
          {error}
        </p>
      )}
      {!entries && pending && (
        <p className="channel-name-guidance" role="status">
          Loading audit log…
        </p>
      )}
      {entries && !entries.length && (
        <p className="channel-name-guidance">{filtered ? "No matching events." : "Nothing has changed yet."}</p>
      )}
      {!!entries?.length && (
        <ol className="audit-entries">
          {entries.map((entry) => (
            <li key={entry.id}>
              {entry.changes.length ? (
                <details>
                  <summary>
                    <span>{auditSentence(entry)}</span>
                    <time dateTime={entry.createdAt}>{time.format(new Date(entry.createdAt))}</time>
                  </summary>
                  <ul>
                    {entry.changes.map((change, index) => (
                      <li key={`${change.key}-${index}`}>{auditChange(change)}</li>
                    ))}
                  </ul>
                </details>
              ) : (
                <div className="audit-entry">
                  <span>{auditSentence(entry)}</span>
                  <time dateTime={entry.createdAt}>{time.format(new Date(entry.createdAt))}</time>
                </div>
              )}
            </li>
          ))}
        </ol>
      )}
      {next && (
        <button type="button" className="secondary audit-more" disabled={pending} onClick={() => void load(next)}>
          {pending ? "Loading…" : "Load more"}
        </button>
      )}
    </section>
  );
}
