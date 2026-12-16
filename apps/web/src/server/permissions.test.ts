import assert from "node:assert/strict";
import { test } from "vitest";
import { applyLiveUpdate } from "../account/live-updates.ts";
import {
  ALL_PERMISSIONS,
  canOpenChannelSettings,
  canOpenSpaceSettings,
  channelAccess,
  channelBits,
  EVERYONE_DEFAULT,
  flag,
  has,
  keepPermissions,
  memberColor,
  parseBits,
  PERMISSIONS,
  ROLE_TEMPLATES,
  spaceBits,
  viewerRank,
} from "../spaces/permissions.ts";
import { assignableRoles, canEditRole } from "../spaces/Roles.tsx";
import { auditChange, auditSentence } from "../spaces/AuditLog.tsx";
import type { Role } from "../spaces/client.ts";

test("bits parse as decimal strings past 2^31 and 2^53 - 1 without losing precision", () => {
  // Bit 31 and bit 52 set, plus bit 0.
  const big = (1n << 31n) | (1n << 52n) | 1n;
  assert.equal(parseBits(big.toString()), big);
  assert.equal(parseBits("9007199254740991"), ALL_PERMISSIONS);
  assert.equal(parseBits("18446744073709551615"), (1n << 64n) - 1n);
  // Above 2^53 a Number would round; BigInt keeps the low bits.
  const above = (1n << 60n) | flag("SEND_MESSAGES");
  assert.equal(has(above.toString(), "SEND_MESSAGES"), true);
  assert.equal(has(above.toString(), "VIEW_CHANNEL"), false);
  assert.equal(has("9007199254740991", "MANAGE_EXPRESSIONS"), true);
  for (const bad of [undefined, null, "", "-1", "1.5", "0x10", " 3", 7])
    assert.equal(parseBits(bad), undefined, String(bad));
  assert.equal(has(undefined, "VIEW_CHANNEL"), false);
});

test("every permission in the shared JSON resolves, and templates only name known bits", () => {
  const known = PERMISSIONS.reduce((bits, permission) => bits | flag(permission.key), 0n);
  for (const permission of PERMISSIONS) assert.equal(flag(permission.key), 1n << BigInt(permission.bit));
  for (const template of ROLE_TEMPLATES) assert.equal(BigInt(template.permissions) & ~known, 0n, template.key);
  assert.equal(EVERYONE_DEFAULT & ~known, 0n);
  assert.equal(has(EVERYONE_DEFAULT, "SEND_MESSAGES"), true);
  assert.equal(has(EVERYONE_DEFAULT, "MANAGE_ROLES"), false);
});

test("without bits from the server: the owner holds everything, everyone else @everyone's default", () => {
  const space = { ownerId: "owner" };
  assert.equal(spaceBits(space, "owner"), ALL_PERMISSIONS);
  assert.equal(spaceBits(space, "member"), EVERYONE_DEFAULT);
  assert.equal(spaceBits(space, undefined), EVERYONE_DEFAULT);
  // Bits the server sends win, even for the owner.
  assert.equal(spaceBits({ ownerId: "owner", permissions: "0" }, "owner"), 0n);
  // A channel without bits falls back to the space's.
  assert.equal(channelBits({}, { ownerId: "owner", permissions: "3" }, "member"), 3n);
  assert.equal(channelBits({ permissions: "1" }, { ownerId: "owner" }, "owner"), 1n);
});

test("controls follow the bits: no Send messages means no composer, attach or GIF", () => {
  const readOnly = flag("VIEW_CHANNEL") | flag("ADD_REACTIONS") | flag("ATTACH_FILES") | flag("CONNECT");
  assert.deepEqual(channelAccess(readOnly), {
    send: false,
    attach: false,
    react: true,
    pin: false,
    manageMessages: false,
    connect: true,
    speak: false,
    stream: false,
  });
  const moderator = BigInt(ROLE_TEMPLATES.find((template) => template.key === "moderator")!.permissions);
  assert.equal(channelAccess(moderator | EVERYONE_DEFAULT).manageMessages, true);
  assert.equal(canOpenSpaceSettings(EVERYONE_DEFAULT), false);
  assert.equal(canOpenSpaceSettings(flag("VIEW_AUDIT_LOG")), true);
  assert.equal(canOpenChannelSettings(flag("VIEW_SETTINGS")), true);
  assert.equal(canOpenChannelSettings(flag("CREATE_INVITES")), false);
});

test("a partial update keeps the bits already known", () => {
  const previous = {
    space: { id: "s", permissions: "7" },
    channels: [
      { id: "a", permissions: "1" },
      { id: "b", permissions: "2" },
    ],
  };
  const renamed = { space: { id: "s" }, channels: [{ id: "a" }, { id: "b", permissions: "3" }, { id: "c" }] };
  assert.deepEqual(keepPermissions(renamed, previous), {
    space: { id: "s", permissions: "7" },
    channels: [{ id: "a", permissions: "1" }, { id: "b", permissions: "3" }, { id: "c" }],
  });
  const fresh = { space: { id: "s", permissions: "1" }, channels: [{ id: "a", permissions: "0" }] };
  assert.equal(keepPermissions(fresh, previous), fresh);
  const other: typeof renamed = { space: { id: "t" }, channels: [] };
  assert.equal(keepPermissions(other, previous), other);
});

const role = (id: string, position: number, color: number | null = null, everyone = false): Role => ({
  id,
  name: id,
  color,
  position,
  permissions: "0",
  everyone,
});
const roles = [role("admin", 3, 0xe0645c), role("mod", 2, 0x77a659), role("plain", 1), role("everyone", 0, null, true)];

test("hierarchy: only roles below your highest are editable or assignable; the owner outranks all", () => {
  const manage = flag("MANAGE_ROLES");
  const mod = { bits: manage, rank: viewerRank(false, ["mod"], roles) };
  assert.equal(mod.rank, 2);
  assert.deepEqual(
    roles.filter((item) => canEditRole(mod, item)).map((item) => item.id),
    ["plain", "everyone"],
  );
  assert.deepEqual(
    assignableRoles(mod, roles).map((item) => item.id),
    ["plain"],
  );
  const owner = { bits: ALL_PERMISSIONS, rank: viewerRank(true, [], roles) };
  assert.deepEqual(
    assignableRoles(owner, roles).map((item) => item.id),
    ["admin", "mod", "plain"],
  );
  assert.deepEqual(assignableRoles({ bits: 0n, rank: 3 }, roles), []);
  assert.equal(viewerRank(false, undefined, roles), 0);
});

test("a member's name takes their highest colored role", () => {
  assert.equal(memberColor(["plain", "mod"], roles), "#77a659");
  assert.equal(memberColor(["mod", "admin"], roles), "#e0645c");
  assert.equal(memberColor(["plain"], roles), undefined);
  assert.equal(memberColor(undefined, roles), undefined);
});

test("audit entries read as sentences, with permission changes as labels", () => {
  const entry = {
    id: "1",
    action: "role.update",
    actor: { id: "a", username: "alice", displayName: "Alice" },
    targetId: "r",
    targetName: "Moderator",
    changes: [],
    createdAt: "2026-11-30T12:00:00Z",
  };
  assert.equal(auditSentence(entry), "Alice updated role Moderator");
  assert.equal(
    auditSentence({
      ...entry,
      action: "space.update",
      changes: [{ key: "emojiSharing", old: false, new: true }],
    }),
    "Alice changed Emoji sharing from Off to On",
  );
  assert.equal(
    auditSentence({
      ...entry,
      action: "member.join",
      targetName: "Alice",
      changes: [{ key: "via", old: null, new: "invite" }],
    }),
    "Alice joined the space via invite link",
  );
  assert.equal(
    auditSentence({
      ...entry,
      action: "channel.overwrite",
      targetName: "#general · Moderator",
    }),
    "Alice changed permissions in #general · Moderator",
  );
  assert.equal(
    auditSentence({ ...entry, action: "emoji.create", targetName: "party_parrot" }),
    "Alice added emoji :party_parrot:",
  );
  assert.equal(
    auditChange({ key: "permissions", old: "64", new: flag("PIN_MESSAGES").toString() }),
    "Permissions: added Pin messages; removed Manage messages",
  );
  assert.equal(auditChange({ key: "emojiSharing", old: false, new: true }), "Emoji sharing: Off → On");
  assert.equal(auditChange({ key: "name", old: "Mods", new: "Moderator" }), "Name: Mods → Moderator");
  assert.equal(auditChange({ key: "color", old: null, new: 0x77a659 }), "Color: none → #77a659");
});

test("space.permissions events reload that space; malformed ones are ignored", () => {
  const reloaded: string[] = [];
  const onSpace = () => assert.fail("not a space update");
  applyLiveUpdate({ type: "space.permissions", spaceId: "abcDEF123456" }, onSpace, (id) => reloaded.push(id));
  applyLiveUpdate({ type: "space.permissions" }, onSpace, (id) => reloaded.push(id));
  applyLiveUpdate({ type: "space.permissions", spaceId: 4 }, onSpace, (id) => reloaded.push(id));
  applyLiveUpdate({ type: "space.permissions", spaceId: "abcDEF123456" }, onSpace);
  assert.deepEqual(reloaded, ["abcDEF123456"]);
});
