import { useEffect, useState } from "react";
import { listAuditLog, type AuditEntry } from "./client";
import { friendlyError } from "./errors";
import { parseBits, PERMISSIONS, roleColor } from "./permissions";
import "./roles.css";

const ACTIONS: Record<string, (target: string) => string> = {
  "role.create": (target) => `created role ${target}`,
  "role.update": (target) => `updated role ${target}`,
  "role.delete": (target) => `deleted role ${target}`,
  "role.order": () => "reordered roles",
  "member.roles": (target) => `changed roles for ${target}`,
  "member.remove": (target) => `removed ${target}`,
  "channel.overwrite": (target) => `changed permissions in #${target}`,
  "channel.create": (target) => `created channel #${target}`,
  "channel.update": (target) => `updated channel #${target}`,
  "channel.delete": (target) => `deleted channel #${target}`,
  "space.update": () => "updated the space",
};

/** "Alice updated role Moderator" */
export function auditSentence(entry: AuditEntry) {
  const target = entry.targetName ?? "";
  const action = ACTIONS[entry.action];
  return `${entry.actor.displayName} ${action ? action(target) : `${entry.action}${target ? ` ${target}` : ""}`}`;
}

const PERMISSION_KEYS = new Set(["permissions", "allow", "deny"]);

function value(raw: unknown, key: string) {
  if (raw === null || raw === undefined || raw === "") return "none";
  if (key === "color" && typeof raw === "number") return roleColor(raw) ?? String(raw);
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
    return `${change.key === "permissions" ? "Permissions" : change.key === "allow" ? "Allowed" : "Denied"}: ${
      parts.filter(Boolean).join("; ") || "no change"
    }`;
  }
  return `${change.key.charAt(0).toUpperCase()}${change.key.slice(1)}: ${value(change.old, change.key)} → ${value(change.new, change.key)}`;
}

const time = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

export function AuditLog({ spaceId }: { spaceId: string }) {
  const [entries, setEntries] = useState<AuditEntry[]>();
  const [next, setNext] = useState<string | null>(null);
  const [pending, setPending] = useState(true);
  const [error, setError] = useState<string>();
  const load = async (before?: string) => {
    setPending(true);
    setError(undefined);
    try {
      const page = await listAuditLog(spaceId, before);
      setEntries((current) => (before ? [...(current ?? []), ...page.entries] : page.entries));
      setNext(page.next);
    } catch (reason) {
      setError(friendlyError(reason));
    } finally {
      setPending(false);
    }
  };
  useEffect(() => {
    void load();
  }, [spaceId]);
  return (
    <section className="member-manager audit-log" aria-labelledby={`${spaceId}-audit`}>
      <div className="dialog-section-heading">
        <h3 id={`${spaceId}-audit`}>Audit log</h3>
      </div>
      <p className="channel-name-guidance">Who changed roles, permissions, channels and members, newest first.</p>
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
      {entries && !entries.length && <p className="channel-name-guidance">Nothing has changed yet.</p>}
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
