// Space permission bits (`shared/permissions/permissions.json`, docs/media.md
// "Space permissions"). The API resolves them; clients only test the bits it
// sends to show or hide controls. Bits travel as decimal strings and can pass
// 2^53, so they are BigInt here.
import data from "../../../../shared/permissions/permissions.json";

export type PermissionKey =
  | "VIEW_CHANNEL"
  | "SEND_MESSAGES"
  | "ATTACH_FILES"
  | "ADD_REACTIONS"
  | "MENTION_EVERYONE"
  | "PIN_MESSAGES"
  | "MANAGE_MESSAGES"
  | "CONNECT"
  | "SPEAK"
  | "STREAM"
  | "ADMINISTRATOR"
  | "MANAGE_SPACE"
  | "MANAGE_ROLES"
  | "MANAGE_CHANNELS"
  | "VIEW_SETTINGS"
  | "VIEW_AUDIT_LOG"
  | "CREATE_INVITES"
  | "MANAGE_INVITES"
  | "REMOVE_MEMBERS"
  | "CREATE_EXPRESSIONS"
  | "MANAGE_EXPRESSIONS";

export interface PermissionInfo {
  key: PermissionKey;
  bit: number;
  scope: "space" | "channel";
  label: string;
  description: string;
}

export interface RoleTemplate {
  key: string;
  name: string;
  description: string;
  permissions: string;
}

export const PERMISSIONS = data.permissions as PermissionInfo[];
export const ROLE_TEMPLATES = data.templates as RoleTemplate[];
export const CHANNEL_PERMISSIONS = PERMISSIONS.filter((permission) => permission.scope === "channel");
export const SPACE_PERMISSIONS = PERMISSIONS.filter((permission) => permission.scope === "space");
/** What `@everyone` holds in a space whose bits the server hasn't sent. */
export const EVERYONE_DEFAULT = BigInt(data.everyoneDefault);
export const CHANNEL_MASK = BigInt(data.channelMask);
/** The owner's bits: every bit below 2^53. */
export const ALL_PERMISSIONS = (1n << 53n) - 1n;

const BITS = new Map(PERMISSIONS.map((permission) => [permission.key, 1n << BigInt(permission.bit)]));

/** The flag for one permission. */
export function flag(key: PermissionKey) {
  const value = BITS.get(key);
  if (value === undefined) throw new Error(`Unknown permission ${key}`);
  return value;
}

/** A decimal string of bits, or undefined when absent or malformed. */
export function parseBits(value: unknown): bigint | undefined {
  return typeof value === "string" && /^\d{1,20}$/.test(value) ? BigInt(value) : undefined;
}

export function has(bits: bigint | string | undefined, key: PermissionKey) {
  const value = typeof bits === "string" ? parseBits(bits) : bits;
  return value !== undefined && (value & flag(key)) !== 0n;
}

/** `bits` with one permission set or cleared. */
export function withPermission(bits: bigint, key: PermissionKey, on: boolean) {
  return on ? bits | flag(key) : bits & ~flag(key);
}

/**
 * The viewer's bits in a space: what the server sent, or, from a server that
 * sends none, every bit for the owner and `@everyone`'s defaults otherwise.
 */
export function spaceBits(space: { ownerId: string; permissions?: string }, accountId: string | undefined) {
  return (
    parseBits(space.permissions) ?? (!!accountId && space.ownerId === accountId ? ALL_PERMISSIONS : EVERYONE_DEFAULT)
  );
}

/** The viewer's bits in a channel; without any from the server, the space's. */
export function channelBits(
  channel: { permissions?: string } | undefined,
  space: { ownerId: string; permissions?: string },
  accountId: string | undefined,
) {
  return parseBits(channel?.permissions) ?? spaceBits(space, accountId);
}

/** Any permission that opens space settings. */
const SETTINGS = [
  "MANAGE_SPACE",
  "MANAGE_ROLES",
  "MANAGE_CHANNELS",
  "VIEW_SETTINGS",
  "VIEW_AUDIT_LOG",
  "MANAGE_INVITES",
  "REMOVE_MEMBERS",
] as const satisfies PermissionKey[];

export function canOpenSpaceSettings(bits: bigint) {
  return SETTINGS.some((key) => has(bits, key));
}

/** Channel settings: editing it, or reading (or editing) its permissions. */
export function canOpenChannelSettings(bits: bigint) {
  return has(bits, "MANAGE_CHANNELS") || has(bits, "VIEW_SETTINGS") || has(bits, "MANAGE_ROLES");
}

/** What the composer and message actions may offer in a channel. */
export interface ChannelAccess {
  send: boolean;
  attach: boolean;
  react: boolean;
  pin: boolean;
  /** Delete other people's messages. */
  manageMessages: boolean;
  connect: boolean;
  speak: boolean;
  /** Start a screen share in a voice call. */
  stream: boolean;
}

const channelAccessCache = new Map<bigint, ChannelAccess>();

export function channelAccess(bits: bigint): ChannelAccess {
  const cached = channelAccessCache.get(bits);
  if (cached) return cached;
  const access: ChannelAccess = {
    send: has(bits, "SEND_MESSAGES"),
    attach: has(bits, "SEND_MESSAGES") && has(bits, "ATTACH_FILES"),
    react: has(bits, "ADD_REACTIONS"),
    pin: has(bits, "PIN_MESSAGES"),
    manageMessages: has(bits, "MANAGE_MESSAGES"),
    connect: has(bits, "CONNECT"),
    speak: has(bits, "SPEAK"),
    stream: has(bits, "STREAM"),
  };
  if (channelAccessCache.size < 256) channelAccessCache.set(bits, access);
  return access;
}

interface WithPermissions {
  permissions?: string;
}

/**
 * `next` keeping the bits `previous` had where `next` arrived without them (an
 * older server, or a partial response such as a rename's).
 */
export function keepPermissions<
  T extends { space: WithPermissions & { id: string }; channels: (WithPermissions & { id: string })[] },
>(next: T, previous: T | undefined): T {
  if (!previous || previous.space.id !== next.space.id) return next;
  const channels = new Map(previous.channels.map((channel) => [channel.id, channel.permissions]));
  const keepSpace = next.space.permissions === undefined && previous.space.permissions !== undefined;
  const keepChannels = next.channels.some(
    (channel) => channel.permissions === undefined && channels.get(channel.id) !== undefined,
  );
  if (!keepSpace && !keepChannels) return next;
  return {
    ...next,
    space: keepSpace ? { ...next.space, permissions: previous.space.permissions } : next.space,
    channels: keepChannels
      ? next.channels.map((channel) =>
          channel.permissions === undefined && channels.get(channel.id) !== undefined
            ? { ...channel, permissions: channels.get(channel.id) }
            : channel,
        )
      : next.channels,
  };
}

/** `#RRGGBB` for a role's RGB integer. */
export function roleColor(color: number | null | undefined) {
  return typeof color === "number" && color >= 0 && color <= 0xffffff
    ? `#${color.toString(16).padStart(6, "0")}`
    : undefined;
}

interface RoleLike {
  id: string;
  color: number | null;
  position: number;
  everyone: boolean;
}

const sortedColoredRoles = new WeakMap<readonly RoleLike[], Array<{ id: string; css: string }>>();

function coloredRolesFor(roles: readonly RoleLike[]) {
  let cached = sortedColoredRoles.get(roles);
  if (!cached) {
    cached = [...roles]
      .filter((item) => !item.everyone && roleColor(item.color))
      .sort((a, b) => b.position - a.position)
      .map((item) => ({ id: item.id, css: roleColor(item.color)! }));
    sortedColoredRoles.set(roles, cached);
  }
  return cached;
}

export interface ColoredRole {
  id: string;
  color: string;
}

/** Pre-filters and sorts non-everyone roles with valid colors highest-position first. */
export function coloredRoles(roles: readonly RoleLike[] | undefined): ColoredRole[] {
  if (!roles?.length) return [];
  const colored: Array<{ id: string; color: string; position: number }> = [];
  for (const role of roles) {
    if (role.everyone) continue;
    const css = roleColor(role.color);
    if (css) colored.push({ id: role.id, color: css, position: role.position });
  }
  colored.sort((a, b) => b.position - a.position);
  return colored;
}

/** The color of the member's highest colored role from a pre-sorted list, or undefined. */
export function memberColorFromSorted(
  roleIds: readonly string[] | undefined,
  sorted: readonly ColoredRole[],
): string | undefined {
  if (!roleIds?.length || !sorted.length) return;
  const held = new Set(roleIds);
  for (const role of sorted) {
    if (held.has(role.id)) return role.color;
  }
  return undefined;
}

/** Pre-indexed lookup for a space's colored roles, so per-member lookup is O(|member.roleIds|). */
export function memberColorLookup(roles: readonly RoleLike[] | undefined) {
  if (!roles?.length) return () => undefined as string | undefined;
  const byId = new Map<string, { position: number; order: number; color: string }>();
  for (let i = 0; i < roles.length; i++) {
    const role = roles[i];
    if (role.everyone) continue;
    const color = roleColor(role.color);
    if (color) byId.set(role.id, { position: role.position, order: i, color });
  }
  if (!byId.size) return () => undefined as string | undefined;
  return (roleIds: readonly string[] | undefined): string | undefined => {
    if (!roleIds?.length) return undefined;
    let bestPosition = -Infinity;
    let bestOrder = Infinity;
    let bestColor: string | undefined;
    for (const id of roleIds) {
      const entry = byId.get(id);
      if (entry && (entry.position > bestPosition || (entry.position === bestPosition && entry.order < bestOrder))) {
        bestPosition = entry.position;
        bestOrder = entry.order;
        bestColor = entry.color;
      }
    }
    return bestColor;
  };
}

/** The color of the member's highest colored role, as CSS, or undefined. */
export function memberColor(roleIds: readonly string[] | undefined, roles: readonly RoleLike[] | undefined) {
  if (!roleIds?.length || !roles?.length) return;
  const colored = coloredRolesFor(roles);
  if (!colored.length) return;
  if (roleIds.length === 1) {
    const only = roleIds[0];
    return colored.find((item) => item.id === only)?.css;
  }
  const held = new Set(roleIds);
  return colored.find((item) => held.has(item.id))?.css;
}

/**
 * The viewer's rank for the hierarchy: the owner outranks every role, anyone
 * else ranks at their highest role's position (`@everyone` is 0).
 */
export function viewerRank(
  owner: boolean,
  roleIds: readonly string[] | undefined,
  roles: readonly RoleLike[] | undefined,
) {
  if (owner) return Number.POSITIVE_INFINITY;
  const held = new Set(roleIds);
  return Math.max(0, ...(roles ?? []).filter((role) => held.has(role.id)).map((role) => role.position));
}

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

export function canEditRole<T extends Pick<RoleLike, "everyone" | "position">>(authority: RoleAuthority, role: T) {
  return canManageRoles(authority) && (role.everyone || role.position < authority.rank);
}

/** Roles this viewer may add to or take from a member. */
export function assignableRoles<T extends Pick<RoleLike, "everyone" | "position">>(
  authority: RoleAuthority,
  roles: readonly T[],
) {
  return canManageRoles(authority) ? roles.filter((role) => !role.everyone && role.position < authority.rank) : [];
}
