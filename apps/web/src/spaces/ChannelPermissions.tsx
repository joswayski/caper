import { useEffect, useId, useState } from "react";
import { Check, Minus, Lock, X } from "lucide-react";
import {
  deleteOverwrite,
  listOverwrites,
  setOverwrite,
  type Member,
  type PermissionOverwrite,
  type Role,
} from "./client";
import { friendlyError } from "./errors";
import { CHANNEL_PERMISSIONS, flag, has, parseBits, roleColor, type PermissionKey } from "./permissions";
import "./roles.css";

type Setting = "deny" | "inherit" | "allow";

function settingOf(overwrite: PermissionOverwrite, key: PermissionKey): Setting {
  return has(overwrite.deny, key) ? "deny" : has(overwrite.allow, key) ? "allow" : "inherit";
}

function withSetting(overwrite: PermissionOverwrite, key: PermissionKey, setting: Setting): PermissionOverwrite {
  const bit = flag(key);
  const allow = (parseBits(overwrite.allow) ?? 0n) & ~bit;
  const deny = (parseBits(overwrite.deny) ?? 0n) & ~bit;
  return {
    ...overwrite,
    allow: (setting === "allow" ? allow | bit : allow).toString(),
    deny: (setting === "deny" ? deny | bit : deny).toString(),
  };
}

const key = (overwrite: { type: string; id: string }) => `${overwrite.type}:${overwrite.id}`;

/** `@everyone` first, then roles from highest, then members by name. */
function ordered(overwrites: PermissionOverwrite[], roles: Role[]) {
  const position = new Map(roles.map((role) => [role.id, role.everyone ? Infinity : role.position]));
  return [...overwrites].sort((a, b) =>
    a.type !== b.type
      ? a.type === "role"
        ? -1
        : 1
      : a.type === "role"
        ? (position.get(b.id) ?? 0) - (position.get(a.id) ?? 0)
        : a.name.localeCompare(b.name),
  );
}

function TriState({
  label,
  value,
  disabled,
  onChange,
}: {
  label: string;
  value: Setting;
  disabled: boolean;
  onChange: (value: Setting) => void;
}) {
  const options: { value: Setting; label: string; icon: typeof Check }[] = [
    { value: "deny", label: "Deny", icon: X },
    { value: "inherit", label: "Inherit", icon: Minus },
    { value: "allow", label: "Allow", icon: Check },
  ];
  return (
    <div className="tri-state" role="radiogroup" aria-label={label}>
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          role="radio"
          data-value={option.value}
          aria-checked={value === option.value}
          aria-label={`${option.label} ${label}`}
          title={option.label}
          disabled={disabled}
          onClick={() => onChange(option.value)}
        >
          <option.icon aria-hidden="true" />
        </button>
      ))}
    </div>
  );
}

/**
 * A channel's permission overwrites: what `@everyone`, roles and single
 * members may do here, on top of their space permissions.
 */
export function ChannelPermissions({
  spaceId,
  channelId,
  roles,
  members,
  canEdit,
  bits,
}: {
  spaceId: string;
  channelId: string;
  roles: Role[];
  /** Members that can be added as single-member overwrites. */
  members: Member[];
  /** Manage roles. Without it (View settings) the section is read-only. */
  canEdit: boolean;
  /** The viewer's bits: only those can be allowed or denied. */
  bits: bigint;
}) {
  const [saved, setSaved] = useState<PermissionOverwrite[]>();
  const [draft, setDraft] = useState<PermissionOverwrite>();
  const [selected, setSelected] = useState<string>();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string>();
  const addId = useId();
  const everyone = roles.find((role) => role.everyone);
  useEffect(() => {
    let current = true;
    listOverwrites(spaceId, channelId)
      .then((result) => {
        if (!current) return;
        setSaved(result.overwrites);
        setSelected((value) => value ?? (result.overwrites[0] && key(result.overwrites[0])));
      })
      .catch((reason) => current && setError(friendlyError(reason)));
    return () => {
      current = false;
    };
  }, [spaceId, channelId]);
  const list = ordered(
    [...(saved ?? []), ...(draft && !saved?.some((item) => key(item) === key(draft)) ? [draft] : [])],
    roles,
  );
  const shown = list.find((item) => key(item) === selected);
  const editing = shown && draft && key(draft) === key(shown) ? draft : shown;
  const dirty = !!editing && !!shown && (editing !== shown || !saved?.some((item) => key(item) === key(editing)));
  const addable = [
    ...roles
      .filter((role) => !list.some((item) => item.type === "role" && item.id === role.id))
      .map((role) => ({ type: "role" as const, id: role.id, name: role.everyone ? "@everyone" : role.name })),
    ...members
      .filter((member) => !member.owner && !list.some((item) => item.type === "member" && item.id === member.id))
      .map((member) => ({ type: "member" as const, id: member.id, name: member.displayName })),
  ];
  const save = async (overwrite: PermissionOverwrite) => {
    setPending(true);
    setError(undefined);
    try {
      const empty = overwrite.allow === "0" && overwrite.deny === "0";
      const next = empty
        ? undefined
        : await setOverwrite(spaceId, channelId, overwrite.type, overwrite.id, {
            allow: overwrite.allow,
            deny: overwrite.deny,
          });
      if (empty && saved?.some((item) => key(item) === key(overwrite)))
        await deleteOverwrite(spaceId, channelId, overwrite.type, overwrite.id);
      setSaved((current) => [
        ...(current ?? []).filter((item) => key(item) !== key(overwrite)),
        ...(next ? [{ ...next, name: next.name || overwrite.name }] : []),
      ]);
      setDraft(undefined);
      if (!next) setSelected(undefined);
    } catch (reason) {
      setError(friendlyError(reason));
    } finally {
      setPending(false);
    }
  };
  const everyoneOverwrite = everyone && list.find((item) => item.type === "role" && item.id === everyone.id);
  const readOnly = !!everyoneOverwrite && has(everyoneOverwrite.deny, "SEND_MESSAGES");
  const label = (item: PermissionOverwrite) =>
    item.type === "role" && item.id === everyone?.id ? "@everyone" : item.name;
  const color = (item: PermissionOverwrite) =>
    item.type === "role" ? roleColor(roles.find((role) => role.id === item.id)?.color) : undefined;
  return (
    <section className="member-manager channel-permissions" aria-labelledby={`${addId}-heading`}>
      <div className="dialog-section-heading">
        <h3 id={`${addId}-heading`}>Permissions</h3>
        {!canEdit && (
          <span className="channel-permissions-view">
            <Lock aria-hidden="true" /> View only
          </span>
        )}
      </div>
      <p className="channel-name-guidance">
        Change what @everyone, a role or one member can do in this channel. Inherit keeps their space permissions.
      </p>
      {canEdit && everyone && saved && (
        <div className="channel-permissions-preset">
          <span>
            <strong>Read-only channel</strong>
            <small>
              {readOnly
                ? "@everyone can’t send messages here. Allow Send messages for the roles that may post."
                : "Only roles you allow can post. Everyone else reads."}
            </small>
          </span>
          {!readOnly && (
            <button
              type="button"
              className="secondary"
              disabled={pending}
              onClick={() => {
                const base = everyoneOverwrite ?? {
                  type: "role" as const,
                  id: everyone.id,
                  allow: "0",
                  deny: "0",
                  name: "@everyone",
                };
                setSelected(key(base));
                void save(withSetting(base, "SEND_MESSAGES", "deny"));
              }}
            >
              Make read-only
            </button>
          )}
        </div>
      )}
      {error && (
        <p className="space-form-error" role="alert">
          {error}
        </p>
      )}
      {!saved && !error && (
        <p className="channel-name-guidance" role="status">
          Loading permissions…
        </p>
      )}
      {saved && (
        <div className="overwrites">
          <div className="overwrite-targets">
            <ul aria-label="Roles and members with channel permissions">
              {list.map((item) => (
                <li key={key(item)}>
                  <button
                    type="button"
                    aria-pressed={key(item) === selected}
                    onClick={() => {
                      if (!dirty || window.confirm("Discard unsaved permission changes?")) {
                        setDraft(undefined);
                        setSelected(key(item));
                      }
                    }}
                  >
                    {item.type === "role" ? (
                      <i
                        className="role-dot"
                        data-empty={color(item) ? undefined : ""}
                        style={color(item) ? { background: color(item) } : undefined}
                      />
                    ) : (
                      <i className="overwrite-member" aria-hidden="true">
                        @
                      </i>
                    )}
                    <span>{label(item)}</span>
                  </button>
                </li>
              ))}
              {!list.length && <li className="channel-name-guidance">No permission changes in this channel.</li>}
            </ul>
            {canEdit && addable.length > 0 && (
              <label htmlFor={addId} className="overwrite-add">
                <span className="sr-only">Add a role or member</span>
                <select
                  id={addId}
                  value=""
                  disabled={pending}
                  onChange={(event) => {
                    const target = addable.find((item) => key(item) === event.target.value);
                    if (!target) return;
                    const created = { ...target, allow: "0", deny: "0" };
                    setDraft(created);
                    setSelected(key(created));
                  }}
                >
                  <option value="">Add role or member…</option>
                  <optgroup label="Roles">
                    {addable
                      .filter((item) => item.type === "role")
                      .map((item) => (
                        <option key={key(item)} value={key(item)}>
                          {item.name}
                        </option>
                      ))}
                  </optgroup>
                  {addable.some((item) => item.type === "member") && (
                    <optgroup label="Members">
                      {addable
                        .filter((item) => item.type === "member")
                        .map((item) => (
                          <option key={key(item)} value={key(item)}>
                            {item.name}
                          </option>
                        ))}
                    </optgroup>
                  )}
                </select>
              </label>
            )}
          </div>
          {editing ? (
            <div className="overwrite-editor" aria-label={`Permissions for ${label(editing)}`} role="group">
              <ul>
                {CHANNEL_PERMISSIONS.map((permission) => (
                  <li key={permission.key}>
                    <span>
                      <strong>{permission.label}</strong>
                      <small>{permission.description}</small>
                    </span>
                    <TriState
                      label={permission.label}
                      value={settingOf(editing, permission.key)}
                      disabled={!canEdit || pending || !has(bits, permission.key)}
                      onChange={(value) => setDraft(withSetting(editing, permission.key, value))}
                    />
                  </li>
                ))}
              </ul>
              {canEdit && (
                <div className="space-dialog-actions">
                  {saved.some((item) => key(item) === key(editing)) && (
                    <button
                      type="button"
                      className="secondary overwrite-remove"
                      disabled={pending}
                      onClick={() => void save({ ...editing, allow: "0", deny: "0" })}
                    >
                      Remove
                    </button>
                  )}
                  <button
                    type="button"
                    className="secondary"
                    disabled={pending || !dirty}
                    onClick={() => setDraft(undefined)}
                  >
                    Reset
                  </button>
                  <button
                    type="button"
                    className="primary"
                    disabled={pending || !dirty}
                    onClick={() => void save(editing)}
                  >
                    {pending ? "Saving…" : "Save permissions"}
                  </button>
                </div>
              )}
            </div>
          ) : (
            <p className="channel-name-guidance overwrite-empty">
              {canEdit
                ? "Choose or add a role or member to change their permissions here."
                : "Choose a role or member."}
            </p>
          )}
        </div>
      )}
    </section>
  );
}
