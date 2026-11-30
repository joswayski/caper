import { useId, useState } from "react";
import { ArrowDown, ArrowUp, Plus, Trash2 } from "lucide-react";
import { Dialog } from "./Dialog";
import { createRole, deleteRole, orderRoles, setMemberRoles, updateRole, type Member, type Role } from "./client";
import { friendlyError } from "./errors";
import {
  CHANNEL_PERMISSIONS,
  has,
  parseBits,
  ROLE_TEMPLATES,
  roleColor,
  SPACE_PERMISSIONS,
  withPermission,
  type PermissionInfo,
} from "./permissions";
import "./roles.css";

/** Restrained swatches that read on both themes; any color can still be picked. */
const SWATCHES = [0x77a659, 0x4cc970, 0x4fa3d9, 0x8b7cf6, 0xd96fb0, 0xe0645c, 0xe39b45, 0xd8c25a, 0x9aa0ac];

/**
 * Who may change what, from the viewer's space bits and rank: `@everyone` and
 * roles below the viewer's highest role, granting only bits the viewer holds.
 */
export interface RoleAuthority {
  bits: bigint;
  rank: number;
}

export function canManageRoles(authority: RoleAuthority) {
  return has(authority.bits, "MANAGE_ROLES");
}

export function canEditRole(authority: RoleAuthority, role: Role) {
  return canManageRoles(authority) && (role.everyone || role.position < authority.rank);
}

/** Roles this viewer may add to or take from a member. */
export function assignableRoles(authority: RoleAuthority, roles: readonly Role[]) {
  return canManageRoles(authority) ? roles.filter((role) => !role.everyone && role.position < authority.rank) : [];
}

function RoleDot({ color }: { color: number | null }) {
  const css = roleColor(color);
  return <i className="role-dot" data-empty={css ? undefined : ""} style={css ? { background: css } : undefined} />;
}

/** Highest first, `@everyone` last, as the API lists them. */
function sorted(roles: readonly Role[]) {
  return [...roles].sort((a, b) => Number(a.everyone) - Number(b.everyone) || b.position - a.position);
}

export function RolesSection({
  spaceId,
  roles,
  members,
  complete,
  authority,
  onChanged,
}: {
  spaceId: string;
  roles: Role[];
  /** Loaded members, for counts. */
  members: Member[];
  /** Whether `members` is everyone, so counts are exact. */
  complete: boolean;
  authority: RoleAuthority;
  onChanged: (roles: Role[]) => void;
}) {
  const [editing, setEditing] = useState<string>();
  const [creating, setCreating] = useState(false);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string>();
  const list = sorted(roles);
  const ranked = list.filter((role) => !role.everyone);
  const manage = canManageRoles(authority);
  const count = (role: Role) => members.filter((member) => member.roleIds?.includes(role.id)).length;
  const move = async (role: Role, step: -1 | 1) => {
    const index = ranked.findIndex((item) => item.id === role.id);
    const other = ranked[index + step];
    if (!other || !canEditRole(authority, other)) return;
    const order = ranked.map((item) => item.id);
    [order[index], order[index + step]] = [order[index + step], order[index]];
    setPending(true);
    setError(undefined);
    try {
      await orderRoles(spaceId, order);
      // Positions follow the order: the highest is the role count, @everyone stays 0.
      onChanged(
        roles.map((item) => (item.everyone ? item : { ...item, position: order.length - order.indexOf(item.id) })),
      );
    } catch (reason) {
      setError(friendlyError(reason));
    } finally {
      setPending(false);
    }
  };
  const editingRole = roles.find((role) => role.id === editing);
  return (
    <section className="member-manager roles-section" aria-labelledby={`${spaceId}-roles`}>
      <div className="dialog-section-heading">
        <h3 id={`${spaceId}-roles`}>Roles</h3>
        <span>{roles.length}</span>
        {manage && (
          <button type="button" className="roles-create" disabled={pending} onClick={() => setCreating(true)}>
            <Plus aria-hidden="true" />
            Create role
          </button>
        )}
      </div>
      <p className="channel-name-guidance">
        {manage
          ? "Higher roles outrank lower ones. You can change roles below your highest role."
          : "Roles group permissions. Only people who can manage roles change them."}
      </p>
      {error && (
        <p className="space-form-error" role="alert">
          {error}
        </p>
      )}
      <ul className="roles-list">
        {list.map((role) => {
          const editable = canEditRole(authority, role);
          const index = ranked.findIndex((item) => item.id === role.id);
          return (
            <li key={role.id}>
              <RoleDot color={role.color} />
              <button
                type="button"
                className="role-open"
                aria-label={`${editable ? "Edit" : "View"} ${role.everyone ? "@everyone" : role.name}`}
                onClick={() => setEditing(role.id)}
              >
                <strong style={{ color: roleColor(role.color) }}>{role.everyone ? "@everyone" : role.name}</strong>
                <small>
                  {role.everyone
                    ? "Everyone in the space"
                    : complete
                      ? `${count(role)} ${count(role) === 1 ? "member" : "members"}`
                      : "Role"}
                  {!editable &&
                    manage &&
                    (role.position === authority.rank ? " · Your highest role" : " · Above your role")}
                </small>
              </button>
              {editable && !role.everyone && (
                <span className="role-order">
                  <button
                    type="button"
                    aria-label={`Move ${role.name} up`}
                    title="Move up"
                    disabled={pending || index <= 0 || !canEditRole(authority, ranked[index - 1])}
                    onClick={() => void move(role, -1)}
                  >
                    <ArrowUp aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    aria-label={`Move ${role.name} down`}
                    title="Move down"
                    disabled={pending || index >= ranked.length - 1}
                    onClick={() => void move(role, 1)}
                  >
                    <ArrowDown aria-hidden="true" />
                  </button>
                </span>
              )}
            </li>
          );
        })}
      </ul>
      {creating && (
        <CreateRoleDialog
          spaceId={spaceId}
          onClose={() => setCreating(false)}
          onCreated={(role) => {
            setCreating(false);
            onChanged([...roles, role]);
            setEditing(role.id);
          }}
        />
      )}
      {editingRole && (
        <RoleEditor
          key={editingRole.id}
          spaceId={spaceId}
          role={editingRole}
          editable={canEditRole(authority, editingRole)}
          bits={authority.bits}
          onClose={() => setEditing(undefined)}
          onSaved={(saved) => onChanged(roles.map((item) => (item.id === saved.id ? { ...item, ...saved } : item)))}
          onDeleted={() => {
            setEditing(undefined);
            onChanged(roles.filter((item) => item.id !== editingRole.id));
          }}
        />
      )}
    </section>
  );
}

function CreateRoleDialog({
  spaceId,
  onClose,
  onCreated,
}: {
  spaceId: string;
  onClose: () => void;
  onCreated: (role: Role) => void;
}) {
  const [pending, setPending] = useState<string>();
  const [error, setError] = useState<string>();
  const create = (template?: string) => {
    if (pending) return;
    setPending(template ?? "blank");
    setError(undefined);
    createRole(spaceId, template ? { name: "", template } : { name: "New role", permissions: "0" })
      .then(onCreated)
      .catch((reason) => {
        setError(friendlyError(reason));
        setPending(undefined);
      });
  };
  return (
    <Dialog
      title="Create role"
      description="Start from a template or a blank role. You can change everything afterwards."
      dismissOnBackdrop={!pending}
      onClose={onClose}
    >
      <div className="role-templates">
        {ROLE_TEMPLATES.map((template, index) => (
          <button
            key={template.key}
            type="button"
            data-initial-focus={index === 0 || undefined}
            disabled={!!pending}
            onClick={() => create(template.key)}
          >
            <strong>{pending === template.key ? "Creating…" : template.name}</strong>
            <small>{template.description}</small>
          </button>
        ))}
        <button type="button" disabled={!!pending} onClick={() => create()}>
          <strong>{pending === "blank" ? "Creating…" : "Blank role"}</strong>
          <small>No permissions beyond what @everyone has.</small>
        </button>
      </div>
      {error && (
        <p className="space-form-error" role="alert">
          {error}
        </p>
      )}
    </Dialog>
  );
}

function PermissionToggles({
  title,
  permissions,
  value,
  bits,
  editable,
  onChange,
}: {
  title: string;
  permissions: PermissionInfo[];
  value: bigint;
  /** The viewer's own bits: only those can be granted. */
  bits: bigint;
  editable: boolean;
  onChange: (value: bigint) => void;
}) {
  const id = useId();
  return (
    <fieldset className="permission-group" aria-labelledby={id}>
      <h4 id={id}>{title}</h4>
      {permissions.map((permission) => {
        const held = has(bits, permission.key);
        return (
          <label key={permission.key} className="permission-row" data-disabled={!editable || !held ? "" : undefined}>
            <span>
              <strong>{permission.label}</strong>
              <small>
                {permission.description}
                {editable && !held && " You don’t have this permission, so you can’t grant it."}
              </small>
            </span>
            <input
              type="checkbox"
              role="switch"
              checked={has(value, permission.key)}
              disabled={!editable || !held}
              onChange={(event) => onChange(withPermission(value, permission.key, event.target.checked))}
            />
          </label>
        );
      })}
    </fieldset>
  );
}

function RoleEditor({
  spaceId,
  role,
  editable,
  bits,
  onClose,
  onSaved,
  onDeleted,
}: {
  spaceId: string;
  role: Role;
  editable: boolean;
  bits: bigint;
  onClose: () => void;
  onSaved: (role: Role) => void;
  onDeleted: () => void;
}) {
  const initial = parseBits(role.permissions) ?? 0n;
  const [name, setName] = useState(role.name);
  const [color, setColor] = useState(role.color);
  const [permissions, setPermissions] = useState(initial);
  const [pending, setPending] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [error, setError] = useState<string>();
  const dirty = name.trim() !== role.name || color !== role.color || permissions !== initial;
  const title = role.everyone ? "@everyone" : role.name;
  const save = async () => {
    const trimmed = name.trim();
    if (!role.everyone && !trimmed) return setError("Enter a role name.");
    setPending(true);
    setError(undefined);
    try {
      const saved = await updateRole(spaceId, role.id, {
        ...(!role.everyone && trimmed !== role.name ? { name: trimmed } : {}),
        ...(color !== role.color ? { color } : {}),
        ...(permissions !== initial ? { permissions: permissions.toString() } : {}),
      });
      onSaved(saved);
      onClose();
    } catch (reason) {
      setError(friendlyError(reason));
      setPending(false);
    }
  };
  return (
    <Dialog
      title={editable ? `Edit ${title}` : title}
      titleIcon={<RoleDot color={color} />}
      description={
        role.everyone
          ? "What everyone in the space can do. Roles add to it."
          : editable
            ? undefined
            : "This role is at or above your highest role, so you can only view it."
      }
      width="wide"
      dismissOnBackdrop={!dirty && !pending}
      onClose={onClose}
    >
      <form
        className="role-editor"
        onSubmit={(event) => {
          event.preventDefault();
          if (editable && dirty && !pending) void save();
        }}
      >
        <fieldset disabled={!editable || pending}>
          {!role.everyone && (
            <label className="space-field">
              <span>Role name</span>
              <input
                value={name}
                maxLength={100}
                autoComplete="off"
                data-initial-focus={editable || undefined}
                onChange={(event) => {
                  setName(event.target.value);
                  setError(undefined);
                }}
              />
            </label>
          )}
          {!role.everyone && (
            <div className="role-colors" role="group" aria-label="Role color">
              <span>Color</span>
              <div>
                <button
                  type="button"
                  className="role-swatch"
                  data-empty=""
                  aria-label="No color"
                  aria-pressed={color === null}
                  title="No color"
                  onClick={() => setColor(null)}
                />
                {SWATCHES.map((swatch) => (
                  <button
                    key={swatch}
                    type="button"
                    className="role-swatch"
                    style={{ background: roleColor(swatch) }}
                    aria-label={roleColor(swatch)}
                    aria-pressed={color === swatch}
                    onClick={() => setColor(swatch)}
                  />
                ))}
                <label className="role-swatch role-swatch-custom" title="Custom color">
                  <span className="sr-only">Custom color</span>
                  <input
                    type="color"
                    value={roleColor(color) ?? "#9aa0ac"}
                    onChange={(event) => setColor(Number.parseInt(event.target.value.slice(1), 16))}
                  />
                </label>
              </div>
            </div>
          )}
          <PermissionToggles
            title="Space"
            permissions={SPACE_PERMISSIONS}
            value={permissions}
            bits={bits}
            editable={editable}
            onChange={setPermissions}
          />
          <PermissionToggles
            title="Channels"
            permissions={CHANNEL_PERMISSIONS}
            value={permissions}
            bits={bits}
            editable={editable}
            onChange={setPermissions}
          />
        </fieldset>
        {error && (
          <p className="space-form-error" role="alert">
            {error}
          </p>
        )}
        {editable && !role.everyone && (
          <section className="danger-zone">
            <h3>Delete role</h3>
            <p>Everyone who has it loses it, and its channel permissions go with it.</p>
            <button className="danger-outline" type="button" disabled={pending} onClick={() => setConfirmDelete(true)}>
              <Trash2 aria-hidden="true" />
              Delete role
            </button>
          </section>
        )}
        <div className="space-dialog-actions role-editor-actions">
          <button type="button" className="secondary" disabled={pending} onClick={onClose}>
            {editable ? "Cancel" : "Close"}
          </button>
          {editable && (
            <button type="submit" className="primary" disabled={pending || !dirty}>
              {pending ? "Saving…" : "Save role"}
            </button>
          )}
        </div>
      </form>
      {confirmDelete && (
        <Dialog title={`Delete ${role.name}?`} dismissOnBackdrop onClose={() => setConfirmDelete(false)}>
          <div className="delete-confirmation">
            <p>Everyone with this role loses it. This can’t be undone.</p>
            <div className="space-dialog-actions">
              <button type="button" className="secondary" data-initial-focus onClick={() => setConfirmDelete(false)}>
                Cancel
              </button>
              <button
                type="button"
                className="danger"
                disabled={pending}
                onClick={() => {
                  setPending(true);
                  deleteRole(spaceId, role.id)
                    .then(onDeleted)
                    .catch((reason) => {
                      setConfirmDelete(false);
                      setError(friendlyError(reason));
                      setPending(false);
                    });
                }}
              >
                {pending ? "Deleting…" : "Delete role"}
              </button>
            </div>
          </div>
        </Dialog>
      )}
    </Dialog>
  );
}

/**
 * A member's roles as checkboxes. Roles the viewer can't assign show as they
 * are, read-only; the server leaves them unchanged either way.
 */
export function MemberRoles({
  spaceId,
  member,
  roles,
  authority,
  onChanged,
}: {
  spaceId: string;
  member: Pick<Member, "id" | "displayName" | "roleIds">;
  roles: Role[];
  authority: RoleAuthority;
  onChanged: (roleIds: string[]) => void;
}) {
  const [held, setHeld] = useState(member.roleIds ?? []);
  const [pending, setPending] = useState<string>();
  const [error, setError] = useState<string>();
  const assignable = new Set(assignableRoles(authority, roles).map((role) => role.id));
  const shown = sorted(roles).filter((role) => !role.everyone);
  const toggle = (role: Role, on: boolean) => {
    const next = on ? [...held, role.id] : held.filter((id) => id !== role.id);
    setPending(role.id);
    setError(undefined);
    setMemberRoles(spaceId, member.id, next)
      .then((result) => {
        setHeld(result.roleIds);
        onChanged(result.roleIds);
      })
      .catch((reason) => setError(friendlyError(reason)))
      .finally(() => setPending(undefined));
  };
  return (
    <div className="member-roles" role="group" aria-label={`Roles for ${member.displayName}`}>
      <h4>Roles</h4>
      {!shown.length && <p className="channel-name-guidance">This space has no roles yet.</p>}
      {shown.map((role) => (
        <label key={role.id} data-disabled={!assignable.has(role.id) ? "" : undefined}>
          <input
            type="checkbox"
            checked={held.includes(role.id)}
            disabled={!assignable.has(role.id) || !!pending}
            onChange={(event) => toggle(role, event.target.checked)}
          />
          <RoleDot color={role.color} />
          <span>{role.name}</span>
          {pending === role.id && <small>Saving…</small>}
        </label>
      ))}
      {error && (
        <p className="space-form-error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
