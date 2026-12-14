/** Disposable UI fixture, on loopback unless CAPER_FIXTURE_HOST names a private-LAN address. Never proxies to Caper or an SFU. */
/* oxlint-disable no-control-regex -- Mirror the API's rejection of control characters in message text. */
import { readFileSync, realpathSync } from "node:fs";
import { createServer } from "node:http";
import { createHash, randomUUID } from "node:crypto";
import { fileURLToPath } from "node:url";

export const fixtureIDs = {
  owner: "owner0000001",
  member: "member000001",
  other: "member000002",
  invitedSpace: "space0000008",
  invitedChannel: "chan00000091",
  invitee: "invitee00001",
  space: "space0000001",
  general: "chan00000001",
  design: "chan00000002",
  private: "chan00000003",
  demoSpace: "demo00000001",
  demo: "demo00000002",
  direct: "dm0000000001",
  selfDirect: "dm0000000002",
  request: "dm0000000003",
  memberDirect: "dm0000000004",
  // Opt-in group DM (control `{ group: {} }`): the owner, Maya and Alex.
  group: "dm0000000005",
  stranger: "stranger0001",
  // Opt-in feedback-team state (`{ feedbackTeam: true }`): a space the owner is
  // not in, whose #plans holds Maya's report, visited without joining.
  visitSpace: "space0000009",
  visitChannel: "chan00000009",
};
const ids = fixtureIDs;
/** Links that get cards, without repeats, skipping any written `<like this>` and
 * Caper message links, which clients draw as cards of the original instead. */
const embedLinks = (text) => [
  ...new Set(
    [...text.matchAll(/(<)?(https?:\/\/[^\s<>]+)(>)?/giu)]
      .filter((m) => !(m[1] && m[3]) && !/^https?:\/\/(?:www\.|staging\.)?caper\.chat\/m\//i.test(m[2]))
      .map((m) => m[2]),
  ),
];
// One `bytes=a-b` range, as storage serves it: native players seek media by
// reading ranges through their loopback proxy.
const sendRange = (request, response, data, contentType) => {
  const range = /^bytes=(\d*)-(\d*)$/.exec(request.headers.range ?? "");
  let [start, end] = [0, data.length - 1];
  if (range && range[1] !== "") {
    start = Number(range[1]);
    if (range[2] !== "") end = Math.min(Number(range[2]), end);
  } else if (range && range[2] !== "") {
    // `bytes=-n`: the last n bytes.
    start = Math.max(0, data.length - Number(range[2]));
  }
  if (range && ((range[1] === "" && range[2] === "") || start > end)) {
    response.writeHead(416, { "content-range": `bytes */${data.length}` });
    return response.end();
  }
  response.writeHead(range ? 206 : 200, {
    "content-type": contentType,
    "content-length": end - start + 1,
    "accept-ranges": "bytes",
    ...(range ? { "content-range": `bytes ${start}-${end}/${data.length}` } : {}),
    "cache-control": "no-store",
    "x-content-type-options": "nosniff",
  });
  return response.end(data.subarray(start, end + 1));
};
const limits = { ownedSpaces: 20, totalSpaces: 100, channelsPerSpace: 100 };
// The API's inline image allowlist; never serve arbitrary image/* (notably SVG).
const imageTypes = ["image/png", "image/jpeg", "image/gif", "image/webp", "image/avif"];
// Disposable, in-memory media only: keep the existing 8 MiB single-PUT ceiling
// even when tests lower multipartPartBytes. Reservations also bound total retention.
const mediaLimits = { file: 8 * 1024 * 1024, preview: 512 * 1024, total: 64 * 1024 * 1024, count: 128 };
const initialAccount = { id: ids.owner, username: "fixture_owner", displayName: "Fixture Owner", avatarId: 0 };
const members = [
  { ...initialAccount, owner: true },
  { id: ids.member, username: "maya", displayName: "Maya", owner: false, avatarId: 31 },
  { id: ids.other, username: "alex", displayName: "Alex", owner: false, avatarId: 799 },
];
// Performance runs (CAPER_BENCH_MESSAGES=N): 45 more members and N generated messages in #general.
const benchCount = Number(process.env.CAPER_BENCH_MESSAGES ?? 0);
const benchFirstNames =
  "Ana Bruno Chen Dalia Emeka Fatima Gus Hana Ivan Jules Kai Lena Mateo Nia Omar Priya Quinn Rosa Sam Tomas Uma Viktor Wren Yuki".split(
    " ",
  );
const benchLastNames = ["Okafor", "Silva", "Nakamura", "Kowalski", "Haddad", "Reyes"];
const benchMembers = Array.from({ length: benchCount > 0 ? 45 : 0 }, (_, i) => ({
  id: `bench${String(i).padStart(7, "0")}`,
  username: `bench_${i}`,
  displayName: `${benchFirstNames[i % benchFirstNames.length]} ${benchLastNames[i % benchLastNames.length]}`,
  owner: false,
  avatarId: (i * 37) % 1000,
  // CAPER_BENCH_AVATAR_GIF=<file>: each bench member's custom picture is that animated GIF.
  ...(process.env.CAPER_BENCH_AVATAR_GIF
    ? {
        avatarAsset: `benchavatar${String(i).padStart(9, "0")}`,
        avatarUrl: `http://${process.env.CAPER_FIXTURE_HOST ?? "127.0.0.1"}:${process.env.CAPER_FIXTURE_PORT ?? 3001}/__fixture/bench-avatar/${i}.gif`,
      }
    : {}),
}));
const accounts = [
  ...members,
  { id: ids.invitee, username: "sam", displayName: "Sam", owner: false, avatarId: 719 },
  ...benchMembers,
];
/** Deterministic (fixed-seed) messages: short to long text, bold/italic, mentions, links, emoji and some reactions. */
function benchMessages(count, people) {
  let seed = 0x9e3779b9;
  const rnd = (n) => {
    seed ^= seed << 13;
    seed >>>= 0;
    seed ^= seed >>> 17;
    seed ^= seed << 5;
    seed >>>= 0;
    return seed % n;
  };
  const words =
    "the voice channel is pretty good today but we should probably ship it after lunch anyone seen my headphones latency feels lower than yesterday release notes look great can you check staging again I think the invite link expired already lol honestly that was fast nice work everyone meeting moved to tomorrow morning coffee first then bugs".split(
      " ",
    );
  const emoji = ["😅", "🎉", "👍", "✨", "🤔", "🚀", "🙌🏽", "☕", "🔥", "💯", "😂"];
  const word = () => words[rnd(words.length)];
  const rows = [];
  let speaker = people[3] ?? people[0];
  let minute = 0;
  for (let i = 0; i < count; i++) {
    if (rnd(100) > 45) speaker = people[rnd(people.length)];
    minute += rnd(100) < 70 ? 1 : 1 + rnd(12);
    const length = [3 + rnd(10), 12 + rnd(25), 40 + rnd(70)][rnd(10) < 5 ? 0 : rnd(10) < 8 ? 1 : 2];
    const parts = [];
    const mentions = [];
    for (let w = 0; w < length; w++) {
      const r = rnd(100);
      if (r < 3) parts.push(`**${word()} ${word()}**`);
      else if (r < 5) parts.push(`*${word()}*`);
      else if (r < 6) {
        const person = people[rnd(people.length)];
        parts.push(`@${person.username}`);
        if (!mentions.some((m) => m.id === person.id))
          mentions.push({ type: "user", id: person.id, username: person.username });
      } else if (r < 7) parts.push(`https://caper.chat/s/${rnd(9000)}`);
      else if (r < 10) parts.push(emoji[rnd(emoji.length)]);
      else parts.push(word());
    }
    const reactions =
      rnd(100) < 12
        ? [...new Set(Array.from({ length: 1 + rnd(3) }, () => emoji[rnd(emoji.length)]))].map((e) => ({
            emoji: e,
            authorIds: people.slice(0, 1 + rnd(8)).map((p) => p.id),
          }))
        : undefined;
    rows.push({
      id: `b${String(i + 1).padStart(14, "0")}`,
      channelId: ids.general,
      seq: String(i + 1),
      author: author(speaker),
      content: { version: 1, type: "text", text: parts.join(" "), ...(mentions.length ? { mentions } : {}) },
      ...(reactions ? { reactions } : {}),
      clientMessageId: `00000000-0000-4000-9000-${String(i + 1).padStart(12, "0")}`,
      createdAt: new Date(Date.UTC(2026, 9, 1, 9, 0) + minute * 60000).toISOString(),
    });
  }
  return rows;
}
// Device bench runs (CAPER_BENCH_FORMATTED_MESSAGES=N): a #bench-formatting channel of N
// long messages dense with bold/italic, links and mentions. Off by default.
const formattedCount = Number(process.env.CAPER_BENCH_FORMATTED_MESSAGES ?? 0);
export const benchFormattingChannel = "chan00000070";
/** Deterministic (fixed-seed) multi-paragraph rows, about 0.5-2.5k characters each. */
function formattedMessages(count, people) {
  let seed = 0x85ebca6b;
  const rnd = (n) => {
    seed ^= seed << 13;
    seed >>>= 0;
    seed ^= seed >>> 17;
    seed ^= seed << 5;
    seed >>>= 0;
    return seed % n;
  };
  const pick = (list) => list[rnd(list.length)];
  const phrases = [
    "the release notes for the voice beta",
    "invite links on narrow screens",
    "history loading when you scroll up quickly",
    "reaction chips that wrap onto a second line",
    "the composer height with the keyboard open",
    "link previews for long documentation pages",
    "unread markers after reconnecting",
    "thread replies that quote a formatted message",
  ];
  const links = [
    () =>
      `https://example.com/docs/${rnd(900)}/release-notes?tab=${pick(["voice", "text", "invites"])}#section-${rnd(40)}`,
    () => `www.example.org/specs/${rnd(500)}`,
    () => `<https://example.net/no-card/${rnd(700)}>`,
    () => `(see https://example.com/wiki/Caper_(app)/${rnd(80)})`,
    () => `https://example.com/a/very/long/path/${"segment-".repeat(1 + rnd(4))}${rnd(10000)}.html.`,
  ];
  const span = () => {
    const r = rnd(10);
    return r < 3
      ? `**${pick(phrases)}**`
      : r < 5
        ? `_${pick(phrases)}_`
        : r < 6
          ? `**${pick(phrases)} _${pick(phrases)}_**`
          : r < 7
            ? `*${pick(phrases)}*`
            : pick(phrases);
  };
  return Array.from({ length: count }, (_, i) => {
    const speaker = people[rnd(people.length)];
    const mentions = [];
    const paragraphs = Array.from({ length: 2 + rnd(3) }, () =>
      Array.from({ length: 2 + rnd(3) }, () => {
        let sentence = `${span()} ${pick(links)()} and ${span()}`;
        if (rnd(4) === 0) {
          const person = people[rnd(people.length)];
          sentence += ` @${person.username}`;
          if (!mentions.some((m) => m.id === person.id))
            mentions.push({ type: "user", id: person.id, username: person.username });
        }
        return `${sentence} ${pick(["🎉", "👍", "🚀", "🤔", "✨"])}`;
      }).join(". "),
    );
    return {
      id: `f${String(i + 1).padStart(14, "0")}`,
      channelId: benchFormattingChannel,
      seq: String(i + 1),
      author: author(speaker),
      content: { version: 1, type: "text", text: paragraphs.join("\n\n"), ...(mentions.length ? { mentions } : {}) },
      clientMessageId: `00000000-0000-4000-a000-${String(i + 1).padStart(12, "0")}`,
      createdAt: new Date(Date.UTC(2026, 9, 2, 9, 0) + i * 7 * 60000).toISOString(),
    };
  });
}
// Shares no space with the owner, so a DM with Jordan is a message request.
const stranger = { id: ids.stranger, username: "jordan", displayName: "Jordan", avatarId: 412 };
const author = (member) => ({
  id: member.id,
  name: member.displayName,
  isGuest: false,
  avatarId: member.avatarId,
  ...(member.admin ? { admin: true } : {}),
  ...(member.avatarAsset ? { avatarAsset: member.avatarAsset, avatarUrl: member.avatarUrl } : {}),
});
const demoSpace = { id: ids.demoSpace, name: "Caper", ownerId: ids.owner, demo: true };
const demoChannel = { id: ids.demo, spaceId: ids.demoSpace, name: "general", private: false };
const clone = (value) => structuredClone(value);
const voiceTranscriptDelayMs = Number(process.env.CAPER_FIXTURE_TRANSCRIPT_MS ?? 1500);
const fixtureTranscript =
  "TEST FIXTURE transcript. Yo, what's going on? Just checking in about Saturday: are we still meeting at the park around noon, or did that move to the afternoon? Let me know when you get a chance and I'll bring snacks and the speaker.";

function historyWindow(messages, url) {
  const before = url.searchParams.get("before"),
    after = url.searchParams.get("after"),
    around = url.searchParams.get("around");
  if (
    [before, after, around].filter((value) => value !== null).length > 1 ||
    [before, after].some((value) => value !== null && !/^(0|[1-9]\d*)$/.test(value))
  )
    return { status: 400, error: "invalid history anchor" };
  if (around !== null) {
    const index = messages.findIndex((message) => message.id === around);
    if (index < 0) return { status: 404, error: "Message not found." };
    return {
      messages: messages.slice(Math.max(0, index - 30), index + 31),
      hasMore: index > 30,
      hasNewer: index + 31 < messages.length,
    };
  }
  const rows = messages.filter(
    (message) =>
      (before === null || BigInt(message.seq) < BigInt(before)) &&
      (after === null || BigInt(message.seq) > BigInt(after)),
  );
  return {
    messages: after === null ? rows.slice(-50) : rows.slice(0, 50),
    hasMore: after === null && rows.length > 50,
    hasNewer: after !== null && rows.length > 50,
  };
}

function initialState(formatted = 0) {
  const account = clone(initialAccount);
  const space = { id: ids.space, name: "Fixture Studio", ownerId: ids.owner };
  const channels = ["general", "design", "planning"].map((name, index) => ({
    id: [ids.general, ids.design, ids.private][index],
    spaceId: space.id,
    name,
    private: index === 2,
  }));
  if (formatted > 0)
    channels.push({ id: benchFormattingChannel, spaceId: space.id, name: "bench-formatting", private: false });
  const messages = new Map(
    [demoChannel, ...channels].map((channel) => [
      channel.id,
      [
        ["TEST FIXTURE — local sample data, not a live conversation.", members[0]],
        ["The same conversation should feel familiar on every platform.", members[1]],
        ["Keep the space rail, channel list, and audio controls in their usual places.", members[1]],
        [
          "Agreed, @fixture_owner. Let’s check the narrow layout and the management dialogs too.",
          members[2],
          [{ type: "user", id: ids.owner, username: initialAccount.username }],
        ],
      ].map(([text, member, mentions], index) => ({
        // Same shape as the API's message IDs (15 ASCII alphanumerics); native
        // clients refuse to build reaction paths for anything else.
        id: `${channel.id}m${String(index + 1).padStart(2, "0")}`,
        channelId: channel.id,
        seq: String(index + 1),
        author: author(member),
        content: { version: 1, type: "text", text, ...(mentions ? { mentions } : {}) },
        clientMessageId: `00000000-0000-4000-8000-00000000000${index + 1}`,
        createdAt: `2026-09-23T09:${40 + index}:00.000Z`,
      })),
    ]),
  );
  const spaceMembers = clone([...members, ...benchMembers]);
  if (benchCount > 0) messages.set(ids.general, benchMessages(benchCount, spaceMembers));
  if (formatted > 0) messages.set(benchFormattingChannel, formattedMessages(formatted, spaceMembers));
  return {
    spaces: [{ space, channels, members: spaceMembers }],
    messages,
    directs: [],
    // Group DMs, like apps/api/src/direct/groups.rs: members in join order.
    groups: [],
    blocks: [],
    dmPolicy: "anyone",
    createdEvents: new Map(
      [...messages].map(([channelId, rows]) => [
        channelId,
        rows.map((message) => ({ type: "message.created", channelId, seq: message.seq, message: clone(message) })),
      ]),
    ),
    reactionEvents: new Map(),
    callEvents: new Map(),
    pinEvents: new Map(),
    forwardEvents: new Map(),
    forwardSources: new Map(),
    editEvents: new Map(),
    attachmentEvents: new Map(),
    versions: new Map(),
    invitations: new Map(),
    inviteLinks: new Map(),
    channelInvitations: new Map(),
    joins: new Map(
      channels.map((channel) => [
        channel.id,
        channel.private ? [ids.owner, ids.member] : spaceMembers.map((member) => member.id),
      ]),
    ),
    grants: new Map([[ids.private, [ids.owner, ids.member]]]),
    failures: [],
    challenges: new Map(),
    account,
    typingStatus: { emojis: [], verb: null },
    profileAccounts: new Map(
      accounts.filter((person) => person.id !== ids.owner).map((person) => [person.id, clone(person)]),
    ),
    chatSessions: new Map(),
    sendKeys: new Map(),
    uploadsEnabled: false,
    assets: new Map(),
    // Like the API: files over one part go up in parts when the client asks.
    multipartPartBytes: 64 * 1024 * 1024,
    // Part numbers whose next PUT fails once (with 500), like a dropped storage request.
    failParts: [],
    typingRevision: 0,
    media: new Map([
      [
        ids.design,
        {
          type: "snapshot",
          revision: 1,
          sessionStartedAt: Date.now() - 1_701_000,
          participants: [
            { id: "fixture-voice-maya", name: "TEST FIXTURE Maya", muted: false, deafened: false, avatarId: 31 },
            { id: "fixture-voice-alex", name: "TEST FIXTURE Alex", muted: true, deafened: false, avatarId: 799 },
          ],
        },
      ],
    ]),
    mediaDenied: new Set(),
    // Push and notification settings, like apps/api/src/push.rs. Platforms are
    // advertised only through the control route.
    pushPlatforms: [],
    pushDevices: [],
    pushRequests: [],
    notificationSettings: new Map(),
    notificationOverrides: new Map(),
    // Synced composer drafts per account (apps/api/src/drafts.rs): user ID →
    // Map of "<channel> <root>" → { channelId, threadRootId, text, updatedAt }.
    drafts: new Map(),
    // The owner's notifications inbox (GET /api/notifications/inbox), newest first.
    inbox: [
      {
        id: "inbox0000002",
        kind: "mention",
        actorId: ids.other,
        actorName: "Alex",
        avatarId: 799,
        body: "Agreed, @fixture_owner. Let’s check the narrow layout and the management dialogs too.",
        createdAt: "2026-09-23T09:43:00.000Z",
        unread: true,
        spaceId: ids.space,
        spaceName: "Fixture Studio",
        channelId: ids.general,
        channelName: "general",
        messageId: `${ids.general}m04`,
      },
      {
        id: "inbox0000001",
        kind: "reaction",
        actorId: ids.member,
        actorName: "Maya",
        avatarId: 31,
        body: "TEST FIXTURE — local sample data, not a live conversation.",
        emoji: "🎉",
        createdAt: "2026-09-23T09:41:00.000Z",
        unread: true,
        spaceId: ids.space,
        spaceName: "Fixture Studio",
        channelId: ids.general,
        channelName: "general",
        messageId: `${ids.general}m01`,
      },
    ],
    notificationEvents: [],
    releaseHighlights: null,
    releaseHighlightsDelay: 0,
  };
}

const pushPlatformNames = ["apns", "apnsSandbox", "fcm", "webPush"];
const notificationLevels = ["all", "mentions", "nothing"];
const visibleAscii = (value, max) => typeof value === "string" && new RegExp(`^[\\x21-\\x7e]{1,${max}}$`).test(value);
// Same shapes as push::device_input: APNs tokens are hex, FCM tokens are opaque.
function pushDeviceProblem(body, platforms) {
  if (!platforms.includes(body?.platform)) return "push platform unavailable";
  const valid =
    body.platform === "fcm"
      ? visibleAscii(body.token, 4096)
      : body.platform === "webPush"
        ? visibleAscii(body.token, 2048) && body.token.startsWith("https://")
        : /^[0-9a-fA-F]{64,200}$/.test(body.token ?? "");
  if (!valid) return "invalid push token";
  if (body.platform === "webPush" && !(visibleAscii(body.keys?.p256dh, 128) && visibleAscii(body.keys?.auth, 128)))
    return "invalid push keys";
  if (body.appId !== undefined && body.appId !== null && !visibleAscii(body.appId, 255)) return "invalid app id";
  return undefined;
}
const rfc3339 = /^\d{4}-\d{2}-\d{2}[Tt]\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:[Zz]|[+-]\d{2}:\d{2})$/;
// Preserve sub-millisecond ordering in the API's (created_at, id) cursor.
function inboxTime(value) {
  if (typeof value !== "string" || !rfc3339.test(value) || !Number.isFinite(Date.parse(value))) return undefined;
  // Date.parse normalizes impossible dates and 24:00; chrono rejects them.
  const day = value.slice(0, 10);
  if (Number(value.slice(11, 13)) > 23 || new Date(`${day}T00:00:00Z`).toISOString().slice(0, 10) !== day)
    return undefined;
  const fraction = value.match(/\.(\d+)/)?.[1] ?? "";
  return BigInt(Math.floor(Date.parse(value) / 1000)) * 1_000_000_000n + BigInt(fraction.padEnd(9, "0").slice(0, 9));
}

function validActivityInbox(items) {
  const strings = [
    "emoji",
    "spaceId",
    "spaceName",
    "channelId",
    "channelName",
    "conversationId",
    "messageId",
    "threadRootId",
  ];
  const required = ["id", "kind", "createdAt", "unread", "actorId", "actorName", "body"];
  const kinds = ["message", "mention", "reply", "reaction", "space.invitation", "channel.invitation", "direct.request"];
  return (
    Array.isArray(items) &&
    items.every((item) => {
      if (
        !item ||
        typeof item !== "object" ||
        Array.isArray(item) ||
        Object.keys(item).some((key) => ![...required, ...strings, "avatarId"].includes(key)) ||
        !visibleAscii(item.id, 200) ||
        !visibleAscii(item.actorId, 200) ||
        !kinds.includes(item.kind) ||
        inboxTime(item.createdAt) === undefined ||
        typeof item.unread !== "boolean" ||
        typeof item.actorName !== "string" ||
        !item.actorName ||
        typeof item.body !== "string" ||
        [...item.body].length > 280 ||
        (item.avatarId != null && (!Number.isInteger(item.avatarId) || item.avatarId < 0)) ||
        strings.some((key) => item[key] != null && (typeof item[key] !== "string" || !item[key]))
      )
        return false;
      if (item.kind === "space.invitation")
        return (
          !!item.spaceId &&
          !item.channelId &&
          !item.conversationId &&
          !item.messageId &&
          !item.threadRootId &&
          !item.emoji
        );
      if (item.kind === "channel.invitation")
        return (
          !!item.spaceId &&
          !!item.channelId &&
          !item.conversationId &&
          !item.messageId &&
          !item.threadRootId &&
          !item.emoji
        );
      if (item.kind === "direct.request")
        return (
          !!item.conversationId &&
          !item.spaceId &&
          !item.channelId &&
          !item.messageId &&
          !item.threadRootId &&
          !item.emoji
        );
      return (
        !!item.messageId &&
        (item.spaceId ? !!item.channelId && !item.conversationId : !!item.conversationId && !item.channelId) &&
        (item.kind !== "reply" || !!item.threadRootId) &&
        (item.kind === "reaction" ? !!item.emoji : !item.emoji)
      );
    }) &&
    new Set(items.map((item) => item.id)).size === items.length
  );
}

const yearMs = 365 * 24 * 60 * 60 * 1000;
// Mutes read as null once they expire; stored times are whole UTC seconds.
const activeMute = (mutedUntil) =>
  mutedUntil === "forever" || (mutedUntil && Date.parse(mutedUntil) > Date.now()) ? mutedUntil : null;
// A mute's or Do Not Disturb's end: null, "forever", or a time within the next
// year as whole UTC seconds. undefined when invalid.
const untilValue = (value) => {
  if (value === null || value === "forever") return value;
  const at = typeof value === "string" && rfc3339.test(value) ? Date.parse(value) : NaN;
  if (!(at > Date.now() && at <= Date.now() + yearMs)) return undefined;
  return new Date(Math.floor(at / 1000) * 1000).toISOString().replace(".000Z", "Z");
};
// Same rules and messages as push::settings::OverrideInput. Missing keys keep the field.
// Only spaces take voiceStarted and hideMutedChannels (a boolean, or null to reset); channels and DMs refuse them.
function overrideChanges(body, direct, space) {
  if (!body || typeof body !== "object" || Array.isArray(body)) return { error: "invalid notification settings" };
  if (Object.keys(body).some((key) => !["level", "mutedUntil", "voiceStarted", "hideMutedChannels"].includes(key)))
    return { error: "invalid notification settings" };
  for (const key of ["voiceStarted", "hideMutedChannels"])
    if (key in body && body[key] !== null && typeof body[key] !== "boolean")
      return { error: "invalid notification settings" };
  const changes = {};
  if ("level" in body) {
    if (!(direct ? [null, "nothing"] : [null, ...notificationLevels]).includes(body.level))
      return { error: direct ? "level must be nothing or null" : "level must be all, mentions, nothing or null" };
    changes.level = body.level;
  }
  if ("mutedUntil" in body) {
    const value = untilValue(body.mutedUntil);
    if (value === undefined) return { error: "mutedUntil must be forever or a time within the next year" };
    changes.mutedUntil = value;
  }
  for (const key of ["voiceStarted", "hideMutedChannels"])
    if (key in body) {
      if (!space) return { error: "invalid notification settings" };
      changes[key] = body[key];
    }
  return { changes };
}

function socketFrame(value, opcode = 1) {
  const body = Buffer.isBuffer(value) ? value : Buffer.from(JSON.stringify(value));
  const header = Buffer.alloc(body.length < 126 ? 2 : 4);
  header[0] = 0x80 | opcode;
  header[1] = body.length < 126 ? body.length : 126;
  if (body.length >= 126) header.writeUInt16BE(body.length, 2);
  return Buffer.concat([header, body]);
}

/**
 * Where the fixture listens and the origin its absolute URLs use. Loopback by
 * default; a private-LAN IPv4 address (10/8, 172.16/12, 192.168/16) only when
 * explicitly configured, for the bench apps on a physical iPhone.
 */
export function fixtureHost(value = "127.0.0.1") {
  const octets = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(value)?.slice(1);
  const valid = octets?.every((octet) => (octet === "0" || !octet.startsWith("0")) && Number(octet) <= 255);
  const [a, b] = (octets ?? []).map(Number);
  if (valid && (a === 127 || a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168))) return value;
  throw new Error(`TEST FIXTURE: ${value} is not a loopback or private-LAN IPv4 address`);
}

export async function startFixture({
  port = 3001,
  gatewayPort = 3002,
  host = "127.0.0.1",
  formatted = formattedCount,
} = {}) {
  host = fixtureHost(host);
  const advertised = (localPort) => `http://${host}:${localPort}`;
  let state = initialState(formatted);
  const sockets = new Set();
  let holdSends = false;
  const heldSends = new Set();
  // Thread replies stay loading, for loading-state captures.
  let holdThreads = false;
  const heldThreads = new Set();
  // A conversation's first page stays loading, for the channel skeleton.
  let holdHistory = false;
  const heldHistory = new Set();
  let holdUploads = false;
  const heldUploads = new Set();
  let holdAvatarRegeneration = false;
  const heldAvatarRegenerations = new Set();
  let holdChannelLeaves = false;
  const heldChannelLeaves = new Set();
  const identity = (request) =>
    request.headers.authorization === "Bearer fixture-owner-token" ||
    /(?:^|;\s*)caper_fixture=owner(?:;|$)/.test(request.headers.cookie ?? "")
      ? state.account
      : request.headers.authorization === "Bearer fixture-member-token"
        ? state.profileAccounts.get(ids.member)
        : request.headers.authorization === "Bearer fixture-other-token" ||
            /(?:^|;\s*)caper_fixture=other(?:;|$)/.test(request.headers.cookie ?? "")
          ? state.profileAccounts.get(ids.other)
          : undefined;
  const groupTitle = (group, viewer) =>
    group.name ??
    (group.members
      .filter((member) => member.id !== viewer)
      .map((member) => member.displayName)
      .join(", ") ||
      "Empty group");
  const channelFor = (id) =>
    id === ids.demo
      ? demoChannel
      : state.groups.some((group) => group.id === id)
        ? {
            id,
            spaceId: "",
            name: groupTitle(
              state.groups.find((group) => group.id === id),
              ids.owner,
            ),
            private: true,
            direct: true,
            group: true,
          }
        : state.directs.some((conversation) => conversation.id === id)
          ? {
              id,
              spaceId: "",
              name: state.directs.find((conversation) => conversation.id === id).peer.displayName,
              private: true,
              direct: true,
            }
          : state.spaces.flatMap((detail) => detail.channels).find((channel) => channel.id === id);
  const spaceFor = (id) =>
    id === ""
      ? { id: "", name: "Direct messages" }
      : id === ids.demoSpace
        ? demoSpace
        : state.spaces.find((detail) => detail.space.id === id)?.space;
  const visiting = (channel, user) =>
    !!user?.feedbackTeam && channel?.spaceId === ids.visitSpace && !canRead(channel, user, false);
  const canRead = (channel, user, visits = true) =>
    channel?.id === ids.demo ||
    (visits && !!user?.feedbackTeam && channel?.spaceId === ids.visitSpace) ||
    (!!user &&
      (channel?.group
        ? state.groups.some((group) => group.id === channel.id && group.members.some((member) => member.id === user.id))
        : channel?.direct
          ? user.id === state.account.id && state.directs.some((conversation) => conversation.id === channel.id)
          : state.spaces.some(
              (detail) =>
                detail.space.id === channel?.spaceId &&
                detail.members.some((member) => member.id === user.id) &&
                (!channel.private ||
                  detail.space.ownerId === user.id ||
                  (state.grants.get(channel.id) ?? []).includes(user.id)),
            )));
  // Rows are an owner-scoped snapshot of eligible activity, not a second SQL
  // source generator. Recheck live access for both listing and acknowledgement.
  const inboxFor = (user) =>
    user.id !== ids.owner
      ? []
      : state.inbox.filter((item) => {
          if (item.actorId === user.id || state.blocks.includes(item.actorId)) return false;
          const detail = state.spaces.find((entry) => entry.space.id === item.spaceId);
          const member = detail?.members.some((member) => member.id === user.id);
          if (item.kind === "space.invitation")
            return !!detail && !member && state.invitations.get(`${item.spaceId}:${user.id}`)?.status === "pending";
          const channel = channelFor(item.channelId ?? item.conversationId);
          if (item.kind === "channel.invitation")
            return (
              !!member &&
              channel?.spaceId === item.spaceId &&
              channel.private &&
              detail.space.ownerId !== user.id &&
              !(state.grants.get(channel.id) ?? []).includes(user.id) &&
              state.channelInvitations.get(`${channel.id}:${user.id}`)?.status === "pending"
            );
          const direct = state.directs.find((entry) => entry.id === item.conversationId);
          if (direct?.declined || (direct && state.blocks.includes(direct.peer.id))) return false;
          if (item.kind === "direct.request") return direct?.status === "incoming";
          if (!channel || channel.id === ids.demo || !canRead(channel, user, false)) return false;
          if (direct ? direct.status !== "accepted" : channel.spaceId !== item.spaceId) return false;
          if (state.messages.get(channel.id)?.find((message) => message.id === item.messageId)?.deletedAt) return false;
          const muted = (state.notificationOverrides.get(user.id) ?? []).some(
            (entry) =>
              activeMute(entry.mutedUntil) &&
              (entry.conversationId === channel.id ||
                entry.channelId === channel.id ||
                (entry.spaceId === item.spaceId && !entry.channelId && !!item.spaceId)),
          );
          return !muted || item.kind === "mention";
        });
  // Same @mention grammar and rules as apps/api/src/mentions.rs and chat::with_mentions:
  // any existing account is tagged, in channels and DMs; specials only outside DMs.
  const mentionsFor = (channel, text) => {
    const tagged = [state.account, ...accounts.slice(1), ...state.directs.map((conversation) => conversation.peer)];
    const found = [],
      names = new Set(),
      chars = [...text];
    let previous;
    for (let index = 0; index < chars.length; index++) {
      const starts = chars[index] === "@" && (previous === undefined || /[\s([{]/u.test(previous));
      previous = chars[index];
      if (!starts) continue;
      let name = "";
      while (/^[A-Za-z0-9_]$/.test(chars[index + 1] ?? "")) {
        name += chars[++index];
        previous = chars[index];
      }
      name = name.toLowerCase();
      if (name.length > 32) continue;
      if (name === "everyone" || name === "here") {
        if (!channel.direct && !found.some((entry) => entry.type === name)) found.push({ type: name });
      } else if (name.length >= 3 && !names.has(name) && names.size < 20) {
        names.add(name);
        const member = tagged.find((candidate) => candidate?.username === name);
        if (member) found.push({ type: "user", id: member.id, username: member.username });
      }
    }
    return found;
  };
  // The Caper team replies in a visited conversation as themselves.
  const canParticipate = (channel, user) =>
    canRead(channel, user) &&
    (channel.direct ||
      channel.id === ids.demo ||
      visiting(channel, user) ||
      (state.joins.get(channel.id) ?? []).includes(user.id));
  const channelDTO = (channel, user) => ({
    ...channel,
    joined: !!channel.direct || channel.id === ids.demo || (state.joins.get(channel.id) ?? []).includes(user?.id),
  });
  const broadcast = (kind, channelId, event) => {
    for (const client of sockets)
      for (const [id, sub] of client.subscriptions) {
        if (sub.kind === kind && (sub.channelId ?? ids.demo) === channelId) client.send({ type: "event", id, event });
      }
  };
  // One synchronous commit, then one live event. Staged completion never calls this.
  const commitProfile = (account) => {
    if (account.id === ids.owner) state.account = account;
    else state.profileAccounts.set(account.id, account);
    for (const detail of state.spaces) {
      const member = detail.members.find((person) => person.id === account.id);
      if (member) Object.assign(member, account);
    }
    for (const sessionAuthor of state.chatSessions.values())
      if (sessionAuthor.id === account.id)
        Object.assign(sessionAuthor, author(account), {
          avatarAsset: account.avatarAsset ?? null,
          avatarUrl: account.avatarUrl ?? null,
        });
    for (const client of sockets) {
      const visible =
        client.userId === account.id ||
        state.spaces.some(
          (detail) =>
            detail.members.some((person) => person.id === account.id) &&
            detail.members.some((person) => person.id === client.userId),
        ) ||
        state.directs.some(
          ({ peer }) => [ids.owner, peer.id].includes(account.id) && [ids.owner, peer.id].includes(client.userId),
        );
      if (!visible) continue;
      for (const [id, sub] of client.subscriptions)
        if (sub.kind === "profiles")
          client.send({ type: "event", id, event: { type: "profile.updated", person: account } });
    }
    return account;
  };
  const channelEvents = (channelId) =>
    [
      ...(state.createdEvents.get(channelId) ?? []),
      ...(state.reactionEvents.get(channelId) ?? []),
      ...(state.pinEvents.get(channelId) ?? []),
      ...(state.forwardEvents.get(channelId) ?? []),
      ...(state.editEvents.get(channelId) ?? []),
      ...(state.attachmentEvents.get(channelId) ?? []),
      ...(state.callEvents.get(channelId) ?? []),
    ].sort((a, b) => (BigInt(a.seq) < BigInt(b.seq) ? -1 : 1));
  const channelHead = (channelId) => channelEvents(channelId).at(-1)?.seq ?? "0";
  const groupDTO = (group, viewer) => ({
    id: group.id,
    group: {
      name: group.name,
      title: groupTitle(group, viewer),
      ownerId: group.ownerId,
      members: clone(group.members),
    },
    lastSeq: channelHead(group.id),
    readSeq: group.readSeq,
    status: "accepted",
    blocked: false,
    unreadCount: (state.messages.get(group.id) ?? []).filter(
      (message) =>
        !message.deletedAt &&
        message.author.id !== viewer &&
        !state.blocks.includes(message.author.id) &&
        (!message.threadRootId || message.broadcast) &&
        BigInt(message.seq) > BigInt(group.readSeq),
    ).length,
  });
  const directDTO = ({ declined: _declined, ...conversation }) => ({
    ...conversation,
    status: conversation.status ?? "accepted",
    blocked: state.blocks.includes(conversation.peer.id),
    lastSeq: channelHead(conversation.id),
    unreadCount:
      (conversation.status ?? "accepted") !== "accepted" || state.blocks.includes(conversation.peer.id)
        ? 0
        : (state.messages.get(conversation.id) ?? []).filter(
            (message) =>
              !message.deletedAt &&
              message.author.id !== state.account.id &&
              (!message.threadRootId || message.broadcast) &&
              BigInt(message.seq) > BigInt(conversation.readSeq),
          ).length,
  });
  const messageFor = (id) => [...state.messages.values()].flat().find((message) => message.id === id);
  const sharedMessage = (message) => {
    const shared = clone(message);
    if (shared.threadRootId) delete shared.thread;
    for (const key of ["threadRootId", "broadcast", "pin", "pinSeq", "forward", "forwardSeq", "replyTo"])
      delete shared[key];
    return shared;
  };
  const snapshot = (source) => ({
    message: source && !source.deletedAt ? sharedMessage(source) : null,
    seq: source && !source.deletedAt ? channelHead(source.channelId) : "0",
  });
  const projectForwards = (changed) => {
    for (const [wrapperId, sourceId] of state.forwardSources) {
      if (sourceId !== changed.id && sourceId !== changed.threadRootId) continue;
      const wrapper = messageFor(wrapperId);
      if (wrapper.deletedAt) continue;
      wrapper.forward = snapshot(messageFor(sourceId));
      wrapper.forwardSeq = String(BigInt(channelHead(wrapper.channelId)) + 1n);
      const event = {
        type: "message.forward",
        schemaVersion: 1,
        channelId: wrapper.channelId,
        seq: wrapper.forwardSeq,
        message: clone(wrapper),
      };
      state.forwardEvents.set(wrapper.channelId, [...(state.forwardEvents.get(wrapper.channelId) ?? []), event]);
      broadcast("chat", wrapper.channelId, event);
    }
  };
  // TEST FIXTURE transcription: a voice message's transcript lands a moment
  // after it is sent, as a sequenced message.attachments event like the API's.
  const transcribe = (message) => {
    if (!message.content.attachments?.some((attachment) => attachment.voice)) return;
    setTimeout(() => {
      const current = state.messages.get(message.channelId)?.find((row) => row.id === message.id);
      if (!current || current.deletedAt) return;
      current.content.attachments = current.content.attachments.map((attachment) =>
        attachment.voice && attachment.transcript?.status === "pending"
          ? { ...attachment, transcript: { status: "ready", text: fixtureTranscript } }
          : attachment,
      );
      current.attachmentsSeq = String(BigInt(channelHead(current.channelId)) + 1n);
      const event = {
        type: "message.attachments",
        schemaVersion: 1,
        channelId: current.channelId,
        seq: current.attachmentsSeq,
        messageId: current.id,
        attachments: clone(current.content.attachments),
      };
      state.attachmentEvents.set(current.channelId, [...(state.attachmentEvents.get(current.channelId) ?? []), event]);
      broadcast("chat", current.channelId, event);
    }, voiceTranscriptDelayMs);
  };
  // Like the API, cards arrive after the send, as an unsequenced event that
  // replays and history also carry. Cards are local; nothing is fetched.
  const unfurl = (message) => {
    const links = message.content.suppressEmbeds ? [] : embedLinks(message.content.text).slice(0, 5);
    if (!links.length) return;
    setTimeout(() => {
      const embeds = links.map(fixtureEmbed);
      message.content.embeds = embeds;
      for (const event of state.createdEvents.get(message.channelId) ?? [])
        if (event.message.id === message.id) event.message.content.embeds = clone(embeds);
      broadcast("chat", message.channelId, {
        type: "message.embeds",
        schemaVersion: 1,
        channelId: message.channelId,
        messageId: message.id,
        revision: message.revision ?? 1,
        embeds: clone(embeds),
      });
    }, 600);
  };
  // A YouTube link unfurls to a player card whose `play` page is Caper's
  // embed host; debug native builds with CAPER_DEV_PLAY_ORIGIN set to this
  // fixture load the stand-in page served at /play/ below.
  const fixturePlayer = (url) => {
    const parsed = new URL(url);
    const id = /(^|\.)youtube\.com$/.test(parsed.hostname)
      ? parsed.searchParams.get("v")
      : parsed.hostname === "youtu.be"
        ? parsed.pathname.slice(1)
        : null;
    if (!id || !/^[A-Za-z0-9_-]{6,20}$/.test(id)) return null;
    return {
      version: 1,
      url,
      site: { name: "YouTube", domain: parsed.hostname },
      blocks: [
        { type: "title", text: `TEST FIXTURE video ${id}`, url },
        {
          type: "player",
          provider: "youtube",
          id,
          play: `https://embed.caper.chat/play/youtube/${id}`,
          poster: `${advertised(port)}/__fixture/embed.svg`,
          width: 480,
          height: 270,
        },
      ],
    };
  };
  // A link ending in .mp4 unfurls to a direct video card. Its clip comes from
  // CAPER_FIXTURE_EMBED_VIDEO (the fixture never encodes video itself) and is
  // served at /__fixture/embed.mp4.
  const fixtureVideo = (url) =>
    /\.mp4$/i.test(new URL(url).pathname)
      ? {
          version: 1,
          url,
          site: { name: "Fixture Site", domain: new URL(url).hostname },
          blocks: [
            { type: "title", text: `TEST FIXTURE clip ${new URL(url).pathname}`, url },
            {
              type: "video",
              url: `${advertised(port)}/__fixture/embed.mp4`,
              poster: `${advertised(port)}/__fixture/embed.svg`,
              width: 640,
              height: 480,
              durationMs: 4200,
              gif: false,
            },
          ],
        }
      : null;
  const fixtureEmbed = (url) =>
    fixturePlayer(url) ??
    fixtureVideo(url) ?? {
      version: 1,
      url,
      site: { name: "Fixture Site", domain: new URL(url).hostname },
      blocks: [
        { type: "title", text: `TEST FIXTURE card for ${new URL(url).pathname}`, url },
        { type: "text", text: "A local link preview. Nothing was fetched from the web." },
        {
          type: "images",
          thumbnail: true,
          items: [{ url: `${advertised(port)}/__fixture/embed.svg`, width: 160, height: 160 }],
        },
      ],
    };
  const created = (message) => {
    const event = { type: "message.created", channelId: message.channelId, seq: message.seq, message: clone(message) };
    state.createdEvents.set(message.channelId, [...(state.createdEvents.get(message.channelId) ?? []), event]);
    broadcast("chat", message.channelId, event);
  };
  const edit = (message, text) => {
    if (message.content.text === text) return message;
    const versions = state.versions.get(message.id) ?? [
      { revision: 1, content: clone(message.content), createdAt: message.createdAt },
    ];
    message.editSeq = String(BigInt(channelHead(message.channelId)) + 1n);
    message.revision = (message.revision ?? 1) + 1;
    message.editedAt = new Date().toISOString();
    // Edits re-resolve @mentions like chat::editing.
    const mentions = mentionsFor(channelFor(message.channelId), text);
    message.content = {
      version: 1,
      type: "text",
      text,
      ...(message.content.attachments ? { attachments: message.content.attachments } : {}),
      ...(message.content.gif ? { gif: message.content.gif } : {}),
      ...(mentions.length ? { mentions } : {}),
    };
    versions.push({ revision: message.revision, content: clone(message.content), createdAt: message.editedAt });
    state.versions.set(message.id, versions);
    const event = {
      type: "message.edited",
      schemaVersion: 1,
      channelId: message.channelId,
      seq: message.editSeq,
      message: clone(message),
    };
    state.editEvents.set(message.channelId, [...(state.editEvents.get(message.channelId) ?? []), event]);
    broadcast("chat", message.channelId, event);
    projectForwards(message);
    return message;
  };
  // Like chat::deletion: a tombstone delivered as an edit, then an unpin.
  const remove = (channel, message, who) => {
    if (message.deletedAt) return message;
    const versions = state.versions.get(message.id) ?? [
      { revision: 1, content: clone(message.content), createdAt: message.createdAt },
    ];
    state.versions.set(message.id, versions);
    const now = new Date().toISOString();
    message.editSeq = String(BigInt(channelHead(message.channelId)) + 1n);
    message.attachmentsSeq = message.editSeq;
    message.revision = (message.revision ?? 1) + 1;
    message.editedAt = now;
    message.deletedAt = now;
    message.content = { version: 1, type: "text", text: "" };
    if (message.forward) {
      message.forward = { message: null, seq: "0" };
      message.forwardSeq = message.editSeq;
    }
    // Like deletion::persist_delete, old replay rows must not restore a
    // deleted wrapper's grant or a deleted original's shared content.
    for (const channelId of state.messages.keys())
      for (const event of channelEvents(channelId)) {
        if (event.message?.id === message.id) {
          event.message.content = clone(message.content);
          if (message.forward) event.message.forward = { message: null, seq: "0" };
        }
        if (state.forwardSources.get(event.message?.id) === message.id)
          event.message.forward = { message: null, seq: "0" };
      }
    for (const reply of state.messages.get(channel.id) ?? [])
      if (reply.replyTo?.id === message.id) {
        delete reply.replyTo.fullText;
        delete reply.replyTo.attachments;
        Object.assign(reply.replyTo, { text: "", hasAttachments: false, deleted: true });
      }
    const event = {
      type: "message.edited",
      schemaVersion: 1,
      channelId: message.channelId,
      seq: message.editSeq,
      message: clone(message),
    };
    state.editEvents.set(message.channelId, [...(state.editEvents.get(message.channelId) ?? []), event]);
    broadcast("chat", message.channelId, event);
    projectForwards(message);
    if (message.pin) pin(channel.id, message, who, false);
    return message;
  };
  const react = (channelId, message, emoji, userId, active) => {
    const reactions = message.reactions ?? [];
    const own = reactions.find((reaction) => reaction.emoji === emoji)?.authorIds.includes(userId) ?? false;
    if (own !== active) {
      const reaction = reactions.find((reaction) => reaction.emoji === emoji) ?? { emoji, authorIds: [] };
      if (!reactions.includes(reaction)) reactions.push(reaction);
      reaction.authorIds = active ? [...reaction.authorIds, userId] : reaction.authorIds.filter((id) => id !== userId);
      message.reactions = reactions.filter((reaction) => reaction.authorIds.length);
      message.reactionSeq = String(BigInt(channelHead(channelId)) + 1n);
      const event = {
        type: "message.reactions",
        schemaVersion: 1,
        channelId,
        seq: message.reactionSeq,
        messageId: message.id,
        reactions: clone(message.reactions),
      };
      state.reactionEvents.set(channelId, [...(state.reactionEvents.get(channelId) ?? []), event]);
      broadcast("chat", channelId, event);
      projectForwards(message);
    }
    return {
      type: "message.reactions",
      schemaVersion: 1,
      channelId,
      seq: message.reactionSeq ?? "0",
      messageId: message.id,
      reactions: message.reactions ?? [],
    };
  };
  const pin = (channelId, message, who, active) => {
    if (!!message.pin !== active) {
      message.pinSeq = String(BigInt(channelHead(channelId)) + 1n);
      message.pin = active ? { author: clone(who), createdAt: new Date().toISOString() } : null;
      const event = { type: "message.pin", schemaVersion: 1, channelId, seq: message.pinSeq, message: clone(message) };
      state.pinEvents.set(channelId, [...(state.pinEvents.get(channelId) ?? []), event]);
      broadcast("chat", channelId, event);
    }
    return {
      type: "message.pin",
      schemaVersion: 1,
      channelId,
      seq: message.pinSeq ?? "0",
      message: { ...message, pinSeq: message.pinSeq ?? "0" },
    };
  };
  const json = (response, status, body, headers = {}) => {
    response.writeHead(status, { "content-type": "application/json", "cache-control": "no-store", ...headers });
    response.end(status === 204 ? undefined : JSON.stringify(body));
  };
  const reject = (response, status, error) => json(response, status, { error });
  const takeFailure = (path, method, afterPersist = false) => {
    const index = state.failures.findIndex(
      (failure) =>
        failure.path === path &&
        (!failure.method || failure.method === method) &&
        !!failure.afterPersist === afterPersist,
    );
    if (index < 0) return;
    const failure = state.failures[index];
    if (!failure.persistent) state.failures.splice(index, 1);
    return failure;
  };

  const serve = async (request, response) => {
    try {
      const url = new URL(request.url, "http://localhost");
      const path = url.pathname.replace(/^\/api\/v1\//, "/api/");
      let bytes = 0;
      const chunks = [];
      const assetPut = /^\/api\/assets\/([^/]+)\/fixture-(upload|preview)$/.exec(path);
      const partPut = /^\/api\/assets\/([^/]+)\/fixture-part\/([1-9][0-9]*)$/.exec(path);
      // Recordings go up whole, like asset parts; everything else stays small.
      const audio = assetPut || partPut || path === "/api/dictation";
      let limit = partPut ? 1024 ** 3 : audio ? 8 * 1024 * 1024 : 256 * 1024;
      const uploading = state.assets.get(assetPut?.[1] ?? partPut?.[1]);
      if (uploading?.mediaKind) {
        const remaining = partPut
          ? uploading.size - (uploading.partSize ?? 0) + (uploading.parts?.get(Number(partPut[2]))?.length ?? 0)
          : assetPut[2] === "preview"
            ? (uploading.preview?.byteSize ?? 0)
            : uploading.size;
        limit = Math.min(limit, remaining);
      }
      for await (const chunk of request) {
        bytes += chunk.length;
        if (bytes > limit) return reject(response, 413, "Fixture request too large.");
        chunks.push(chunk);
      }
      const method = request.method;
      const body = chunks.length && !audio ? JSON.parse(Buffer.concat(chunks)) : {};
      if (path === "/health") return json(response, 200, { fixture: true });
      if (path === "/__fixture/push-devices" && method === "GET")
        return json(response, 200, { devices: state.pushDevices, requests: state.pushRequests });
      if (path === "/__fixture/channel-reads" && method === "GET")
        return json(response, 200, { reads: state.channelReads ?? null, log: state.channelReadLog ?? [] });
      // The inbox pages asked for, in order: `{ requests: [{ filter, unread, cursor? }] }`.
      if (path === "/__fixture/inbox-requests" && method === "GET")
        return json(response, 200, { requests: state.inboxRequests ?? [] });
      if (path === "/__fixture/control" && method === "POST") {
        if (body.activityInbox !== undefined && !validActivityInbox(body.activityInbox))
          return reject(response, 400, "Invalid fixture activity inbox.");
        if (body.reset) state = initialState(formatted);
        // Replace only the owner's activity with API-shaped rows, including
        // their unread flags. [] clears it; reset restores the two default rows.
        // Applied before spaceInvitation.inbox, which still prepends its seed.
        if (body.activityInbox !== undefined) state.inbox = clone(body.activityInbox);
        if (typeof body.admin === "boolean") state.account.admin = body.admin;
        // Opt-in channel read state: `{ channelReads: { [channelId]: readSeq } }`.
        if (body.channelReads !== undefined) {
          state.channelReads = body.channelReads && { ...body.channelReads };
          state.channelReadLog = [];
        }
        // With it, `{ channelMentions: { [channelId]: count } }` adds mention counts.
        if (body.channelMentions !== undefined) state.channelMentions = body.channelMentions;
        // Opt-in: `{ inboxDelayMs: n }` answers inbox pages n ms late.
        if (typeof body.inboxDelayMs === "number") state.inboxDelayMs = body.inboxDelayMs;
        // Smaller pages exercise Load more without filling the inbox with fake rows.
        if (body.inboxPageSize !== undefined) {
          if (!Number.isInteger(body.inboxPageSize) || body.inboxPageSize < 1 || body.inboxPageSize > 40)
            return reject(response, 400, "Invalid fixture inbox page size.");
          state.inboxPageSize = body.inboxPageSize;
        }
        if (body.reset || typeof body.holdSends === "boolean") {
          holdSends = !body.reset && body.holdSends;
          if (!holdSends) for (const release of heldSends) release();
        }
        if (body.reset || typeof body.holdThreads === "boolean") {
          holdThreads = !body.reset && body.holdThreads;
          if (!holdThreads) for (const release of heldThreads) release();
        }
        if (body.reset || typeof body.holdHistory === "boolean") {
          holdHistory = !body.reset && body.holdHistory;
          if (!holdHistory) for (const release of heldHistory) release();
        }
        if (body.reset || typeof body.holdUploads === "boolean") {
          holdUploads = !body.reset && body.holdUploads;
          if (!holdUploads) for (const release of heldUploads) release();
        }
        if (body.reset || typeof body.holdAvatarRegeneration === "boolean") {
          holdAvatarRegeneration = !body.reset && body.holdAvatarRegeneration;
          if (!holdAvatarRegeneration) for (const release of heldAvatarRegenerations) release();
        }
        if (body.reset || typeof body.holdChannelLeaves === "boolean") {
          holdChannelLeaves = !body.reset && body.holdChannelLeaves;
          if (!holdChannelLeaves) for (const release of heldChannelLeaves) release();
        }
        if (body.pushPlatforms !== undefined) {
          if (
            !Array.isArray(body.pushPlatforms) ||
            body.pushPlatforms.some((platform) => !pushPlatformNames.includes(platform))
          )
            return reject(response, 400, "Invalid fixture push platforms.");
          state.pushPlatforms = [...new Set(body.pushPlatforms)];
        }
        if (body.releaseHighlights !== undefined) state.releaseHighlights = body.releaseHighlights;
        if (Number.isInteger(body.releaseHighlightsDelay))
          state.releaseHighlightsDelay = Math.max(0, Math.min(5000, body.releaseHighlightsDelay));
        if (body.noSpaces) state.spaces = [];
        // A channel with no messages yet: its resync reloads with the skeleton showing.
        if (typeof body.emptyChannel === "string" && state.messages.has(body.emptyChannel)) {
          state.messages.set(body.emptyChannel, []);
          state.createdEvents.set(body.emptyChannel, []);
        }
        // Maya invites the owner to her space: accept, decline, then leave it.
        if (body.spaceInvitation && !state.spaces.some((detail) => detail.space.id === ids.invitedSpace)) {
          const space = { id: ids.invitedSpace, name: "Maya's Book Club", ownerId: ids.member };
          const channel = { id: ids.invitedChannel, spaceId: space.id, name: "general", private: false };
          state.spaces.push({ space, channels: [channel], members: clone([{ ...members[1], owner: true }]) });
          state.invitations.set(`${space.id}:${ids.owner}`, { status: "pending" });
          // With `inbox: true`, the invitation also heads the notifications inbox.
          if (body.spaceInvitation?.inbox)
            state.inbox.unshift({
              id: "inbox0000003",
              kind: "space.invitation",
              actorId: ids.member,
              actorName: "Maya",
              avatarId: 31,
              body: "TEST FIXTURE — Join Maya's Book Club.",
              createdAt: "2026-09-23T09:45:00.000Z",
              unread: true,
              spaceId: space.id,
              spaceName: space.name,
            });
        }
        // A new account that still has to choose a username and display name.
        if (body.incompleteProfile) state.account = { ...state.account, username: null, displayName: null };
        if (body.feedbackTeam === true && !state.account.feedbackTeam) {
          state.account.feedbackTeam = true;
          const space = { id: ids.visitSpace, name: "Maya's Workshop", ownerId: ids.member };
          const channel = { id: ids.visitChannel, spaceId: space.id, name: "plans", private: false };
          const rows = [
            ["The upload sheet looks great so far.", members[2]],
            ["TEST FIXTURE @feedback uploads stall at 90% on hotel wifi", members[1], [{ type: "feedback" }]],
          ].map(([text, member, mentions], index) => ({
            id: `${channel.id}m${String(index + 1).padStart(2, "0")}`,
            channelId: channel.id,
            seq: String(index + 1),
            author: author(member),
            content: { version: 1, type: "text", text, ...(mentions ? { mentions } : {}) },
            clientMessageId: `00000000-0000-4000-8000-00000000009${index + 1}`,
            createdAt: `2026-09-23T10:0${index}:00.000Z`,
          }));
          state.spaces.push({ space, channels: [channel], members: clone([members[1], members[2]]) });
          state.messages.set(channel.id, rows);
          state.createdEvents.set(
            channel.id,
            rows.map((message) => ({
              type: "message.created",
              channelId: channel.id,
              seq: message.seq,
              message: clone(message),
            })),
          );
          state.feedback = [
            {
              id: rows[1].id,
              messageId: rows[1].id,
              threadRootId: rows[1].id,
              createdAt: rows[1].createdAt,
              text: "TEST FIXTURE @feedback uploads stall at 90% on hotel wifi",
              attachments: 0,
              reporter: { id: ids.member, username: "maya", displayName: "Maya", avatarId: 31 },
              channel: { id: channel.id, name: channel.name, direct: false },
              space: { id: space.id, name: space.name },
              replyCount: 0,
              answered: false,
              archived: false,
            },
          ];
        }
        if (typeof body.uploadsEnabled === "boolean") state.uploadsEnabled = body.uploadsEnabled;
        if (Number.isSafeInteger(body.multipartPartBytes) && body.multipartPartBytes > 0)
          state.multipartPartBytes = body.multipartPartBytes;
        if (Number.isSafeInteger(body.failPart) && body.failPart > 0) state.failParts.push(body.failPart);
        if (body.clearFailures) state.failures = [];
        if (body.failure) {
          // GET destination/history errors use the existing exact-path control.
          // A POST /channels/:destination/forwards with `afterPersist: true`
          // loses only its acknowledgement, once, after storage and fanout.
          // Other destinations, rejected requests and idempotent retries do
          // not consume it. clearFailures/reset clear it with ordinary errors.
          if (
            body.failure.afterPersist &&
            (body.failure.method !== "POST" ||
              !/^\/api\/chat\/channels\/[^/]+\/forwards$/.test(body.failure.path) ||
              body.failure.persistent)
          )
            return reject(response, 400, "afterPersist requires a one-shot forward POST failure.");
          state.failures.push(body.failure);
        }
        if (body.disconnect) for (const client of sockets) client.socket.destroy();
        // The gateway's "history changed, reload it", sent to every open conversation.
        if (body.resync)
          for (const client of sockets)
            for (const [id, sub] of client.subscriptions)
              if (sub.kind === "chat") client.send({ type: "event", id, event: { type: "resync_required" } });
        if (body.typing)
          broadcast("chat", body.typing.channelId ?? ids.general, {
            type: "typing.updated",
            channelId: body.typing.channelId ?? ids.general,
            author: author(members[1]),
            typing: body.typing.active !== false,
            revision: String(++state.typingRevision),
          });
        if (body.incomingMessage) {
          const channelId = body.incomingMessage.channelId;
          if (!channelFor(channelId)) return reject(response, 404, "Fixture channel not found.");
          const messages = state.messages.get(channelId) ?? [];
          const message = {
            id: `fixture${String(messages.length + 1).padStart(8, "0")}`,
            channelId,
            seq: String(BigInt(channelHead(channelId)) + 1n),
            author: author(members[2]),
            content: { version: 1, type: "text", text: `TEST FIXTURE — ${body.incomingMessage.text}` },
            clientMessageId: randomUUID(),
            createdAt: new Date().toISOString(),
          };
          // Optional `replyToId`: a reply to an older message, whose context jumps to it.
          // "latest" quotes the channel's newest message.
          const target =
            body.incomingMessage.replyToId === "latest"
              ? messages.at(-1)
              : messages.find((row) => row.id === body.incomingMessage.replyToId);
          if (body.incomingMessage.replyToId !== undefined && !target)
            return reject(response, 404, "Fixture message not found.");
          if (target)
            message.replyTo = {
              id: target.id,
              author: clone(target.author),
              text: Array.from(target.content.text ?? "")
                .slice(0, 200)
                .join(""),
              hasAttachments: false,
            };
          messages.push(message);
          state.messages.set(channelId, messages);
          created(message);
          unfurl(message);
        }
        if (body.voiceMessage) {
          // Maya's 3 s voice message in #general, a 16 kHz WAV tone served as
          // the API labels voice notes. `{ transcript: "pending" }` leaves its
          // transcript waiting.
          const rate = 16_000;
          const samples = rate * 3;
          const wav = Buffer.alloc(44 + samples * 2);
          wav.write("RIFF", 0);
          wav.writeUInt32LE(36 + samples * 2, 4);
          wav.write("WAVEfmt ", 8);
          wav.writeUInt32LE(16, 16);
          wav.writeUInt16LE(1, 20);
          wav.writeUInt16LE(1, 22);
          wav.writeUInt32LE(rate, 24);
          wav.writeUInt32LE(rate * 2, 28);
          wav.writeUInt16LE(2, 32);
          wav.writeUInt16LE(16, 34);
          wav.write("data", 36);
          wav.writeUInt32LE(samples * 2, 40);
          for (let index = 0; index < samples; index++) {
            const swell = 0.2 + 0.8 * Math.abs(Math.sin((index / rate) * Math.PI));
            wav.writeInt16LE(Math.round(Math.sin((index / rate) * 2 * Math.PI * 330) * 8000 * swell), 44 + index * 2);
          }
          const id = "voice0000001";
          const url = `${advertised(port)}/api/assets/${id}/fixture-file`;
          const peaks = Buffer.from(
            Array.from({ length: 64 }, (_, bar) => Math.round(60 + 190 * Math.abs(Math.sin(bar / 6)))),
          );
          state.assets.set(id, {
            ownerId: ids.member,
            purpose: "attachment",
            contentType: "audio/mp4",
            size: wav.length,
            voice: true,
            data: wav,
            url,
          });
          const channelId = ids.general;
          const messages = state.messages.get(channelId) ?? [];
          const message = {
            id: `fixture${String(messages.length + 1).padStart(8, "0")}`,
            channelId,
            seq: String(BigInt(channelHead(channelId)) + 1n),
            author: author(members[1]),
            content: {
              version: 1,
              type: "text",
              text: "",
              attachments: [
                {
                  id,
                  name: "Voice message.m4a",
                  contentType: "audio/mp4",
                  size: wav.length,
                  kind: "audio",
                  status: "ready",
                  durationMs: 3000,
                  voice: true,
                  waveform: peaks.toString("base64"),
                  transcript:
                    body.voiceMessage.transcript === "pending"
                      ? { status: "pending" }
                      : { status: "ready", text: fixtureTranscript },
                  url,
                },
              ],
            },
            clientMessageId: randomUUID(),
            createdAt: new Date().toISOString(),
          };
          messages.push(message);
          state.messages.set(channelId, messages);
          created(message);
        }
        if (body.videoMessage) {
          // Maya posts the MP4 at `file` (and its `poster` still) in #general:
          // `{ file, poster?, width?, height?, durationMs?, animated? }`. The
          // fixture never encodes video itself, so tests supply the clip.
          const video = body.videoMessage;
          const data = readFileSync(video.file);
          const id = `video${String(state.assets.size).padStart(7, "0")}`;
          const url = `${advertised(port)}/api/assets/${id}/fixture-file`;
          state.assets.set(id, {
            ownerId: ids.member,
            purpose: "attachment",
            contentType: "video/mp4",
            size: data.length,
            data,
            url,
            ...(video.poster
              ? { preview: { contentType: "image/jpeg" }, previewData: readFileSync(video.poster) }
              : {}),
          });
          const channelId = ids.general;
          const messages = state.messages.get(channelId) ?? [];
          const message = {
            id: `fixture${String(messages.length + 1).padStart(8, "0")}`,
            channelId,
            seq: String(BigInt(channelHead(channelId)) + 1n),
            author: author(members[1]),
            content: {
              version: 1,
              type: "text",
              text: "",
              attachments: [
                {
                  id,
                  name: video.animated ? "animation.mp4" : "clip.mp4",
                  contentType: "video/mp4",
                  size: data.length,
                  kind: "video",
                  status: "ready",
                  width: video.width ?? 640,
                  height: video.height ?? 360,
                  durationMs: video.durationMs ?? 4000,
                  ...(video.animated ? { animated: true } : {}),
                  url,
                  ...(video.poster ? { previewUrl: url.replace(/fixture-file$/, "fixture-preview") } : {}),
                },
              ],
            },
            clientMessageId: randomUUID(),
            createdAt: new Date().toISOString(),
          };
          messages.push(message);
          state.messages.set(channelId, messages);
          created(message);
        }
        if (body.imageMessage) {
          // Maya posts the image at `file` in #general:
          // `{ file, contentType?, width?, height? }` (PNG by default).
          const image = body.imageMessage;
          const contentType = image.contentType ?? "image/png";
          if (!imageTypes.includes(contentType)) return reject(response, 400, "Unsupported fixture image.");
          const data = readFileSync(image.file);
          const id = `image${String(state.assets.size).padStart(7, "0")}`;
          const url = `${advertised(port)}/api/assets/${id}/fixture-file`;
          state.assets.set(id, {
            ownerId: ids.member,
            purpose: "attachment",
            contentType,
            size: data.length,
            data,
            url,
          });
          const channelId = ids.general;
          const messages = state.messages.get(channelId) ?? [];
          const message = {
            id: `fixture${String(messages.length + 1).padStart(8, "0")}`,
            channelId,
            seq: String(BigInt(channelHead(channelId)) + 1n),
            author: author(members[1]),
            content: {
              version: 1,
              type: "text",
              text: "",
              attachments: [
                {
                  id,
                  name: `picture.${contentType.slice("image/".length)}`,
                  contentType,
                  size: data.length,
                  kind: "image",
                  status: "ready",
                  width: image.width ?? 640,
                  height: image.height ?? 400,
                  url,
                },
              ],
            },
            clientMessageId: randomUUID(),
            createdAt: new Date().toISOString(),
          };
          messages.push(message);
          state.messages.set(channelId, messages);
          created(message);
        }
        const notify = (event) => {
          event.seq = String(state.notificationEvents.length + 1);
          state.notificationEvents.push(event);
          for (const client of sockets)
            for (const [id, sub] of client.subscriptions)
              if (sub.kind === "notifications" && client.userId === ids.owner) {
                client.send({ type: "event", id, event });
                client.send({ type: "event", id, event: { type: "ready", cursor: event.seq } });
              }
        };
        if (body.notification) {
          // `kind: "space.invitation"` announces the pending space invitation
          // (control `spaceInvitation`) instead of a channel message.
          const invitation = body.notification.kind === "space.invitation";
          const channel = invitation ? null : channelFor(body.notification.channelId ?? ids.design);
          if (!invitation && !channel) return reject(response, 404, "Fixture channel not found.");
          notify({
            type: "notification.created",
            messageId: randomUUID().replaceAll("-", "").slice(0, 15),
            kind: invitation ? "space.invitation" : "channel.message",
            title: invitation ? "TEST FIXTURE — Maya invited you" : `TEST FIXTURE — Alex · #${channel.name}`,
            body: `TEST FIXTURE — ${body.notification.text ?? (invitation ? "Join Maya's Book Club." : "A message in another conversation.")}`,
            sender: invitation ? "Maya" : "Alex",
            senderId: invitation ? ids.member : ids.other,
            senderAvatarId: invitation ? 31 : 799,
            createdAt: new Date().toISOString(),
            spaceId: invitation ? ids.invitedSpace : channel.spaceId,
            ...(invitation ? {} : { channelId: channel.id }),
          });
        }
        if (body.call) {
          // The DM's peer (or the group's first other member) starts a call
          // in an existing DM, as the API rings it: `voice.started` with a
          // `conversationId` and no space. Its roster uses the `media` control.
          const conversationId = body.call.conversationId ?? ids.direct;
          const group = state.groups.find((group) => group.id === conversationId);
          const direct = state.directs.find((conversation) => conversation.id === conversationId);
          if (!group && !direct) return reject(response, 404, "Fixture conversation not found.");
          const caller = group ? group.members.find((member) => member.id !== ids.owner) : direct.peer;
          notify({
            type: "notification.created",
            kind: "voice.started",
            notificationId: String(state.notificationEvents.length + 1),
            messageId: null,
            title: group ? `${caller.displayName} · ${groupTitle(group, ids.owner)}` : caller.displayName,
            body: group ? `${caller.displayName} started a call.` : `${caller.displayName} is calling you.`,
            sender: caller.displayName,
            senderId: caller.id,
            senderAvatarId: caller.avatarId ?? null,
            createdAt: new Date().toISOString(),
            conversationId,
          });
          // Like direct::calls::start: the caller's record, open until `callEnded`.
          // `fromSelf: true` posts it as the owner's own call instead (no ring needed).
          const recordAuthor = body.call.fromSelf ? state.account : caller;
          const messages = state.messages.get(conversationId) ?? [];
          const record = {
            id: `call${randomUUID().replaceAll("-", "").slice(0, 11)}`,
            channelId: conversationId,
            seq: String(BigInt(channelHead(conversationId)) + 1n),
            author: author(recordAuthor),
            content: { version: 1, type: "text", text: "started a call." },
            clientMessageId: randomUUID(),
            createdAt: new Date().toISOString(),
            call: { endedAt: null, answered: false },
          };
          messages.push(record);
          state.messages.set(conversationId, messages);
          created(record);
        }
        if (body.callEnded) {
          // Ends the DM's open call record as `message.call`; `durationSeconds`
          // dates the end that long after the record (default: now).
          const conversationId = body.callEnded.conversationId ?? ids.direct;
          const record = (state.messages.get(conversationId) ?? []).find((message) => message.call?.endedAt === null);
          if (!record) return reject(response, 404, "No open fixture call.");
          const { durationSeconds, answered = false } = body.callEnded;
          const ended =
            durationSeconds === undefined ? Date.now() : Date.parse(record.createdAt) + durationSeconds * 1000;
          record.call = { endedAt: new Date(ended).toISOString(), answered: !!answered };
          const event = {
            type: "message.call",
            schemaVersion: 1,
            channelId: conversationId,
            seq: String(BigInt(channelHead(conversationId)) + 1n),
            messageId: record.id,
            call: clone(record.call),
          };
          state.callEvents.set(conversationId, [...(state.callEvents.get(conversationId) ?? []), event]);
          broadcast("chat", conversationId, event);
        }
        if (body.group && !state.groups.some((group) => group.id === ids.group)) {
          // A group DM Maya started with the owner and Alex, with one message waiting.
          const person = ({ id, username, displayName, avatarId }) => ({ id, username, displayName, avatarId });
          state.groups.push({
            id: ids.group,
            name: body.group.name ?? null,
            ownerId: ids.member,
            members: [person(members[1]), person(state.account), person(members[2])],
            readSeq: "0",
          });
          const first = {
            id: `${ids.group}m01`,
            channelId: ids.group,
            seq: "1",
            author: author(members[1]),
            content: {
              version: 1,
              type: "text",
              text: "TEST FIXTURE — Dinner on Friday? Started a group for the three of us.",
            },
            clientMessageId: "00000000-0000-4000-8000-000000000501",
            createdAt: new Date().toISOString(),
          };
          state.messages.set(ids.group, [first]);
          created(first);
        }
        if (body.messageRequest) {
          // Jordan, who shares no space with the owner, sends a request.
          if (!state.directs.some((conversation) => conversation.id === ids.request)) {
            state.directs.push({
              id: ids.request,
              peer: clone(stranger),
              lastSeq: "0",
              readSeq: "0",
              status: "incoming",
            });
            state.messages.set(ids.request, []);
            // The API's one request alert, without message content.
            notify({
              type: "notification.created",
              kind: "direct.request",
              notificationId: String(state.notificationEvents.length + 1),
              title: "Message request",
              body: `${stranger.displayName} wants to message you.`,
              sender: stranger.displayName,
              senderId: stranger.id,
              senderAvatarId: stranger.avatarId,
              createdAt: new Date().toISOString(),
              conversationId: ids.request,
            });
          }
          const messages = state.messages.get(ids.request);
          const message = {
            id: `${ids.request}m${String(messages.length + 1).padStart(2, "0")}`,
            channelId: ids.request,
            seq: String(BigInt(channelHead(ids.request)) + 1n),
            author: author(stranger),
            content: {
              version: 1,
              type: "text",
              text: body.messageRequest.text ?? "TEST FIXTURE — Hi! Could I ask you about the design review?",
            },
            clientMessageId: randomUUID(),
            createdAt: new Date().toISOString(),
          };
          messages.push(message);
          created(message);
        }
        if (body.incomingEdit) {
          const { channelId, messageId, text } = body.incomingEdit;
          const message = channelId
            ? state.messages.get(channelId)?.find((message) => message.id === messageId)
            : messageFor(messageId);
          if (!message || typeof text !== "string") return reject(response, 400, "Invalid fixture edit.");
          if (body.incomingEdit.attachments) message.content.attachments = body.incomingEdit.attachments;
          if (body.incomingEdit.gif) message.content.gif = body.incomingEdit.gif;
          edit(message, text);
        }
        if (body.incomingReaction) {
          const { channelId, messageId, emoji, active = true, userId = ids.other } = body.incomingReaction;
          const message = state.messages.get(channelId)?.find((message) => message.id === messageId);
          if (!message) return reject(response, 404, "Fixture message not found.");
          if (!accounts.some((account) => account.id === userId))
            return reject(response, 400, "Unknown fixture account.");
          react(channelId, message, emoji, userId, active);
        }
        if (body.incomingReply) {
          const root = messageFor(body.incomingReply.rootId);
          if (!root) return reject(response, 404, "Fixture root not found.");
          const seq = String(BigInt(channelHead(root.channelId)) + 1n);
          root.thread = { replyCount: (root.thread?.replyCount ?? 0) + 1, participants: [author(members[1])], seq };
          const reply = {
            id: randomUUID().replaceAll("-", "").slice(0, 15),
            channelId: root.channelId,
            seq,
            author: author(members[1]),
            content: { version: 1, type: "text", text: `TEST FIXTURE — ${body.incomingReply.text}` },
            createdAt: new Date().toISOString(),
            clientMessageId: randomUUID(),
            threadRootId: root.id,
            thread: clone(root.thread),
            broadcast: false,
          };
          state.messages.get(root.channelId).push(reply);
          created(reply);
          projectForwards(reply);
        }
        if (body.incomingPin) {
          const { channelId, messageId, active = true, userId = ids.other } = body.incomingPin;
          const message = state.messages.get(channelId)?.find((message) => message.id === messageId);
          if (!message) return reject(response, 404, "Fixture message not found.");
          const pinner = members.find((member) => member.id === userId);
          if (!pinner) return reject(response, 404, "Fixture pinner not found.");
          pin(channelId, message, author(pinner), active);
        }
        if (body.media) {
          const channelId = body.media.channelId ?? ids.demo;
          if (!channelFor(channelId) || !Array.isArray(body.media.participants))
            return reject(response, 400, "invalid media fixture");
          const previous = state.media.get(channelId);
          const snapshot = {
            type: "snapshot",
            revision: (state.media.get(channelId)?.revision ?? 0) + 1,
            sessionStartedAt: body.media.participants.length
              ? (body.media.sessionStartedAt ?? previous?.sessionStartedAt ?? Date.now())
              : null,
            participants: body.media.participants.map(({ id, name, muted, deafened }) => ({
              id,
              name,
              muted,
              deafened,
            })),
          };
          state.media.set(channelId, snapshot);
          broadcast("media", channelId, snapshot);
        }
        if (body.mediaAccessDenied) {
          const channelId = body.mediaAccessDenied.channelId ?? ids.demo;
          if (body.mediaAccessDenied.denied === false) state.mediaDenied.delete(channelId);
          else {
            state.mediaDenied.add(channelId);
            for (const client of sockets)
              for (const [id, sub] of client.subscriptions) {
                if (sub.kind === "media" && (sub.channelId ?? ids.demo) === channelId) {
                  client.subscriptions.delete(id);
                  client.send({ type: "error", id, status: 403, error: "TEST FIXTURE: voice access ended." });
                }
              }
          }
        }
        return json(response, 200, {
          fixture: true,
          heldSends: heldSends.size,
          heldHistory: heldHistory.size,
          heldAvatarRegenerations: heldAvatarRegenerations.size,
          heldChannelLeaves: heldChannelLeaves.size,
        });
      }
      // Keep a real destructive confirmation pending until its test releases
      // the request. Other methods, reads and failure injection stay independent.
      if (
        holdChannelLeaves &&
        method === "DELETE" &&
        /^\/api\/spaces\/[^/]+\/channels\/[^/]+\/membership$/.test(path)
      ) {
        await new Promise((resolve) => {
          const release = () => {
            heldChannelLeaves.delete(release);
            response.off("close", release);
            resolve();
          };
          heldChannelLeaves.add(release);
          response.once("close", release);
        });
        if (response.destroyed) return;
      }
      if (path === "/api/assets" && method === "POST" && holdUploads) {
        await new Promise((resolve) => {
          const release = () => {
            heldUploads.delete(release);
            response.off("close", release);
            resolve();
          };
          heldUploads.add(release);
          response.once("close", release);
        });
        if (response.destroyed) return;
      }
      const failure = takeFailure(path, method);
      if (failure) return reject(response, failure.status, failure.error ?? "TEST FIXTURE: requested failure.");
      const user = identity(request);
      if (path === "/api/assets/usage")
        return user && state.uploadsEnabled
          ? json(response, 200, { used: 0, limit: 1024 ** 3, compression: {} })
          : reject(response, 503, "TEST FIXTURE: uploads disabled.");
      if (path === "/api/assets" && method === "POST") {
        if (!user || !state.uploadsEnabled) return reject(response, 503, "Uploads unavailable.");
        // Pictures: a profile picture, or an icon for a space you own.
        const icon = body.purpose === "spaceIcon";
        const avatar = body.purpose === "avatar" || icon;
        if (icon && !state.spaces.some((entry) => entry.space.id === body.spaceId && entry.space.ownerId === user.id))
          return reject(response, 404, "resource not found");
        const channel = channelFor(body.channelId);
        if (!avatar && (!channel || !canParticipate(channel, user))) return reject(response, 404, "resource not found");
        if (
          avatar &&
          (!["image/webp", "image/avif", "image/gif"].includes(body.contentType) ||
            !Number.isSafeInteger(body.byteSize) ||
            body.byteSize <= 0 ||
            !Number.isSafeInteger(body.width) ||
            body.width <= 0 ||
            !Number.isSafeInteger(body.height) ||
            body.height <= 0)
        )
          return reject(response, 400, "Invalid profile picture.");
        // Like the API: pictures have 20-character IDs, attachments 16 (native clients check).
        const id = randomUUID()
          .replaceAll("-", "")
          .slice(0, avatar ? 20 : 16);
        const voice = body.voice === true;
        if (
          voice &&
          (!String(body.contentType).startsWith("audio/") ||
            !Number.isSafeInteger(body.durationMs) ||
            body.durationMs < 1 ||
            body.durationMs > 600_000 ||
            (body.waveform !== undefined && typeof body.waveform !== "string"))
        )
          return reject(response, 400, "Invalid voice message.");
        // Match assets::kind, not arbitrary image/* or video/* MIME types.
        const mediaKind =
          !avatar &&
          !voice &&
          (imageTypes.includes(body.contentType)
            ? "image"
            : ["video/mp4", "video/webm", "video/quicktime"].includes(body.contentType)
              ? "video"
              : null);
        if (mediaKind) {
          if (
            !Number.isSafeInteger(body.byteSize) ||
            body.byteSize < 1 ||
            [body.width, body.height].some(
              (value) => value != null && (!Number.isSafeInteger(value) || value < 1 || value > 32_768),
            ) ||
            (body.durationMs != null &&
              (!Number.isSafeInteger(body.durationMs) || body.durationMs < 0 || body.durationMs > 86_400_000)) ||
            (body.preview != null &&
              (!["image/png", "image/jpeg", "image/webp"].includes(body.preview.contentType) ||
                !Number.isSafeInteger(body.preview.byteSize) ||
                body.preview.byteSize < 1 ||
                body.preview.byteSize > mediaLimits.preview))
          )
            return reject(response, 400, "Invalid media metadata.");
          const media = [...state.assets.values()].filter((asset) => asset.mediaKind && !asset.deleted);
          const reserved = media.reduce((sum, asset) => sum + asset.size + (asset.preview?.byteSize ?? 0), 0);
          if (
            body.byteSize > mediaLimits.file ||
            media.length >= mediaLimits.count ||
            reserved + body.byteSize + (body.preview?.byteSize ?? 0) > mediaLimits.total
          )
            return reject(response, 413, "TEST FIXTURE: media storage limit; cancel pending uploads or reset.");
        }
        state.assets.set(id, {
          ownerId: user.id,
          purpose: icon ? "spaceIcon" : avatar ? "avatar" : "attachment",
          ...(icon ? { spaceId: body.spaceId } : {}),
          channelId: body.channelId,
          name: body.filename,
          contentType: body.contentType,
          size: body.byteSize,
          ...(avatar || mediaKind
            ? {
                width: body.width,
                height: body.height,
                url: `${advertised(request.socket.localPort)}/api/assets/${id}/fixture-file`,
              }
            : {}),
          ...(voice ? { voice, durationMs: body.durationMs, waveform: body.waveform } : {}),
          ...(mediaKind ? { mediaKind, durationMs: body.durationMs, preview: body.preview ?? undefined } : {}),
        });
        // Absolute, like a presigned storage URL (native clients refuse relative
        // ones), on the origin the client called: through the web's dev proxy
        // that is the web server, which forwards the PUT back here.
        const first = (value) =>
          String(value ?? "")
            .split(",")[0]
            .trim();
        const origin = `${first(request.headers["x-forwarded-proto"]) || "http"}://${
          first(request.headers["x-forwarded-host"]) || request.headers.host || `${host}:${request.socket.localPort}`
        }`;
        const asset = state.assets.get(id);
        asset.origin = origin;
        // The API's rule (assets/multipart.rs): parts of at least one part size, few enough that no
        // file needs more than 10,000, in whole MiB.
        const mib = 1024 * 1024;
        const needed = Math.ceil(body.byteSize / 10_000);
        const partBytes = needed > state.multipartPartBytes ? Math.ceil(needed / mib) * mib : state.multipartPartBytes;
        if (body.multipart === true && !avatar && body.byteSize > state.multipartPartBytes) {
          asset.partBytes = partBytes;
          asset.partCount = Math.ceil(body.byteSize / partBytes);
          asset.parts = new Map();
          return json(response, 200, {
            id,
            ...(mediaKind ? { kind: mediaKind } : {}),
            multipart: { partBytes, partCount: asset.partCount },
            ...(body.preview
              ? { previewUpload: { url: `${origin}/api/assets/${id}/fixture-preview`, headers: {} } }
              : {}),
          });
        }
        return json(response, 200, {
          id,
          ...(avatar || mediaKind ? { kind: avatar ? "image" : mediaKind } : {}),
          upload: {
            method: "PUT",
            url: avatar
              ? `${advertised(request.socket.localPort)}/api/assets/${id}/fixture-upload`
              : `${origin}/api/assets/${id}/fixture-upload`,
            headers: {},
          },
          ...(body.preview
            ? { previewUpload: { url: `${origin}/api/assets/${id}/fixture-preview`, headers: {} } }
            : {}),
        });
      }
      const assetParts = /^\/api\/assets\/([^/]+)\/parts$/.exec(path);
      if (assetParts && method === "POST") {
        const asset = state.assets.get(assetParts[1]);
        if (!user || !asset || asset.ownerId !== user.id || asset.deleted || asset.attachment || !asset.parts)
          return reject(response, 404, "resource not found");
        const numbers = [...new Set(Array.isArray(body.parts) ? body.parts : [])].sort((a, b) => a - b);
        if (
          numbers.length === 0 ||
          numbers.length > 100 ||
          numbers.some((number) => !Number.isSafeInteger(number) || number < 1 || number > asset.partCount)
        )
          return reject(response, 400, "invalid part numbers");
        return json(response, 200, {
          parts: numbers.map((number) => ({
            number,
            method: "PUT",
            url: `${asset.origin}/api/assets/${assetParts[1]}/fixture-part/${number}`,
            headers: {},
          })),
        });
      }
      if (partPut && method === "PUT") {
        const asset = state.assets.get(partPut[1]);
        const number = Number(partPut[2]);
        if (!asset?.parts || asset.deleted || number > asset.partCount || (asset.mediaKind && asset.attachment))
          return reject(response, 404, "Asset not found.");
        const failing = state.failParts.indexOf(number);
        if (failing >= 0) {
          state.failParts.splice(failing, 1);
          return reject(response, 500, "TEST FIXTURE: part upload failed once.");
        }
        if (asset.mediaKind) {
          const size = (asset.partSize ?? 0) - (asset.parts.get(number)?.length ?? 0) + bytes;
          // Recheck after reading: concurrent PUTs may have filled the reservation.
          if (size > asset.size) return reject(response, 413, "Fixture request too large.");
          asset.partSize = size;
        }
        asset.parts.set(number, Buffer.concat(chunks));
        return json(response, 204);
      }
      if (assetPut && method === "PUT") {
        const asset = state.assets.get(assetPut[1]);
        if (!asset || asset.deleted || (asset.mediaKind && asset.attachment))
          return reject(response, 404, "Asset not found.");
        if (asset.mediaKind && assetPut[2] === "upload" && asset.parts)
          return reject(response, 404, "Asset not found.");
        if (assetPut[2] === "upload") asset.bytes = bytes;
        if (
          assetPut[2] === "upload" &&
          (asset.mediaKind || asset.voice || asset.purpose === "avatar" || asset.purpose === "spaceIcon")
        )
          asset.data = Buffer.concat(chunks);
        if (assetPut[2] === "preview" && asset.mediaKind && asset.preview) asset.previewData = Buffer.concat(chunks);
        return json(response, 204);
      }
      const assetFile = /^\/api\/assets\/([^/]+)\/fixture-(file|preview)$/.exec(path);
      if (assetFile && method === "GET") {
        const asset = state.assets.get(assetFile[1]);
        const preview = assetFile[2] === "preview";
        const data = preview ? asset?.previewData : asset?.data;
        if (
          !data ||
          asset.deleted ||
          ((asset.purpose === "avatar" || asset.purpose === "spaceIcon") && !asset.completed) ||
          (asset.mediaKind && !asset.attachment)
        )
          return reject(response, 404, "Asset not found.");
        // Served as recorded: the fixture labels voice notes audio/mp4 like the
        // API's transcode, but never transcodes them. Images/videos likewise retain
        // the client's prepared bytes; no privacy cleaning or decoding here.
        return sendRange(request, response, data, preview ? asset.preview.contentType : asset.contentType);
      }
      const assetComplete = /^\/api\/assets\/([^/]+)\/complete$/.exec(path);
      if (assetComplete && method === "POST") {
        const asset = state.assets.get(assetComplete[1]);
        if (!user || !asset || asset.ownerId !== user.id || asset.deleted)
          return reject(response, 404, "Asset not found.");
        if (asset.mediaKind && asset.preview && asset.previewData?.length !== asset.preview.byteSize)
          return reject(response, 422, "Preview upload incomplete.");
        if (asset.parts && !asset.attachment) {
          // Like the API: wrong-sized parts reject the file; missing ones are upload_incomplete.
          const expected = (number) =>
            number < asset.partCount ? asset.partBytes : asset.size - asset.partBytes * (asset.partCount - 1);
          if ([...asset.parts].some(([number, part]) => part.length !== expected(number)))
            return reject(response, 422, "file does not match its declared size or type");
          if (asset.parts.size !== asset.partCount)
            return json(response, 409, { error: "upload not finished", code: "upload_incomplete" });
          const hash = createHash("sha256");
          for (let number = 1; number <= asset.partCount; number++) hash.update(asset.parts.get(number));
          asset.sha256 = hash.digest("hex");
          if (asset.mediaKind)
            asset.data = Buffer.concat(
              Array.from({ length: asset.partCount }, (_, index) => asset.parts.get(index + 1)),
            );
          asset.bytes = asset.size;
          asset.parts = new Map();
          asset.partSize = 0;
        }
        if (asset.bytes !== asset.size) return reject(response, 422, "Upload incomplete.");
        if (asset.purpose === "spaceIcon") {
          const space = spaceFor(asset.spaceId);
          if (!space || space.ownerId !== user.id) return reject(response, 404, "Asset not found.");
          if (!asset.completed) Object.assign(space, { iconAsset: assetComplete[1], iconUrl: asset.url });
          asset.completed = true;
          return json(response, 200, { id: assetComplete[1], kind: "image", status: "ready", space });
        }
        if (asset.purpose === "avatar") {
          const first = !asset.completed;
          asset.completed = true;
          const account =
            first && url.searchParams.get("draft") !== "true"
              ? commitProfile({ ...user, avatarAsset: assetComplete[1], avatarUrl: asset.url })
              : user;
          return json(response, 200, { id: assetComplete[1], kind: "image", status: "ready", account });
        }
        asset.attachment = asset.voice
          ? {
              id: assetComplete[1],
              name: "Voice message.m4a",
              contentType: "audio/mp4",
              size: asset.size,
              kind: "audio",
              status: "ready",
              durationMs: asset.durationMs,
              voice: true,
              ...(asset.waveform ? { waveform: asset.waveform } : {}),
              transcript: { status: "pending" },
              // Straight to the fixture, like a signed storage URL: Vite's dev
              // server answers media requests (Sec-Fetch-Dest: audio) itself.
              url: `${advertised(request.socket.localPort)}/api/assets/${assetComplete[1]}/fixture-file`,
            }
          : asset.mediaKind
            ? {
                // assets::describe/completed returns metadata, not delivery URLs
                // or a status. Message responses add url/previewUrl on send/read.
                id: assetComplete[1],
                name: asset.name,
                contentType: asset.contentType,
                size: asset.size,
                kind: asset.mediaKind,
                ...(asset.width != null ? { width: asset.width } : {}),
                ...(asset.height != null ? { height: asset.height } : {}),
                ...(asset.durationMs != null ? { durationMs: asset.durationMs } : {}),
                ...(asset.preview ? { preview: {} } : {}),
              }
            : {
                id: assetComplete[1],
                name: asset.name,
                contentType: asset.contentType,
                size: asset.size,
                kind: "file",
                status: "ready",
              };
        return json(response, 200, asset.attachment);
      }
      const fixtureAsset = /^\/__fixture\/assets\/([^/]+)$/.exec(path);
      if (fixtureAsset && method === "GET") {
        const asset = state.assets.get(fixtureAsset[1]);
        if (!asset) return reject(response, 404, "Asset not found.");
        return json(response, 200, {
          size: asset.size,
          multipart: asset.partCount ? { partBytes: asset.partBytes, partCount: asset.partCount } : null,
          completed: Boolean(asset.attachment || asset.completed),
          deleted: Boolean(asset.deleted),
          ...(asset.sha256 ? { sha256: asset.sha256 } : {}),
        });
      }
      const assetCancel = /^\/api\/assets\/([^/]+)\/cancel$/.exec(path);
      if (assetCancel && method === "POST") {
        const asset = state.assets.get(assetCancel[1]);
        if (!user || !asset || asset.ownerId !== user.id) return reject(response, 404, "Asset not found.");
        if (!asset.completed && !asset.attachment) {
          asset.deleted = true;
          if (asset.mediaKind) {
            delete asset.data;
            delete asset.previewData;
            asset.parts?.clear();
            asset.partSize = 0;
          }
        }
        return json(response, 204);
      }
      if (path.startsWith("/play/") && method === "GET") {
        response.writeHead(200, { "content-type": "text/html; charset=utf-8" });
        return response.end(
          '<!doctype html><title>TEST FIXTURE player</title><body style="margin:0;background:#0C0D0F;color:#F3F4F5;font:20px sans-serif;display:grid;place-items:center;height:100vh">TEST FIXTURE player — nothing loads from the web</body>',
        );
      }
      if (path === "/__fixture/embed.mp4" && method === "GET") {
        const clip = process.env.CAPER_FIXTURE_EMBED_VIDEO;
        if (!clip) return reject(response, 404, "No embed clip configured.");
        return sendRange(request, response, readFileSync(clip), "video/mp4");
      }
      if (path.startsWith("/__fixture/bench-avatar/") && method === "GET" && process.env.CAPER_BENCH_AVATAR_GIF) {
        response.writeHead(200, { "content-type": "image/gif", "cache-control": "max-age=3600" });
        return response.end(readFileSync(process.env.CAPER_BENCH_AVATAR_GIF));
      }
      if (path === "/__fixture/embed.svg" && method === "GET") {
        response.writeHead(200, { "content-type": "image/svg+xml", "cache-control": "max-age=3600" });
        return response.end(
          '<svg xmlns="http://www.w3.org/2000/svg" width="160" height="160"><rect width="160" height="160" fill="#637A43"/><text x="80" y="92" font-size="28" text-anchor="middle" fill="#F3F4F5">TEST</text></svg>',
        );
      }
      if (path === "/api/embeds/preview" && method === "POST") {
        if (!user) return reject(response, 401, "Sign in required.");
        const link = embedLinks(String(body.url ?? ""))[0];
        await new Promise((resolve) => setTimeout(resolve, 150));
        return json(response, 200, { embed: link ? fixtureEmbed(link) : null });
      }
      if (path === "/api/dictation" && method === "POST") {
        if (!user) return reject(response, 401, "Sign in required.");
        if (!bytes) return reject(response, 400, "empty recording");
        // Long enough to see "Transcribing…".
        await new Promise((resolve) => setTimeout(resolve, 600));
        return json(response, 200, { text: "TEST FIXTURE dictated words" });
      }
      if (path === "/api/klipy")
        return user
          ? json(response, 200, { appKey: "fixtureKlipyKey", customerId: "0123456789abcdef0123456789abcdef" })
          : reject(response, 401, "Sign in required.");
      if (path === "/api/push/config")
        return user
          ? json(response, 200, { platforms: [...state.pushPlatforms] })
          : reject(response, 401, "Sign in required.");
      if (path === "/api/push/devices" && (method === "POST" || method === "DELETE")) {
        if (!user) return reject(response, 401, "Sign in required.");
        // DELETE still works for a platform that is no longer advertised.
        const problem = pushDeviceProblem(body, method === "POST" ? state.pushPlatforms : pushPlatformNames);
        if (problem) return reject(response, 400, problem);
        const token = body.platform === "fcm" || body.platform === "webPush" ? body.token : body.token.toLowerCase();
        const device = { platform: body.platform, token, appId: body.appId ?? null, userId: user.id };
        state.pushRequests.push({ method, ...device });
        const same = (entry) => entry.platform === device.platform && entry.token === token;
        // One registration per session: a new address replaces the previous one,
        // and registering an address another account holds takes it over.
        state.pushDevices = state.pushDevices.filter((entry) =>
          method === "POST" ? !same(entry) && entry.userId !== user.id : !same(entry) || entry.userId !== user.id,
        );
        if (method === "POST") state.pushDevices.push(device);
        return json(response, 204);
      }
      const settingsFor = (user) => {
        const settings = { level: "all", mobile: "whenInactive", voiceStarted: true, pausedUntil: null };
        Object.assign(settings, state.notificationSettings.get(user.id));
        return { ...settings, pausedUntil: activeMute(settings.pausedUntil) };
      };
      const overrideTarget = (user, { spaceId, channelId, conversationId }) => {
        if (conversationId !== undefined) {
          const channel = channelFor(conversationId);
          return channel?.direct && canRead(channel, user) ? { conversationId } : undefined;
        }
        if (channelId !== undefined) {
          const channel = channelFor(channelId);
          return channel &&
            !channel.direct &&
            channel.id !== ids.demo &&
            channel.spaceId === spaceId &&
            canRead(channel, user)
            ? { spaceId, channelId }
            : undefined;
        }
        return state.spaces.some(
          (detail) => detail.space.id === spaceId && detail.members.some((member) => member.id === user.id),
        )
          ? { spaceId }
          : undefined;
      };
      const settingsDTO = (user) => ({
        ...settingsFor(user),
        overrides: (state.notificationOverrides.get(user.id) ?? [])
          .map((entry) => ({ ...entry, mutedUntil: activeMute(entry.mutedUntil) }))
          .filter(
            (entry) =>
              (entry.level !== null ||
                entry.mutedUntil !== null ||
                (entry.voiceStarted ?? null) !== null ||
                (entry.hideMutedChannels ?? null) !== null) &&
              overrideTarget(user, entry),
          ),
      });
      if (path === "/api/notifications/settings" && (method === "GET" || method === "PUT")) {
        if (!user) return reject(response, 401, "Sign in required.");
        if (method === "PUT") {
          if (!body || typeof body !== "object" || Array.isArray(body))
            return reject(response, 400, "invalid notification settings");
          // Like push::settings::update_settings: voiceStarted must be a boolean, never null.
          if (Object.keys(body).some((key) => !["level", "mobile", "voiceStarted", "pausedUntil"].includes(key)))
            return reject(response, 400, "invalid notification settings");
          const changes = { ...body };
          if ("pausedUntil" in body) {
            const paused = untilValue(body.pausedUntil);
            if (paused === undefined)
              return reject(response, 400, "pausedUntil must be forever or a time within the next year");
            changes.pausedUntil = paused;
          }
          if ("voiceStarted" in body && typeof body.voiceStarted !== "boolean")
            return reject(response, 400, "invalid notification settings");
          if ("level" in body && !notificationLevels.includes(body.level))
            return reject(response, 400, "level must be all, mentions or nothing");
          if ("mobile" in body && !["always", "whenInactive"].includes(body.mobile))
            return reject(response, 400, "mobile must be always or whenInactive");
          state.notificationSettings.set(user.id, { ...settingsFor(user), ...changes });
          // Every session of the account follows (Do Not Disturb included).
          const { overrides: _, ...settings } = settingsDTO(user);
          for (const client of sockets)
            for (const [id, sub] of client.subscriptions)
              if (sub.kind === "profiles" && client.userId === user.id)
                client.send({ type: "event", id, event: { type: "notifications.updated", settings } });
        }
        return json(response, 200, settingsDTO(user));
      }
      if (path === "/api/drafts" && (method === "GET" || method === "PUT")) {
        if (!user) return reject(response, 401, "Sign in required.");
        const saved = state.drafts.get(user.id) ?? new Map();
        const rootOf = (channelId, rootId) =>
          state.messages.get(channelId)?.find((message) => message.id === rootId && !message.threadRootId);
        // Like assets::staged: the account's own ready, unsent uploads in that conversation.
        const staged = (channelId, id) => {
          const asset = state.assets.get(id);
          return (
            asset?.purpose === "attachment" &&
            asset.ownerId === user.id &&
            asset.channelId === channelId &&
            !!asset.attachment &&
            !asset.deleted &&
            ![...state.messages.values()].some((messages) =>
              messages.some((message) => message.content?.attachments?.some((file) => file.id === id)),
            )
          );
        };
        // Described and signed like a message's files; ones sent or removed since are left out.
        const describe = ({ attachmentIds, spoilerIds, ...draft }) => ({
          ...draft,
          attachments: attachmentIds
            .filter((id) => staged(draft.channelId, id))
            .map((id) => {
              const asset = state.assets.get(id);
              return {
                ...asset.attachment,
                ...(asset.mediaKind
                  ? {
                      url: asset.url,
                      ...(asset.preview ? { previewUrl: asset.url.replace(/fixture-file$/, "fixture-preview") } : {}),
                    }
                  : {}),
                ...(spoilerIds.includes(id) ? { spoiler: true } : {}),
              };
            }),
        });
        if (method === "GET") {
          const drafts = [...saved.values()]
            .filter(
              (draft) =>
                draft.channelId !== ids.demo &&
                canRead(channelFor(draft.channelId), user, false) &&
                (!draft.threadRootId || !rootOf(draft.channelId, draft.threadRootId)?.deletedAt),
            )
            .sort((a, b) => (a.updatedAt < b.updatedAt ? 1 : a.updatedAt > b.updatedAt ? -1 : 0))
            .slice(0, 500)
            .map(describe);
          return json(response, 200, { drafts });
        }
        if (
          !body ||
          typeof body !== "object" ||
          Array.isArray(body) ||
          Object.keys(body).some(
            (key) => !["channelId", "threadRootId", "text", "attachmentIds", "spoilerAttachmentIds"].includes(key),
          ) ||
          typeof body.channelId !== "string" ||
          (body.threadRootId != null && typeof body.threadRootId !== "string") ||
          typeof body.text !== "string" ||
          [body.attachmentIds, body.spoilerAttachmentIds].some(
            (ids) => ids != null && (!Array.isArray(ids) || ids.some((id) => typeof id !== "string")),
          )
        )
          return reject(response, 422, "invalid draft");
        if (Array.from(body.text).length > 16000)
          return reject(response, 400, "draft must be at most 16000 characters");
        if (
          body.attachmentIds != null &&
          (body.attachmentIds.length > 10 || body.attachmentIds.some((id) => id.length > 64))
        )
          return reject(response, 400, "a draft holds at most 10 files");
        const threadRootId = body.threadRootId ?? null;
        const channel = channelFor(body.channelId);
        if (
          !channel ||
          channel.id === ids.demo ||
          !canRead(channel, user, false) ||
          (threadRootId && (!rootOf(channel.id, threadRootId) || rootOf(channel.id, threadRootId).deletedAt))
        )
          return reject(response, 404, "conversation not found");
        // Fixed-width microseconds that never repeat, so clients compare them as strings.
        const micros = Math.max(Date.now() * 1000, (state.draftClock ?? 0) + 1);
        state.draftClock = micros;
        const updatedAt = `${new Date(Math.floor(micros / 1000)).toISOString().slice(0, 23)}${String(micros % 1000).padStart(3, "0")}Z`;
        const previous = saved.get(`${channel.id} ${threadRootId ?? ""}`);
        // attachmentIds replaces the files (only staged ones kept, in order); omitted keeps them.
        const attachmentIds =
          body.attachmentIds == null
            ? (previous?.attachmentIds ?? [])
            : [...new Set(body.attachmentIds)].filter((id) => staged(channel.id, id));
        const spoilerIds =
          body.attachmentIds == null
            ? (previous?.spoilerIds ?? [])
            : attachmentIds.filter((id) => (body.spoilerAttachmentIds ?? []).includes(id));
        saved.set(`${channel.id} ${threadRootId ?? ""}`, {
          channelId: channel.id,
          threadRootId,
          text: body.text,
          attachmentIds,
          spoilerIds,
          updatedAt,
        });
        state.drafts.set(user.id, saved);
        const draft = describe(saved.get(`${channel.id} ${threadRootId ?? ""}`));
        // Every session of the account hears it, the saving one included.
        for (const client of sockets)
          for (const [id, sub] of client.subscriptions)
            if (sub.kind === "profiles" && client.userId === user.id)
              client.send({ type: "event", id, event: { type: "draft.updated", draft } });
        return json(response, 200, draft);
      }
      if (path === "/api/notifications/inbox" && method === "GET") {
        if (!user) return reject(response, 401, "Sign in required.");
        const keys = [...url.searchParams.keys()];
        if (keys.some((key) => !["filter", "unread", "cursor"].includes(key)) || new Set(keys).size !== keys.length)
          return reject(response, 400, "invalid inbox query");
        const unread = url.searchParams.get("unread") ?? "false";
        if (!["true", "false"].includes(unread)) return reject(response, 400, "invalid inbox query");
        const filter = url.searchParams.get("filter") ?? "all";
        const filters = {
          all: () => true,
          dms: (item) => !item.spaceId,
          mentions: (item) => item.kind === "mention",
          threads: (item) => item.threadRootId && item.kind !== "reaction",
          reactions: (item) => item.kind === "reaction",
          invitations: (item) => ["space.invitation", "channel.invitation", "direct.request"].includes(item.kind),
        };
        if (!Object.hasOwn(filters, filter)) return reject(response, 400, "invalid inbox filter");
        const encodedCursor = url.searchParams.get("cursor");
        let cursor;
        if (encodedCursor !== null) {
          try {
            if (Buffer.byteLength(encodedCursor) <= 512) cursor = JSON.parse(encodedCursor);
          } catch {
            /* Invalid JSON follows the same rejection as an invalid tuple. */
          }
          if (
            !Array.isArray(cursor) ||
            cursor.length !== 2 ||
            inboxTime(cursor[0]) === undefined ||
            typeof cursor[1] !== "string"
          )
            return reject(response, 400, "invalid inbox cursor");
        }
        (state.inboxRequests ??= []).push({
          filter,
          unread: unread === "true",
          ...(encodedCursor === null ? {} : { cursor: encodedCursor }),
        });
        if (state.inboxDelayMs) await new Promise((resolve) => setTimeout(resolve, state.inboxDelayMs));
        const mine = inboxFor(user);
        // Match the API's descending (createdAt, id) keyset, including after a read
        // removes an earlier row from an unread-only page. Offsets would skip rows.
        const page = mine
          .filter(
            (item) =>
              filters[filter](item) &&
              (unread !== "true" || item.unread) &&
              (!cursor ||
                inboxTime(item.createdAt) < inboxTime(cursor[0]) ||
                (inboxTime(item.createdAt) === inboxTime(cursor[0]) && item.id < cursor[1])),
          )
          .sort(
            (a, b) =>
              Number(inboxTime(b.createdAt) - inboxTime(a.createdAt)) || (a.id < b.id ? 1 : a.id > b.id ? -1 : 0),
          );
        const items = page.slice(0, state.inboxPageSize ?? 40);
        const last = items.at(-1);
        return json(response, 200, {
          items,
          nextCursor: page.length > items.length ? JSON.stringify([last.createdAt, last.id]) : null,
          unreadCount: mine.filter((item) => item.unread).length,
        });
      }
      if (path === "/api/notifications/inbox/read" && method === "POST") {
        if (!user) return reject(response, 401, "Sign in required.");
        if (
          !body ||
          !Array.isArray(body.ids) ||
          body.ids.some((id) => typeof id !== "string") ||
          Object.keys(body).some((key) => key !== "ids")
        )
          return reject(response, 422, "invalid inbox read");
        if (!body.ids.length || body.ids.length > 100 || body.ids.some((id) => Buffer.byteLength(id) > 200))
          return reject(response, 400, "provide between 1 and 100 inbox IDs");
        const mine = inboxFor(user);
        for (const item of mine) if (body.ids.includes(item.id)) item.unread = false;
        return json(response, 200, { unreadCount: mine.filter((item) => item.unread).length });
      }
      const overridePath = /^\/api\/(?:spaces\/([^/]+)(?:\/channels\/([^/]+))?|dms\/([^/]+))\/notifications$/.exec(
        path,
      );
      if (overridePath && method === "PUT") {
        if (!user) return reject(response, 401, "Sign in required.");
        const [, spaceId, channelId, conversationId] = overridePath;
        const { changes, error } = overrideChanges(
          body,
          conversationId !== undefined,
          conversationId === undefined && channelId === undefined,
        );
        if (error) return reject(response, 400, error);
        const target = overrideTarget(user, { spaceId, channelId, conversationId });
        if (!target)
          return reject(
            response,
            404,
            conversationId !== undefined
              ? "conversation not found"
              : channelId !== undefined
                ? "channel not found"
                : "space not found",
          );
        const overrides = state.notificationOverrides.get(user.id) ?? [];
        const key = (entry) => entry.conversationId ?? entry.channelId ?? `space:${entry.spaceId}`;
        let entry = overrides.find((candidate) => key(candidate) === key(target));
        if (!entry) {
          entry = { ...target, level: null, mutedUntil: null };
          if (!target.channelId && !target.conversationId)
            Object.assign(entry, { voiceStarted: null, hideMutedChannels: null });
          overrides.push(entry);
        }
        Object.assign(entry, changes);
        state.notificationOverrides.set(user.id, overrides);
        return json(response, 200, { ...entry, mutedUntil: activeMute(entry.mutedUntil) });
      }
      if (path === "/api/people" && method === "GET") {
        // Like direct::people: everyone sharing a space or a DM, never yourself.
        if (!user) return reject(response, 401, "Sign in required.");
        const known = new Map();
        for (const detail of state.spaces)
          if (detail.members.some((member) => member.id === user.id)) {
            for (const member of detail.members) if (!known.has(member.id)) known.set(member.id, member);
          }
        if (user.id === state.account.id)
          for (const { peer } of state.directs) if (!known.has(peer.id)) known.set(peer.id, peer);
        known.delete(user.id);
        const people = [...known.values()]
          .map(({ id, username, displayName, avatarId }) => ({ id, username, displayName, avatarId: avatarId ?? null }))
          .sort((a, b) => a.username.localeCompare(b.username));
        return json(response, 200, { people });
      }
      if (path === "/api/dms/lookup" && method === "POST") {
        if (!user) return reject(response, 401, "Sign in required.");
        const username = String(body.username).trim().replace(/^@/, "").toLowerCase();
        const person =
          username === "fixture_alex"
            ? { id: ids.other, username, displayName: "TEST FIXTURE Alex", avatarId: 799 }
            : [state.account, ...accounts.slice(1), stranger].find((person) => person.username === username);
        return person ? json(response, 200, person) : reject(response, 404, "Account not found.");
      }
      if (path === "/api/dms") {
        if (!user) return reject(response, 401, "Sign in required.");
        if (method === "POST") {
          const username = String(body.username).trim().replace(/^@/, "").toLowerCase();
          const self = username === state.account.username;
          const jordan = username === stranger.username;
          const maya = username === "maya";
          if (!self && !jordan && !maya && !["fixture_alex", "alex"].includes(username))
            return reject(response, 404, "Account not found.");
          const id = self ? ids.selfDirect : jordan ? ids.request : maya ? ids.memberDirect : ids.direct;
          const existing = state.directs.find((conversation) => conversation.id === id);
          if (existing) {
            // Choosing to message someone who sent you a request accepts it.
            if (existing.status === "incoming") Object.assign(existing, { status: "accepted", declined: false });
            return json(response, 200, directDTO(existing));
          }
          const peer = self
            ? {
                id: state.account.id,
                username: state.account.username,
                displayName: state.account.displayName,
                avatarId: state.account.avatarId,
              }
            : jordan
              ? clone(stranger)
              : maya
                ? clone(members[1])
                : { id: ids.other, username: "fixture_alex", displayName: "TEST FIXTURE Alex", avatarId: 799 };
          if (state.blocks.includes(peer.id))
            return json(response, 403, { error: "Unblock this person to message them.", code: "dm_blocked" });
          state.directs.push({ id, peer, lastSeq: "0", readSeq: "0", status: jordan ? "outgoing" : "accepted" });
          state.messages.set(id, []);
          return json(response, 200, directDTO(state.directs.find((conversation) => conversation.id === id)));
        }
        const groups = ["1", "true"].includes(url.searchParams.get("groups") ?? "")
          ? state.groups.filter((group) => group.members.some((member) => member.id === user.id))
          : [];
        return json(response, 200, {
          conversations: [
            ...groups.map((group) => groupDTO(group, user.id)),
            ...(user.id === state.account.id
              ? state.directs.filter((conversation) => !conversation.declined).map(directDTO)
              : []),
          ],
        });
      }
      if (path === "/api/dms/groups" && method === "POST") {
        if (!user) return reject(response, 401, "Sign in required.");
        const names = [
          ...new Set((body.usernames ?? []).map((name) => String(name).trim().replace(/^@/, "").toLowerCase())),
        ];
        const known = accounts.filter((account) => account.id !== user.id && names.includes(account.username));
        if (known.length !== names.filter((name) => name !== user.username).length)
          return json(response, 403, {
            error: "you can add people you share a space or a DM with",
            code: "group_not_allowed",
          });
        if (known.length < 2) return reject(response, 400, "add at least two people to start a group");
        if (known.length + 1 > 10)
          return json(response, 400, { error: "groups hold up to 10 people", code: "group_full" });
        const wanted = [user.id, ...known.map((person) => person.id)].sort().join(",");
        const existing = body.new
          ? undefined
          : state.groups.find(
              (group) =>
                group.members
                  .map((member) => member.id)
                  .sort()
                  .join(",") === wanted,
            );
        if (existing) return json(response, 200, { ...groupDTO(existing, user.id), reused: true });
        const id = state.groups.length ? `dm${String(5 + state.groups.length).padStart(10, "0")}` : ids.group;
        const person = ({ id, username, displayName, avatarId }) => ({
          id,
          username,
          displayName,
          avatarId: avatarId ?? null,
        });
        const group = {
          id,
          name: body.name ?? null,
          ownerId: user.id,
          members: [person(user), ...known.map(person)],
          readSeq: "0",
        };
        state.groups.push(group);
        state.messages.set(id, []);
        return json(response, 200, { ...groupDTO(group, user.id), reused: false });
      }
      const groupPath = /^\/api\/dms\/([^/]+)\/(group|members)(?:\/([^/]+))?$/.exec(path);
      if (groupPath) {
        if (!user) return reject(response, 401, "Sign in required.");
        const group = state.groups.find(
          (item) => item.id === groupPath[1] && item.members.some((member) => member.id === user.id),
        );
        if (!group) return reject(response, 404, "conversation not found");
        if (groupPath[2] === "group" && method === "PATCH") {
          group.name = String(body.name ?? "").trim() || null;
          return json(response, 200, groupDTO(group, user.id));
        }
        if (groupPath[2] === "members" && method === "POST" && !groupPath[3]) {
          for (const name of body.usernames ?? []) {
            const account = accounts.find((item) => item.username === String(name).toLowerCase());
            if (!account) return reject(response, 404, "account not found");
            if (group.members.some((member) => member.id === account.id)) continue;
            if (group.members.length >= 10)
              return json(response, 400, { error: "groups hold up to 10 people", code: "group_full" });
            const { id, username, displayName, avatarId } = account;
            group.members.push({ id, username, displayName, avatarId: avatarId ?? null });
          }
          return json(response, 200, groupDTO(group, user.id));
        }
        if (groupPath[2] === "members" && method === "DELETE" && groupPath[3]) {
          if (groupPath[3] !== user.id && group.ownerId !== user.id)
            return json(response, 403, { error: "only the group's owner can remove people", code: "group_owner_only" });
          if (!group.members.some((member) => member.id === groupPath[3]))
            return reject(response, 404, "member not found");
          group.members = group.members.filter((member) => member.id !== groupPath[3]);
          if (group.ownerId === groupPath[3] && group.members.length) group.ownerId = group.members[0].id;
          return json(response, 204);
        }
      }
      const directAnswer = /^\/api\/dms\/([^/]+)\/(accept|decline)$/.exec(path);
      if (directAnswer && method === "POST") {
        if (!user) return reject(response, 401, "Sign in required.");
        const conversation = state.directs.find((item) => item.id === directAnswer[1] && !item.declined);
        if (directAnswer[2] === "accept") {
          if (!conversation) return reject(response, 404, "Conversation not found.");
          if (conversation.status === "incoming") conversation.status = "accepted";
          return json(response, 200, directDTO(conversation));
        }
        const declined = state.directs.find((item) => item.id === directAnswer[1] && item.status === "incoming");
        if (!declined) return reject(response, 404, "Request not found.");
        declined.declined = true;
        return json(response, 204);
      }
      if (path === "/api/blocks" && method === "GET") {
        if (!user) return reject(response, 401, "Sign in required.");
        return json(response, 200, {
          blocks: state.blocks
            .map((id) => [...accounts, stranger].find((account) => account.id === id))
            .map(({ id, username, displayName, avatarId }) => ({ id, username, displayName, avatarId })),
        });
      }
      const blockPath = /^\/api\/blocks\/([^/]+)$/.exec(path);
      if (blockPath && (method === "PUT" || method === "DELETE")) {
        if (!user) return reject(response, 401, "Sign in required.");
        const target = [...accounts, stranger].find((account) => account.id === blockPath[1]);
        if (!target) return reject(response, 404, "Account not found.");
        if (target.id === user.id) return reject(response, 400, "You can't block yourself.");
        state.blocks = state.blocks.filter((id) => id !== target.id);
        if (method === "PUT") {
          state.blocks.unshift(target.id);
          // Blocking a requester declines their request.
          for (const conversation of state.directs)
            if (conversation.peer.id === target.id && conversation.status === "incoming") conversation.declined = true;
        }
        return json(response, 204);
      }
      if (path === "/api/account/privacy") {
        if (!user) return reject(response, 401, "Sign in required.");
        if (method === "PUT") {
          if (!["anyone", "spaces", "nobody"].includes(body.directMessages) || Object.keys(body).length !== 1)
            return reject(response, 400, "directMessages must be anyone, spaces or nobody");
          state.dmPolicy = body.directMessages;
        }
        return json(response, 200, { directMessages: state.dmPolicy });
      }
      const directRead = /^\/api\/dms\/([^/]+)\/read$/.exec(path);
      if (directRead && method === "POST") {
        if (!user) return reject(response, 401, "Sign in required.");
        const conversation =
          state.directs.find((item) => item.id === directRead[1]) ??
          state.groups.find(
            (item) => item.id === directRead[1] && item.members.some((member) => member.id === user.id),
          );
        if (!conversation) return reject(response, 404, "Conversation not found.");
        if (!/^(0|[1-9]\d*)$/.test(body.seq)) return reject(response, 400, "Invalid cursor.");
        const head = BigInt(channelHead(conversation.id));
        const bounded = BigInt(body.seq) > head ? head : BigInt(body.seq);
        // Like the API: reads only advance; Mark unread sets the position exactly.
        if (body.markUnread === true || bounded > BigInt(conversation.readSeq)) conversation.readSeq = String(bounded);
        return json(response, 204);
      }
      // Spaces where someone is in voice, for the clients' rail badges.
      if (path === "/api/spaces/voice-activity" && method === "GET" && user)
        return json(response, 200, {
          spaceIds: [
            ...new Set(
              [...state.media]
                .filter(([, room]) => room.participants?.length)
                .map(([channelId]) => channelFor(channelId)?.spaceId)
                .filter(Boolean),
            ),
          ],
        });
      // Opt-in channel read state (control `channelReads`), so other runs keep
      // their unread behavior: the unread snapshot and channel reads.
      if (path === "/api/spaces/unread" && method === "GET" && user && state.channelReads)
        return json(response, 200, {
          // Like the API: only channels with something new, and only spaces with such channels.
          spaces: [
            {
              id: ids.space,
              channels: Object.entries(state.channelReads)
                .filter(([id, readSeq]) => BigInt(channelHead(id)) > BigInt(readSeq))
                .map(([id, readSeq]) => ({
                  id,
                  lastSeq: channelHead(id),
                  readSeq,
                  ...(state.channelMentions?.[id] ? { mentionCount: state.channelMentions[id] } : {}),
                })),
            },
          ].filter((space) => space.channels.length),
          // With feedback-team state too, keep the separate waiting-report count.
          feedbackWaiting: user.feedbackTeam
            ? (state.feedback ?? []).filter((report) => !report.answered && !report.archived).length
            : 0,
          // push::badge::count is the accessible activity count, not channel heads or feedback.
          badgeCount: inboxFor(user).filter((item) => item.unread).length,
        });
      const channelRead = /^\/api\/spaces\/([^/]+)\/channels\/([^/]+)\/read$/.exec(path);
      if (channelRead && method === "POST" && user && state.channelReads) {
        const [, , channelId] = channelRead;
        state.channelReadLog.push({ channelId, seq: body.seq, ...(body.markUnread ? { markUnread: true } : {}) });
        if (body.markUnread === true || BigInt(body.seq) > BigInt(state.channelReads[channelId] ?? "0"))
          state.channelReads[channelId] = body.seq;
        if (state.channelMentions && BigInt(body.seq) >= BigInt(channelHead(channelId)))
          delete state.channelMentions[channelId];
        return json(response, 204);
      }
      // Only with feedback-team state, so other runs keep their unread behavior.
      if (path === "/api/spaces/unread" && method === "GET" && user?.feedbackTeam)
        return json(response, 200, {
          spaces: [],
          feedbackWaiting: (state.feedback ?? []).filter((report) => !report.answered && !report.archived).length,
          badgeCount: inboxFor(user).filter((item) => item.unread).length,
        });
      if (path === "/api/feedback" && method === "GET") {
        if (!user?.feedbackTeam) return reject(response, 404, "resource not found");
        const archived = url.searchParams.get("archived") === "true";
        return json(response, 200, {
          reports: (state.feedback ?? []).filter((report) => report.archived === archived),
          cursor: null,
        });
      }
      if (path === "/api/feedback/archive" && method === "PUT") {
        if (!user?.feedbackTeam) return reject(response, 404, "resource not found");
        for (const report of state.feedback ?? [])
          if (report.channel.id === body?.channelId && report.threadRootId === body?.threadRootId)
            report.archived = body?.archived === true;
        return json(response, 204);
      }
      if (path === "/api/account/me")
        return user ? json(response, 200, user) : reject(response, 401, "Sign in required.");
      if (path === "/api/account/avatar/history" && method === "GET") {
        if (!user) return reject(response, 401, "Sign in required.");
        const assets = [...state.assets]
          .reverse()
          .filter(([, asset]) => asset.ownerId === user.id && asset.purpose === "avatar");
        const cursor = url.searchParams.get("cursor");
        const start = cursor === null ? 0 : assets.findIndex(([id]) => id === cursor) + 1;
        const pictures = (cursor !== null && start === 0 ? [] : assets.slice(start))
          .filter(([, asset]) => asset.completed && !asset.deleted)
          .map(([id, asset]) => ({ avatarAsset: id, avatarUrl: asset.url }));
        return json(response, 200, {
          pictures: pictures.slice(0, 40),
          nextCursor: pictures.length > 40 ? pictures[39].avatarAsset : null,
        });
      }
      if (path === "/api/account/avatar/regenerate" && method === "POST") {
        if (!user) return reject(response, 401, "Sign in required.");
        const before = state;
        if (holdAvatarRegeneration)
          await new Promise((resolve) => {
            const release = () => {
              heldAvatarRegenerations.delete(release);
              response.off("close", release);
              resolve();
            };
            heldAvatarRegenerations.add(release);
            response.once("close", release);
          });
        if (response.destroyed) return;
        if (state !== before) return reject(response, 409, "TEST FIXTURE: reset during regeneration.");
        // Deterministic, visibly different artwork for UI checks, not random production selection.
        const current = identity(request);
        if (current.avatarAsset) return reject(response, 409, "custom avatar present");
        return json(response, 200, commitProfile({ ...current, avatarId: current.avatarId === 0 ? 31 : 0 }));
      }
      if (path === "/api/whats-new" && method === "GET") {
        if (state.releaseHighlightsDelay)
          await new Promise((resolve) => setTimeout(resolve, state.releaseHighlightsDelay));
        return state.releaseHighlights
          ? json(response, 200, state.releaseHighlights)
          : reject(response, 502, "TEST FIXTURE: release highlights unavailable.");
      }
      if (path === "/api/auth/email/request" && method === "POST") {
        if (!String(body.email ?? "").includes("@")) return reject(response, 400, "Enter a valid email address.");
        const challengeId = randomUUID();
        state.challenges.set(challengeId, 3);
        return json(response, 200, { challengeId });
      }
      if (path === "/api/auth/email/verify" && method === "POST") {
        const attempts = state.challenges.get(body.challengeId) ?? 0;
        if (!attempts || body.code !== "ABC234") {
          state.challenges.set(body.challengeId, Math.max(0, attempts - 1));
          return json(response, 401, { error: "Incorrect code.", attemptsRemaining: Math.max(0, attempts - 1) });
        }
        state.challenges.delete(body.challengeId);
        return json(
          response,
          200,
          { account: state.account, token: "fixture-owner-token" },
          { "set-cookie": "caper_fixture=owner; Path=/; SameSite=Lax" },
        );
      }
      if (path === "/api/auth/logout" && method === "POST")
        return json(response, 204, undefined, { "set-cookie": "caper_fixture=; Max-Age=0; Path=/" });
      if (path === "/api/account/typing-status" && (method === "GET" || method === "PUT")) {
        if (!user) return reject(response, 401, "Sign in required.");
        if (method === "PUT") {
          const emojis = Array.isArray(body.emojis) ? body.emojis : null;
          const verb = typeof body.verb === "string" ? body.verb.trim() || null : null;
          if (!emojis || emojis.length > 3 || (verb && [...verb].length > 24))
            return reject(response, 400, "invalid typing status");
          state.typingStatus = { emojis, verb };
        }
        return json(response, 200, state.typingStatus);
      }
      if (path === "/api/account/profile" && method === "POST") {
        if (!user) return reject(response, 401, "Sign in required.");
        const username = typeof body.username === "string" ? body.username.trim().toLowerCase() : "";
        const displayName = typeof body.displayName === "string" ? body.displayName.trim() : "";
        if (
          !/^[a-z0-9_]{3,32}$/.test(username) ||
          !displayName ||
          [...displayName].length > 64 ||
          /[\p{Cc}]/u.test(displayName)
        )
          return reject(response, 400, "invalid profile");
        if (
          [state.account, ...state.profileAccounts.values()].some(
            (person) => person.id !== user.id && person.username === username,
          )
        )
          return reject(response, 409, "username unavailable");
        let picture = {};
        if (body.avatar !== undefined && body.avatar !== null) {
          const avatar = body.avatar;
          const validID = (id) => Number.isInteger(id) && id >= 0 && id < 800;
          if (
            !avatar ||
            typeof avatar !== "object" ||
            Array.isArray(avatar) ||
            !validID(avatar.avatarId) ||
            !(avatar.expectedAvatarId === null || validID(avatar.expectedAvatarId)) ||
            !(avatar.avatarAsset === null || typeof avatar.avatarAsset === "string") ||
            !(avatar.expectedAvatarAsset === null || typeof avatar.expectedAvatarAsset === "string")
          )
            return reject(response, 400, "invalid avatar");
          if (
            (user.avatarId ?? null) !== avatar.expectedAvatarId ||
            (user.avatarAsset ?? null) !== avatar.expectedAvatarAsset
          )
            return json(response, 409, {
              error: "Your picture changed elsewhere. Reopen your profile to refresh.",
              code: "profile_changed",
            });
          const asset = avatar.avatarAsset === null ? null : state.assets.get(avatar.avatarAsset);
          if (
            avatar.avatarAsset !== null &&
            (!asset || asset.ownerId !== user.id || asset.purpose !== "avatar" || !asset.completed || asset.deleted)
          )
            return reject(response, 404, "Profile picture is unavailable.");
          picture = { avatarId: avatar.avatarId, avatarAsset: avatar.avatarAsset, avatarUrl: asset?.url ?? null };
        }
        return json(response, 200, commitProfile({ ...user, username, displayName, ...picture }));
      }
      if (path === "/api/chat/session" && method === "POST") {
        const token = `fixture-chat-${randomUUID()}`;
        const requestedName = typeof body.name === "string" ? body.name.trim() : "";
        const name = user ? user.displayName : requestedName;
        if (!name || [...name].length > 64 || /[\p{Cc}]/u.test(name)) return reject(response, 400, "invalid name");
        const who = user ? author(user) : { id: randomUUID().replaceAll("-", "").slice(0, 12), name, isGuest: true };
        state.chatSessions.set(token, who);
        return json(response, 200, { token, author: who });
      }
      const mediaChannel = /^\/api\/channels\/([^/]+)\/media\//.exec(path);
      if (mediaChannel && !canParticipate(channelFor(mediaChannel[1]), user))
        return reject(response, 404, "resource not found");
      if (/^\/api\/(?:channels\/[^/]+\/)?media\/status$/.test(path)) return json(response, 200, { enabled: true });
      if (/^\/api\/(?:channels\/[^/]+\/)?media\//.test(path))
        return reject(response, 503, "TEST FIXTURE: no real media engine or SFU is connected.");
      if (path === "/api/chat/forward-destinations" && method === "GET") {
        if (!user) return reject(response, 401, "Sign in required.");
        const channels = [
          ...state.spaces.flatMap((detail) => detail.channels),
          ...state.directs.filter((direct) => !direct.declined).map((direct) => channelFor(direct.id)),
        ];
        return json(response, 200, {
          destinations: channels
            .filter((channel) => canParticipate(channel, user))
            .map((channel) => ({
              id: channel.id,
              name: channel.name,
              ...(!channel.direct ? { spaceId: channel.spaceId } : {}),
              spaceName: spaceFor(channel.spaceId).name,
              direct: !!channel.direct,
            })),
        });
      }
      const forwardPath = /^\/api\/chat\/channels\/([^/]+)\/forwards(?:\/([^/]+)\/thread)?$/.exec(path);
      if (forwardPath) {
        const channel = channelFor(forwardPath[1]);
        if (!canRead(channel, user)) return reject(response, 404, "resource not found");
        if (method === "GET" && forwardPath[2]) {
          const wrapper = state.messages.get(channel.id)?.find((message) => message.id === forwardPath[2]);
          const original = wrapper && messageFor(state.forwardSources.get(wrapper.id));
          const source = original && !original.deletedAt && channelFor(original.channelId) ? original : null;
          if (!wrapper || wrapper.deletedAt || !state.forwardSources.has(wrapper.id))
            return reject(response, 404, "Forward not found.");
          const before = url.searchParams.get("before");
          if (before !== null && (!/^(0|[1-9]\d*)$/.test(before) || BigInt(before) > 9223372036854775807n))
            return reject(response, 400, "invalid cursor");
          const replies = source
            ? state.messages
                .get(source.channelId)
                .filter(
                  (message) =>
                    message.threadRootId === source.id && (before === null || BigInt(message.seq) < BigInt(before)),
                )
            : [];
          return json(response, 200, {
            root: source ? sharedMessage(source) : null,
            messages: replies.slice(-50).map(sharedMessage),
            cursor: source ? channelHead(source.channelId) : "0",
            hasMore: replies.length > 50,
            source:
              source && canRead(channelFor(source.channelId), user)
                ? {
                    spaceId: channelFor(source.channelId).direct ? null : channelFor(source.channelId).spaceId,
                    message: source,
                  }
                : null,
          });
        }
        if (method === "POST" && !forwardPath[2]) {
          if (!canParticipate(channel, user) || !canRead(channelFor(body.sourceChannelId), user))
            return reject(response, 404, "resource not found");
          const who = state.chatSessions.get(request.headers["x-caper-chat-token"]);
          if (!who || who.isGuest || who.id !== user?.id) return reject(response, 401, "Messaging session required.");
          const selected = state.messages
            .get(body.sourceChannelId)
            ?.find((message) => message.id === body.sourceMessageId);
          const source = selected && messageFor(state.forwardSources.get(selected.id) ?? selected.id);
          if (!source || source.deletedAt || selected.deletedAt || !channelFor(source.channelId))
            return reject(response, 404, "Original not found.");
          const text = body.text === undefined ? "" : body.text;
          if (
            Object.keys(body).some(
              (key) => !["sourceChannelId", "sourceMessageId", "clientMessageId", "text"].includes(key),
            ) ||
            typeof body.clientMessageId !== "string" ||
            !/^[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i.test(body.clientMessageId) ||
            typeof text !== "string" ||
            (text !== "" && !text.trim()) ||
            [...text].length > 4000 ||
            /[\u0000-\u0008\u000b-\u001f\u007f-\u009f]/u.test(text)
          )
            return reject(response, 400, "Invalid forward.");
          // Forwards are sends: blocks and message requests gate them the same way.
          const conversation = channel.direct ? state.directs.find((item) => item.id === channel.id) : undefined;
          if (conversation && state.blocks.includes(conversation.peer.id))
            return json(response, 403, { error: "Unblock this person to message them.", code: "dm_blocked" });
          if (conversation?.status === "incoming") Object.assign(conversation, { status: "accepted", declined: false });
          const clientMessageId = body.clientMessageId.toLowerCase();
          const key = `${channel.id}:${clientMessageId}`;
          const previous = state.sendKeys.get(key);
          if (previous)
            return previous.token === request.headers["x-caper-chat-token"] &&
              previous.text === text &&
              previous.source === source.id
              ? json(response, 200, {
                  ...previous.message,
                  forward: snapshot(previous.message.deletedAt ? null : source),
                })
              : reject(response, 409, "Message ID already used.");
          const seq = String(BigInt(channelHead(channel.id)) + 1n);
          const mentions = mentionsFor(channel, text);
          const wrapper = {
            id: randomUUID().replaceAll("-", "").slice(0, 15),
            channelId: channel.id,
            seq,
            author: who,
            content: { version: 1, type: "text", text, ...(mentions.length ? { mentions } : {}) },
            createdAt: new Date().toISOString(),
            clientMessageId,
            forward: snapshot(source),
            forwardSeq: seq,
          };
          state.messages.set(channel.id, [...(state.messages.get(channel.id) ?? []), wrapper]);
          state.forwardSources.set(wrapper.id, source.id);
          state.sendKeys.set(key, {
            token: request.headers["x-caper-chat-token"],
            text,
            source: source.id,
            message: wrapper,
          });
          created(wrapper);
          const uncertain = takeFailure(path, method, true);
          if (uncertain)
            return reject(response, uncertain.status, uncertain.error ?? "TEST FIXTURE: requested failure.");
          return json(response, 200, wrapper);
        }
      }
      const editing = /^\/api\/chat\/channels\/([^/]+)\/messages\/([^/]+)(\/versions)?$/.exec(path);
      if (editing && (method === "GET" || ((method === "PUT" || method === "DELETE") && !editing[3]))) {
        const channel = channelFor(editing[1]);
        if (!user || !channel || !canRead(channel, user) || (method !== "GET" && !canParticipate(channel, user)))
          return reject(response, 404, "resource not found");
        const message = state.messages.get(channel.id)?.find((message) => message.id === editing[2]);
        if (!message) return reject(response, 404, "Message not found.");
        if (method === "DELETE") {
          const who = state.chatSessions.get(request.headers["x-caper-chat-token"]);
          if (!who || who.isGuest || who.id !== user.id) return reject(response, 401, "Messaging session required.");
          if (message.author.id !== who.id) return reject(response, 403, "only the author can delete this message");
          return json(response, 200, remove(channel, message, who));
        }
        if (message.deletedAt && (method === "PUT" || editing[3])) return reject(response, 404, "Message not found.");
        if (method === "PUT") {
          if (message.forward) return reject(response, 404, "Message not found.");
          const who = state.chatSessions.get(request.headers["x-caper-chat-token"]);
          if (!who || who.isGuest || who.id !== user.id) return reject(response, 401, "Messaging session required.");
          if (message.author.id !== who.id) return reject(response, 403, "only the author can edit this message");
          if (
            Object.keys(body).length !== 2 ||
            !Number.isSafeInteger(body.expectedRevision) ||
            body.expectedRevision < 1 ||
            typeof body.text !== "string" ||
            !body.text.trim() ||
            [...body.text].length > 4000 ||
            /[\u0000-\u0008\u000b-\u001f\u007f-\u009f]/u.test(body.text)
          )
            return reject(response, 400, "Invalid message edit.");
          const revision = message.revision ?? 1;
          if (body.expectedRevision !== revision)
            return revision === body.expectedRevision + 1 && message.content.text === body.text
              ? json(response, 200, message)
              : reject(response, 409, "message changed; reload it before editing again");
          if (message.content.text !== body.text) {
            const recent = (state.messages.get(channel.id) ?? [])
              .filter((row) => row.author.id === who.id)
              .flatMap((row) => state.versions.get(row.id) ?? [])
              .filter((version) => version.revision > 1 && Date.parse(version.createdAt) > Date.now() - 60_000).length;
            if (recent >= 30) return reject(response, 429, "editing too quickly; try again shortly");
          }
          return json(response, 200, edit(message, body.text));
        }
        if (!editing[3]) return json(response, 200, message);
        const before = url.searchParams.get("before");
        if (before !== null && (!/^[1-9]\d*$/.test(before) || !Number.isSafeInteger(Number(before))))
          return reject(response, 400, "invalid message revision");
        const versions = (
          state.versions.get(message.id) ?? [{ revision: 1, content: message.content, createdAt: message.createdAt }]
        )
          .filter((version) => before === null || version.revision < Number(before))
          .toReversed();
        return json(response, 200, {
          messageId: message.id,
          versions: versions.slice(0, 50),
          hasMore: versions.length > 50,
        });
      }
      const reaction = /^\/api\/chat\/channels\/([^/]+)\/messages\/([^/]+)\/reactions$/.exec(path);
      if (reaction && method === "PUT") {
        const channel = channelFor(reaction[1]);
        if (!channel || !canParticipate(channel, user)) return reject(response, 404, "resource not found");
        const who = state.chatSessions.get(request.headers["x-caper-chat-token"]);
        if (!who || who.isGuest) return reject(response, 401, "Messaging session required.");
        if (typeof body.emoji !== "string" || !body.emoji || typeof body.active !== "boolean")
          return reject(response, 400, "Invalid fixture reaction.");
        const message = state.messages.get(channel.id)?.find((message) => message.id === reaction[2]);
        if (!message) return reject(response, 404, "Message not found.");
        return json(response, 200, react(channel.id, message, body.emoji, who.id, body.active));
      }
      if (reaction && method === "GET") {
        // Who reacted: same read access as history, people in reaction order.
        const channel = channelFor(reaction[1]);
        if (!channel || !canRead(channel, user)) return reject(response, 404, "resource not found");
        const message = state.messages.get(channel.id)?.find((message) => message.id === reaction[2]);
        if (!message) return reject(response, 404, "Message not found.");
        const person = (id) =>
          id === state.account.id ? state.account : accounts.find((account) => account.id === id);
        return json(response, 200, {
          messageId: message.id,
          reactionSeq: message.reactionSeq ?? "0",
          reactions: (message.reactions ?? []).map(({ emoji, authorIds }) => ({
            emoji,
            authors: authorIds.map((id) => ({
              id,
              username: person(id)?.username ?? null,
              displayName: person(id)?.displayName ?? null,
              avatarId: person(id)?.avatarId ?? null,
            })),
          })),
        });
      }
      const pinPath = /^\/api\/chat\/channels\/([^/]+)\/messages\/([^/]+)\/pin$/.exec(path);
      if (pinPath && method === "PUT") {
        const channel = channelFor(pinPath[1]);
        if (!channel || !canParticipate(channel, user)) return reject(response, 404, "resource not found");
        const who = state.chatSessions.get(request.headers["x-caper-chat-token"]);
        if (!who || who.isGuest) return reject(response, 401, "Messaging session required.");
        if (typeof body.active !== "boolean" || Object.keys(body).length !== 1)
          return reject(response, 400, "Invalid fixture pin.");
        const message = state.messages.get(channel.id)?.find((message) => message.id === pinPath[2]);
        if (!message) return reject(response, 404, "Message not found.");
        if (
          body.active &&
          !message.pin &&
          (state.messages.get(channel.id) ?? []).filter((message) => message.pin).length >= 100
        )
          return reject(response, 409, "Channel pin limit reached (100).");
        return json(response, 200, pin(channel.id, message, who, body.active));
      }
      // Thread read state, per account: roots with replies from others after
      // what you read, each with its first unread reply's seq.
      const unreadThreads = /^\/api\/chat\/channels\/([^/]+)\/threads\/unread$/.exec(path);
      if (unreadThreads && method === "GET") {
        const channel = channelFor(unreadThreads[1]);
        if (!canRead(channel, user)) return reject(response, user ? 404 : 401, "resource not found");
        const first = new Map();
        for (const reply of state.messages.get(channel.id) ?? []) {
          if (!reply.threadRootId || reply.deletedAt || reply.author?.id === user.id) continue;
          const read = BigInt(state.threadReads?.get(`${user.id}:${reply.threadRootId}`) ?? "0");
          const seen = first.get(reply.threadRootId);
          if (BigInt(reply.seq) > read && (!seen || BigInt(reply.seq) < BigInt(seen)))
            first.set(reply.threadRootId, reply.seq);
        }
        return json(response, 200, {
          threads: [...first].map(([rootId, seq]) => ({ rootId, seq })),
        });
      }
      const threadRead = /^\/api\/chat\/channels\/([^/]+)\/messages\/([^/]+)\/thread\/read$/.exec(path);
      if (threadRead && method === "PUT") {
        const channel = channelFor(threadRead[1]);
        if (!canRead(channel, user)) return reject(response, user ? 404 : 401, "resource not found");
        if (!/^(0|[1-9]\d*)$/.test(body.seq)) return reject(response, 400, "Invalid cursor.");
        state.threadReads ??= new Map();
        const key = `${user.id}:${threadRead[2]}`;
        if (body.markUnread === true || BigInt(body.seq) > BigInt(state.threadReads.get(key) ?? "0"))
          state.threadReads.set(key, body.seq);
        return json(response, 204);
      }
      // Message links: like the API, a reader who can't see the original gets the same 404 as for none.
      const linked = /^\/api\/chat\/message-links\/([^/]+)\/([^/]+)$/.exec(path);
      if (linked && method === "GET") {
        const channel = channelFor(linked[1]);
        const message =
          channel && canRead(channel, user, false)
            ? (state.messages.get(channel.id) ?? []).find((item) => item.id === linked[2])
            : undefined;
        if (!message) return reject(response, 404, "message not found");
        return json(response, 200, { spaceId: channel.direct ? null : channel.spaceId, message });
      }
      const thread = /^\/api\/chat\/channels\/([^/]+)\/messages\/([^/]+)\/thread$/.exec(path);
      if (thread && method === "GET") {
        if (holdThreads) {
          await new Promise((resolve) => {
            const release = () => {
              heldThreads.delete(release);
              response.off("close", release);
              resolve();
            };
            heldThreads.add(release);
            response.once("close", release);
          });
          if (response.destroyed) return;
        }
        const channel = channelFor(thread[1]);
        if (!canRead(channel, user)) return reject(response, user ? 404 : 401, "resource not found");
        const messages = state.messages.get(thread[1]) ?? [];
        const root = messages.find((message) => message.id === thread[2] && !message.threadRootId);
        if (!root) return reject(response, 404, "Thread not found.");
        const page = historyWindow(
          messages.filter((message) => message.threadRootId === root.id),
          url,
        );
        if (page.error) return reject(response, page.status, page.error);
        return json(response, 200, {
          root,
          ...page,
          cursor: channelHead(channel.id),
        });
      }
      const chat = /^\/api\/chat\/channels\/([^/]+)\/messages$/.exec(path);
      if (path === "/api/chat/general" || chat) {
        const channel = channelFor(chat?.[1] ?? ids.demo);
        if (!channel) return reject(response, 404, "Channel not found.");
        if (channel.id !== ids.demo && !user) return reject(response, 401, "Sign in required.");
        if (!canRead(channel, user) || (method === "POST" && !canParticipate(channel, user)))
          return reject(response, 404, "resource not found");
        if (method === "GET" && holdHistory) {
          await new Promise((resolve) => {
            const release = () => {
              heldHistory.delete(release);
              response.off("close", release);
              resolve();
            };
            heldHistory.add(release);
            response.once("close", release);
          });
          if (response.destroyed) return;
        }
        // Pause before persistence and gateway fanout, not just the HTTP ack.
        if (method === "POST" && holdSends) {
          await new Promise((resolve) => {
            const release = () => {
              heldSends.delete(release);
              response.off("close", release);
              resolve();
            };
            heldSends.add(release);
            response.once("close", release);
          });
          if (response.destroyed) return;
        }
        const messages = state.messages.get(channel.id) ?? [];
        if (method === "POST") {
          const who = state.chatSessions.get(request.headers["x-caper-chat-token"]);
          if (!who) return reject(response, 401, "Messaging session required.");
          const conversation = channel.direct ? state.directs.find((item) => item.id === channel.id) : undefined;
          if (conversation && state.blocks.includes(conversation.peer.id))
            return json(response, 403, { error: "Unblock this person to message them.", code: "dm_blocked" });
          if (conversation?.status === "incoming") Object.assign(conversation, { status: "accepted", declined: false });
          const attachmentIds = body.attachmentIds ?? [];
          if (
            !Array.isArray(attachmentIds) ||
            attachmentIds.length > 10 ||
            attachmentIds.some((id) => {
              const asset = state.assets.get(id);
              return asset?.channelId !== channel.id || !asset.attachment;
            })
          )
            return reject(response, 400, "Invalid attachments.");
          // The API validates every field; the fixture checks the shape clients send.
          const gif = body.gif ?? undefined;
          if (
            gif !== undefined &&
            (attachmentIds.length ||
              !gif ||
              gif.provider !== "klipy" ||
              !["gif", "sticker"].includes(gif.kind) ||
              typeof gif.slug !== "string" ||
              !Number.isInteger(gif.width) ||
              !Number.isInteger(gif.height) ||
              (typeof gif.gif !== "string" && typeof gif.webp !== "string"))
          )
            return reject(response, 400, "invalid gif");
          if (
            typeof body.clientMessageId !== "string" ||
            !/^[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i.test(body.clientMessageId) ||
            typeof body.text !== "string" ||
            (!body.text.trim() && !attachmentIds.length && !gif) ||
            [...body.text].length > 4000 ||
            /[\u0000-\u0008\u000b-\u001f\u007f-\u009f]/u.test(body.text)
          )
            return reject(response, 400, "Enter a message of at most 4,000 characters.");
          // Rust parses UUIDs and serializes them lowercase; do not echo Swift's casing.
          const clientMessageId = body.clientMessageId.toLowerCase();
          const key = `${channel.id}:${clientMessageId}`;
          const previous = state.sendKeys.get(key);
          if (previous)
            return previous.token === request.headers["x-caper-chat-token"] &&
              previous.text === body.text &&
              JSON.stringify(previous.message.content.gif ?? null) === JSON.stringify(gif ?? null) &&
              JSON.stringify(previous.message.content.attachments?.map((attachment) => attachment.id) ?? []) ===
                JSON.stringify(attachmentIds) &&
              previous.message.threadRootId === body.threadRootId &&
              previous.message.replyTo?.id === body.replyToId &&
              (previous.message.broadcast ?? false) === (body.broadcast ?? false)
              ? json(response, 200, previous.message)
              : reject(response, 409, "Message ID already used.");
          const root = body.threadRootId
            ? messages.find((message) => message.id === body.threadRootId && !message.threadRootId)
            : undefined;
          if (body.threadRootId && !root) return reject(response, 404, "Thread not found.");
          if (body.broadcast && !root) return reject(response, 400, "Only replies can broadcast.");
          const target =
            body.replyToId === undefined
              ? undefined
              : messages.find(
                  (message) =>
                    message.id === body.replyToId &&
                    (root
                      ? message.id === root.id || message.threadRootId === root.id
                      : !message.threadRootId || message.broadcast),
                );
          if (body.replyToId !== undefined && !target) return reject(response, 404, "Message not found.");
          const mentions = mentionsFor(channel, body.text);
          const message = {
            id: randomUUID().replaceAll("-", "").slice(0, 15),
            channelId: channel.id,
            seq: String(BigInt(channelHead(channel.id)) + 1n),
            author: who,
            content: {
              version: 1,
              type: "text",
              text: body.text,
              ...(mentions.length ? { mentions } : {}),
              ...(gif ? { gif: clone(gif) } : {}),
              ...(attachmentIds.length
                ? {
                    attachments: attachmentIds.map((id) => ({
                      ...state.assets.get(id).attachment,
                      ...(state.assets.get(id).mediaKind
                        ? {
                            // Like assets::sign_one; direct loopback media avoids
                            // the web dev server's image-navigation fallback.
                            url: state.assets.get(id).url,
                            ...(state.assets.get(id).preview
                              ? { previewUrl: state.assets.get(id).url.replace(/fixture-file$/, "fixture-preview") }
                              : {}),
                          }
                        : {}),
                      ...(body.spoilerAttachmentIds?.includes(id) ? { spoiler: true } : {}),
                    })),
                  }
                : {}),
            },
            createdAt: new Date().toISOString(),
            clientMessageId,
          };
          if (target) {
            const text =
              target.content.text ||
              (target.forward
                ? "Forwarded message"
                : target.content.gif
                  ? target.content.gif.kind === "sticker"
                    ? "Sticker"
                    : "GIF"
                  : "");
            const characters = Array.from(text);
            message.replyTo = {
              id: target.id,
              author: clone(target.author),
              text: characters.slice(0, 200).join(""),
              ...(characters.length > 200 ? { fullText: text } : {}),
              hasAttachments: !!target.content.attachments?.length,
              ...(target.content.attachments ? { attachments: clone(target.content.attachments) } : {}),
              ...(target.threadRootId ? { threadRootId: target.threadRootId } : {}),
            };
          }
          if (root) {
            const participants = [...(root.thread?.participants ?? [])];
            const index = participants.findIndex((person) => person.id === who.id);
            if (index >= 0) participants[index] = who;
            else if (participants.length < 5) participants.push(who);
            root.thread = { replyCount: (root.thread?.replyCount ?? 0) + 1, participants, seq: message.seq };
            Object.assign(message, {
              threadRootId: root.id,
              broadcast: body.broadcast ?? false,
              thread: clone(root.thread),
            });
          }
          // A team reply in a report's thread answers it, as on the API.
          if (root && user?.feedbackTeam)
            for (const report of state.feedback ?? [])
              if (report.channel.id === channel.id && report.threadRootId === root.id)
                Object.assign(report, { answered: true, replyCount: root.thread.replyCount });
          messages.push(message);
          state.messages.set(channel.id, messages);
          state.sendKeys.set(key, { token: request.headers["x-caper-chat-token"], text: body.text, message });
          if (body.suppressEmbeds === true) message.content.suppressEmbeds = true;
          created(message);
          projectForwards(message);
          transcribe(message);
          unfurl(message);
          return json(response, 200, message);
        }
        const page = historyWindow(
          messages.filter((message) => !message.threadRootId || message.broadcast),
          url,
        );
        if (page.error) return reject(response, page.status, page.error);
        const pinnedMessages = messages
          .filter((message) => message.pin)
          .sort((a, b) => (BigInt(a.pinSeq) > BigInt(b.pinSeq) ? -1 : 1));
        return json(response, 200, {
          space: spaceFor(channel.spaceId),
          channel,
          ...page,
          pinnedMessages,
          cursor: channelHead(channel.id),
          ...(visiting(channel, user) ? { visitor: true } : {}),
        });
      }
      // Joining by invite link, like apps/api/src/spaces/invite_links.rs:
      // preview, then join (members get the same answer without using it).
      const invitePath = /^\/api\/invites\/([A-Za-z0-9]{10})(\/join)?$/.exec(path);
      if (invitePath) {
        if (!user) return reject(response, 401, "Sign in required.");
        const [, code, joining] = invitePath;
        const [spaceId, link] =
          [...state.inviteLinks].flatMap(([spaceId, links]) =>
            links.filter((link) => link.code === code).map((link) => [spaceId, link]),
          )[0] ?? [];
        const detail = state.spaces.find((entry) => entry.space.id === spaceId);
        const live =
          link &&
          !link.revokedAt &&
          (!link.expiresAt || Date.parse(link.expiresAt) > Date.now()) &&
          (link.maxUses === null || link.uses < link.maxUses);
        if (!detail || !live) return reject(response, 404, "invite link is invalid or has expired");
        const member = detail.members.some((entry) => entry.id === user.id);
        if (!joining && method === "GET")
          return json(response, 200, {
            code,
            space: { name: detail.space.name },
            channel: link.channel ? { name: link.channel.name } : null,
            inviter: { username: link.createdBy.username, displayName: link.createdBy.displayName },
            memberCount: detail.members.length,
            expiresAt: link.expiresAt,
            alreadyMember: member,
          });
        if (joining && method === "POST") {
          // The API lands in the link's channel while it is public, else the
          // oldest public one, and joining fulfils a pending invitation.
          const landing =
            detail.channels.find((channel) => !channel.private && channel.id === link.channel?.id) ??
            detail.channels.find((channel) => !channel.private) ??
            null;
          if (!member) {
            link.uses += 1;
            detail.members.push({ ...clone(user), owner: false });
            const invitation = state.invitations.get(`${spaceId}:${user.id}`);
            if (invitation?.status === "pending") invitation.status = "accepted";
          }
          if (landing) state.joins.set(landing.id, [...new Set([...(state.joins.get(landing.id) ?? []), user.id])]);
          return json(response, 200, { space: detail.space, channelId: landing?.id ?? null, joined: !member });
        }
        return reject(response, 405, "method not allowed");
      }
      const spaceIcon = /^\/api\/spaces\/([^/]+)\/icon$/.exec(path);
      if (spaceIcon && method === "DELETE") {
        const detail = state.spaces.find(
          (entry) => entry.space.id === spaceIcon[1] && entry.space.ownerId === user?.id,
        );
        if (!detail) return reject(response, user ? 404 : 401, "resource not found");
        delete detail.space.iconAsset;
        delete detail.space.iconUrl;
        return json(response, 200, detail.space);
      }
      const inviteLinksPath = /^\/api\/spaces\/([^/]+)\/invite-links(?:\/([^/]+))?(\/regenerate)?$/.exec(path);
      if (inviteLinksPath) {
        if (!user) return reject(response, 401, "Sign in required.");
        const [, spaceId, code, regeneration] = inviteLinksPath;
        const detail = state.spaces.find((entry) => entry.space.id === spaceId && entry.space.ownerId === user.id);
        if (!detail) return reject(response, 404, "resource not found");
        const links = state.inviteLinks.get(spaceId) ?? [];
        const live = (link) =>
          !link.revokedAt &&
          (!link.expiresAt || Date.parse(link.expiresAt) > Date.now()) &&
          (link.maxUses === null || link.uses < link.maxUses);
        if (method === "GET" && !code) return json(response, 200, { links: links.filter(live) });
        if (method === "DELETE" && !regeneration) {
          const link = links.find((link) => link.code === code && !link.revokedAt);
          if (!link) return reject(response, 404, "resource not found");
          link.revokedAt = new Date().toISOString();
          return json(response, 204);
        }
        if (method === "POST" && (!code || code === "default" || regeneration)) {
          const previous = regeneration && links.find((link) => link.code === code && !link.revokedAt);
          if (regeneration && !previous) return reject(response, 404, "resource not found");
          const defaults = code === "default" || !!regeneration;
          const maxAge = defaults ? 2_592_000 : (body.maxAge ?? null);
          const maxUses = defaults ? 100 : (body.maxUses ?? null);
          const publicChannels = detail.channels.filter((channel) => !channel.private);
          const selected = code === "default" ? url.searchParams.get("channelId") : body.channelId;
          const channel = regeneration
            ? (publicChannels.find((channel) => channel.id === previous.channel?.id) ?? publicChannels[0] ?? null)
            : selected
              ? publicChannels.find((channel) => channel.id === selected)
              : defaults
                ? (publicChannels[0] ?? null)
                : null;
          if (channel === undefined) return reject(response, 400, "invalid landing channel");
          if (defaults && !regeneration) {
            const existing = links.find(
              (link) =>
                (link.channel?.id ?? null) === (channel?.id ?? null) &&
                link.maxUses === 100 &&
                Date.parse(link.expiresAt) - Date.parse(link.createdAt) === 2_592_000_000,
            );
            if (existing && live(existing)) return json(response, 200, existing);
          }
          const now = Date.now();
          const link = {
            code: randomUUID().replaceAll("-", "").slice(0, 10),
            channel,
            createdBy: state.account,
            uses: 0,
            maxUses,
            createdAt: new Date(now).toISOString(),
            expiresAt: maxAge === null ? null : new Date(now + maxAge * 1000).toISOString(),
          };
          if (previous) previous.revokedAt = new Date(now).toISOString();
          state.inviteLinks.set(spaceId, [link, ...links]);
          return json(response, defaults && !regeneration ? 200 : 201, link);
        }
        return reject(response, 405, "method not allowed");
      }
      if (path === "/api/spaces/order" && method === "PUT") {
        if (!user) return reject(response, 401, "Sign in required.");
        if (!Array.isArray(body.spaces)) return reject(response, 400, "invalid request body");
        (state.spaceOrders ??= new Map()).set(user.id, body.spaces);
        return json(response, 204);
      }
      const spacePath =
        /^\/api\/spaces(?:\/([^/]+))?(?:\/channels\/([^/]+))?(?:\/(channels|members|invitations|invitation|membership)(?:\/([^/]+))?)?$/.exec(
          path,
        );
      if (spacePath) {
        if (!user) return reject(response, 401, "Sign in required.");
        const [, spaceId, channelId, section, memberId] = spacePath;
        if (!spaceId) {
          if (method === "GET")
            return json(response, 200, {
              // The member's saved rail order first, then the rest as created.
              spaces: state.spaces
                .filter((detail) => detail.members.some((member) => member.id === user.id))
                .map((detail) => detail.space)
                .map((space, index) => {
                  const saved = state.spaceOrders?.get(user.id)?.indexOf(space.id) ?? -1;
                  return { space, rank: saved < 0 ? Infinity : saved, index };
                })
                .sort((a, b) => a.rank - b.rank || a.index - b.index)
                .map(({ space }) => space),
              invitations: state.spaces
                .filter((detail) => state.invitations.get(`${detail.space.id}:${user.id}`)?.status === "pending")
                .map((detail) => {
                  const inviter = detail.members.find((member) => member.id === detail.space.ownerId) ?? state.account;
                  return {
                    ...detail.space,
                    inviter: { username: inviter.username, displayName: inviter.displayName },
                  };
                }),
              limits,
            });
          if (method === "POST") {
            const name = typeof body.name === "string" ? body.name.trim() : "";
            if (!name || [...name].length > 80 || /[\p{Cc}]/u.test(name))
              return reject(response, 400, "invalid space name");
            const id = randomUUID().replaceAll("-", "").slice(0, 12);
            const space = { id, name, ownerId: state.account.id };
            const channel = {
              id: randomUUID().replaceAll("-", "").slice(0, 12),
              spaceId: id,
              name: "general",
              private: false,
            };
            state.spaces.push({ space, channels: [channel], members: [{ ...state.account, owner: true }] });
            state.messages.set(channel.id, []);
            state.joins.set(channel.id, [user.id]);
            return json(response, 201, space);
          }
        }
        const detail = state.spaces.find((entry) => entry.space.id === spaceId);
        if (!detail) return reject(response, 404, "resource not found");
        const owner = detail.space.ownerId === user.id;
        const invitationKey = `${spaceId}:${user.id}`;
        if (section === "invitation" && !channelId) {
          const invitation = state.invitations.get(invitationKey);
          if (invitation?.status !== "pending") return reject(response, 404, "resource not found");
          if (method === "POST") {
            invitation.status = "accepted";
            detail.members.push({ ...clone(user), owner: false });
            const starter =
              detail.channels.find((channel) => !channel.private && channel.name === "general") ??
              detail.channels.find((channel) => !channel.private);
            if (starter) state.joins.set(starter.id, [...new Set([...(state.joins.get(starter.id) ?? []), user.id])]);
            return json(response, 200, detail.space);
          }
          if (method === "DELETE") {
            invitation.status = "declined";
            return json(response, 204);
          }
        }
        if (!detail.members.some((member) => member.id === user.id)) return reject(response, 404, "resource not found");
        if (section === "invitations") {
          if (!owner) return reject(response, 404, "resource not found");
          if (method === "GET")
            return json(response, 200, {
              members: accounts.filter(
                (member) => state.invitations.get(`${spaceId}:${member.id}`)?.status === "pending",
              ),
            });
          const invitation = state.invitations.get(`${spaceId}:${memberId}`);
          if (method === "DELETE" && invitation?.status === "pending") {
            invitation.status = "revoked";
            return json(response, 204);
          }
          return reject(response, 404, "resource not found");
        }
        const channel = detail.channels.find((entry) => entry.id === channelId);
        if (channelId && !channel) return reject(response, 404, "Channel not found.");
        if (section === "membership") {
          if (!canRead(channel, user)) return reject(response, 404, "resource not found");
          const remaining = (state.joins.get(channel.id) ?? []).filter((id) => id !== user.id);
          state.joins.set(channel.id, method === "POST" ? [...remaining, user.id] : remaining);
          if (method === "DELETE" && channel.private && !owner) {
            state.grants.set(
              channel.id,
              (state.grants.get(channel.id) ?? []).filter((id) => id !== user.id),
            );
            state.channelInvitations.set(`${channel.id}:${user.id}`, { status: "revoked" });
          }
          return json(response, method === "POST" ? 200 : 204, channelDTO(channel, user));
        }
        if (section === "invitation" && channel) {
          const invitation = state.channelInvitations.get(`${channel.id}:${user.id}`);
          if (invitation?.status !== "pending") return reject(response, 404, "resource not found");
          invitation.status = method === "POST" ? "accepted" : "declined";
          if (method === "POST") {
            state.grants.set(channel.id, [...new Set([...(state.grants.get(channel.id) ?? []), user.id])]);
            state.joins.set(channel.id, [...new Set([...(state.joins.get(channel.id) ?? []), user.id])]);
          }
          return json(response, method === "POST" ? 200 : 204, channelDTO(channel, user));
        }
        if (section === "members") {
          if (channel && !owner) return reject(response, 404, "resource not found");
          const list = channelId
            ? detail.members.filter((member) => (state.grants.get(channelId) ?? []).includes(member.id))
            : detail.members;
          if (method === "GET")
            return json(response, 200, {
              members: list,
              ...(channel
                ? {
                    invitations: detail.members.filter(
                      (member) => state.channelInvitations.get(`${channel.id}:${member.id}`)?.status === "pending",
                    ),
                  }
                : {}),
            });
          if (method === "POST") {
            if (!owner) return reject(response, 404, "resource not found");
            const username = typeof body.username === "string" ? body.username.trim().toLowerCase() : "";
            if (!/^[a-z0-9_]{3,32}$/.test(username)) return reject(response, 400, "invalid username");
            const member = accounts.find((entry) => entry.username === username);
            if (!member) return reject(response, 404, "user not found");
            if (channelId && !detail.members.some((entry) => entry.id === member.id))
              return reject(response, 404, "Member not found.");
            const exists = channelId
              ? (state.grants.get(channelId) ?? []).includes(member.id)
              : detail.members.some((entry) => entry.id === member.id);
            if (channelId) {
              if (!channel.private) return reject(response, 409, "public channels are self-joined");
              const key = `${channelId}:${member.id}`;
              if (exists || member.id === user.id) return reject(response, 409, "user already in channel");
              if (state.channelInvitations.get(key)?.status === "pending")
                return reject(response, 409, "user already invited");
              if (state.channelInvitations.has(key))
                return reject(response, 409, "invitation cooldown; try again after 24 hours");
              state.channelInvitations.set(key, { status: "pending" });
            } else {
              if (exists) return reject(response, 409, "user already in space");
              const key = `${spaceId}:${member.id}`;
              if (state.invitations.get(key)?.status === "pending")
                return reject(response, 409, "user already invited");
              if (state.invitations.has(key))
                return reject(response, 409, "invitation cooldown; try again after 24 hours");
              state.invitations.set(key, { status: "pending" });
            }
            return json(response, exists ? 200 : 201, member);
          }
          if (method === "DELETE") {
            if (!owner && (channelId || memberId !== user.id)) return reject(response, 404, "resource not found");
            if (memberId === detail.space.ownerId) return reject(response, 409, "The owner cannot be removed.");
            const exists = channelId
              ? (state.grants.get(channelId) ?? []).includes(memberId)
              : detail.members.some((member) => member.id === memberId);
            if (!exists && state.channelInvitations.get(`${channelId}:${memberId}`)?.status !== "pending")
              return reject(response, 404, "Member not found.");
            if (channelId) {
              state.grants.set(
                channelId,
                (state.grants.get(channelId) ?? []).filter((id) => id !== memberId),
              );
              state.joins.set(
                channelId,
                (state.joins.get(channelId) ?? []).filter((id) => id !== memberId),
              );
              state.channelInvitations.set(`${channelId}:${memberId}`, { status: "revoked" });
            } else {
              detail.members = detail.members.filter((member) => member.id !== memberId);
              state.invitations.set(`${spaceId}:${memberId}`, { status: "revoked" });
              for (const item of detail.channels)
                state.grants.set(
                  item.id,
                  (state.grants.get(item.id) ?? []).filter((id) => id !== memberId),
                );
              for (const item of detail.channels) {
                state.joins.set(
                  item.id,
                  (state.joins.get(item.id) ?? []).filter((id) => id !== memberId),
                );
                state.channelInvitations.set(`${item.id}:${memberId}`, { status: "revoked" });
              }
            }
            return json(response, 204);
          }
        }
        if (section === "channels" && method === "POST") {
          if (!owner) return reject(response, 404, "resource not found");
          if (!/^[a-z]+(?:-[a-z]+)*$/.test(body.name ?? "") || body.name.length > 80)
            return reject(response, 400, "Use lowercase letters separated by single dashes.");
          if (detail.channels.some((entry) => entry.name === body.name))
            return reject(response, 409, "channel name already exists");
          const next = {
            id: randomUUID().replaceAll("-", "").slice(0, 12),
            spaceId,
            name: body.name,
            private: !!body.private,
          };
          detail.channels.push(next);
          state.messages.set(next.id, []);
          state.grants.set(next.id, [user.id]);
          state.joins.set(next.id, [user.id]);
          return json(response, 201, channelDTO(next, user));
        }
        if (method === "PATCH") {
          if (!owner) return reject(response, 404, "resource not found");
          if (channel) {
            if (!/^[a-z]+(?:-[a-z]+)*$/.test(body.name ?? "") || body.name.length > 80)
              return reject(response, 400, "invalid channel name");
            if (detail.channels.some((entry) => entry !== channel && entry.name === body.name))
              return reject(response, 409, "channel name already exists");
            Object.assign(channel, { name: body.name, private: !!body.private });
          } else {
            const name = typeof body.name === "string" ? body.name.trim() : "";
            if (!name || [...name].length > 80 || /[\p{Cc}]/u.test(name))
              return reject(response, 400, "invalid space name");
            detail.space.name = name;
          }
          return json(response, 200, channel ? channelDTO(channel, user) : detail.space);
        }
        if (method === "DELETE") {
          if (!owner) return reject(response, 404, "resource not found");
          if (channel) detail.channels = detail.channels.filter((entry) => entry.id !== channelId);
          else state.spaces = state.spaces.filter((entry) => entry.space.id !== spaceId);
          return json(response, 204);
        }
        if (method === "GET")
          return json(
            response,
            200,
            channel
              ? channelDTO(channel, user)
              : {
                  ...detail,
                  channels: detail.channels
                    .filter((channel) => canRead(channel, user))
                    .map((channel) => channelDTO(channel, user)),
                  channelMembers: Object.fromEntries(
                    detail.channels
                      .filter((channel) => channel.private && canRead(channel, user))
                      .map((channel) => [
                        channel.id,
                        detail.members
                          .filter(
                            (member) =>
                              member.id === detail.space.ownerId ||
                              (state.grants.get(channel.id) ?? []).includes(member.id),
                          )
                          .map((member) => member.id),
                      ]),
                  ),
                  channelInvitations: detail.channels
                    .filter((channel) => state.channelInvitations.get(`${channel.id}:${user.id}`)?.status === "pending")
                    .map((channel) => ({
                      channel: { ...channel, joined: false },
                      inviter: { username: state.account.username, displayName: state.account.displayName },
                    })),
                },
          );
      }
      reject(response, 404, `TEST FIXTURE: unsupported ${method} ${path}`);
    } catch {
      reject(response, 400, "TEST FIXTURE: malformed request.");
    }
  };

  /** Client frames (masked, up to 64 KiB) to `receive(opcode, payload)`; answers pings and closes. */
  const readFrames = (socket, head, receive) => {
    let pending = Buffer.alloc(0);
    const data = (chunk) => {
      pending = Buffer.concat([pending, chunk]);
      try {
        while (pending.length >= 2) {
          const opcode = pending[0] & 15;
          if (!(pending[0] & 128) || !(pending[1] & 128) || (pending[1] & 127) === 127) return socket.destroy();
          const extended = (pending[1] & 127) === 126;
          if (pending.length < (extended ? 8 : 6)) return;
          const length = extended ? pending.readUInt16BE(2) : pending[1] & 127;
          const offset = extended ? 4 : 2;
          if (pending.length < offset + 4 + length) return;
          const mask = pending.subarray(offset, offset + 4);
          const payload = Buffer.from(pending.subarray(offset + 4, offset + 4 + length));
          for (let index = 0; index < payload.length; index++) payload[index] ^= mask[index % 4];
          pending = pending.subarray(offset + 4 + length);
          if (opcode === 8) return socket.end(socketFrame(Buffer.alloc(0), 8));
          if (opcode === 9) socket.write(socketFrame(payload, 10));
          else if (opcode !== 10 && receive(opcode, payload) === false) return socket.destroy();
        }
      } catch {
        socket.destroy();
      }
    };
    socket.on("data", data);
    if (head.length) data(head);
  };

  /** Live dictation: a word of "TEST FIXTURE dictated words" per second of
   * 16 kHz audio while speaking, and all of them shortly after Done. */
  const liveDictation = (request, socket, head) => {
    const send = (value) => {
      if (!socket.destroyed) socket.write(socketFrame(value));
    };
    if (!identity(request)) return socket.end(socketFrame(Buffer.alloc(0), 8));
    const words = "TEST FIXTURE dictated words".split(" ");
    let bytes = 0;
    let shown = 0;
    let done = false;
    socket.on("error", () => {});
    readFrames(socket, head, (opcode, payload) => {
      if (done) return;
      if (opcode === 2) {
        bytes += payload.length;
        const heard = Math.min(words.length, Math.floor(bytes / 32_000));
        if (heard > shown) send({ type: "text", text: words.slice(0, (shown = heard)).join(" ") });
      } else if (opcode === 1 && JSON.parse(payload).type === "done") {
        done = true;
        setTimeout(() => {
          send({ type: "done", text: words.join(" ") });
          socket.end(socketFrame(Buffer.alloc(0), 8));
        }, 300);
      } else return false;
    });
  };

  const upgrade = (request, socket, head) => {
    const live = request.url === "/api/dictation/live";
    if ((!live && request.url !== "/api/chat/events") || !request.headers["sec-websocket-key"]) return socket.destroy();
    const accept = createHash("sha1")
      .update(`${request.headers["sec-websocket-key"]}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`)
      .digest("base64");
    socket.write(
      `HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`,
    );
    if (live) return liveDictation(request, socket, head);
    const client = {
      socket,
      userId: identity(request)?.id,
      subscriptions: new Map(),
      send: (value) => {
        if (!socket.destroyed) socket.write(socketFrame(value));
      },
    };
    sockets.add(client);
    client.send({ type: "hello", serverTime: Date.now(), idleTimeoutSeconds: 30 });
    const heartbeat = setInterval(() => client.send({ type: "heartbeat" }), 5000);
    socket.on("error", () => {});
    socket.on("close", () => {
      clearInterval(heartbeat);
      sockets.delete(client);
    });
    const receive = (frame) => {
      if (frame.type === "subscribe") {
        if (frame.kind === "chat") {
          const channelId = frame.channelId ?? ids.demo;
          const messages = state.messages.get(channelId);
          if (!canRead(channelFor(channelId), identity(request)))
            return client.send({ type: "error", id: frame.id, status: 404, error: "resource not found" });
          if (!messages || !/^(0|[1-9]\d*)$/.test(frame.after ?? "0"))
            return client.send({ type: "error", id: frame.id, status: 400, error: "invalid subscription" });
          client.subscriptions.set(frame.id, frame);
          for (const event of channelEvents(channelId).filter(
            (event) => BigInt(event.seq) > BigInt(frame.after ?? "0"),
          ))
            client.send({ type: "event", id: frame.id, event });
          client.send({ type: "event", id: frame.id, event: { type: "ready", cursor: channelHead(channelId) } });
        } else if (frame.kind === "presence") {
          if (
            !frame.spaceId ||
            (frame.allMembers
              ? frame.userIds?.length
              : !Array.isArray(frame.userIds) || !frame.userIds.length || frame.userIds.length > 100)
          )
            return client.send({ type: "error", id: frame.id, status: 400, error: "invalid subscription" });
          const detail = state.spaces.find((entry) => entry.space.id === frame.spaceId);
          const userIds = frame.allMembers ? detail?.members.map((member) => member.id) : frame.userIds;
          if (!detail || userIds.some((userId) => !detail.members.some((member) => member.id === userId)))
            return client.send({ type: "error", id: frame.id, status: 403, error: "presence subscription denied" });
          client.subscriptions.set(frame.id, frame);
          client.send({
            type: "event",
            id: frame.id,
            event: {
              type: "snapshot",
              members: userIds.map((userId) => ({ userId, status: userId === ids.other ? "idle" : "online" })),
            },
          });
        } else if (frame.kind === "media") {
          const channelId = frame.channelId ?? ids.demo;
          if (!canParticipate(channelFor(channelId), identity(request)) || state.mediaDenied.has(channelId))
            return client.send({
              type: "error",
              id: frame.id,
              status: 403,
              error: "TEST FIXTURE: voice access denied.",
            });
          if (frame.token)
            return client.send({
              type: "error",
              id: frame.id,
              status: 503,
              error: "TEST FIXTURE: no real media engine or SFU is connected.",
            });
          client.subscriptions.set(frame.id, frame);
          client.send({
            type: "event",
            id: frame.id,
            event: state.media.get(channelId) ?? { type: "snapshot", revision: 0, participants: [] },
          });
        } else if (frame.kind === "profiles") {
          if (!client.userId)
            return client.send({ type: "error", id: frame.id, status: 401, error: "account required" });
          if (frame.after !== undefined || frame.channelId !== undefined)
            return client.send({ type: "error", id: frame.id, status: 400, error: "invalid subscription" });
          client.subscriptions.set(frame.id, frame);
        } else if (frame.kind === "notifications") {
          if (!client.userId)
            return client.send({ type: "error", id: frame.id, status: 401, error: "account required" });
          const cursor = String(state.notificationEvents.length);
          const after = frame.after ?? cursor;
          if (!/^(0|[1-9]\d*)$/.test(after) || BigInt(after) > BigInt(cursor))
            return client.send({ type: "error", id: frame.id, status: 400, error: "invalid subscription" });
          client.subscriptions.set(frame.id, frame);
          if (client.userId === ids.owner)
            for (const event of state.notificationEvents.filter((event) => BigInt(event.seq) > BigInt(after)))
              client.send({ type: "event", id: frame.id, event });
          client.send({ type: "event", id: frame.id, event: { type: "ready", cursor } });
        } else return client.send({ type: "error", id: frame.id, status: 400, error: "invalid subscription" });
        client.send({ type: "subscribed", id: frame.id });
      } else if (frame.type === "unsubscribe") client.subscriptions.delete(frame.id);
      else if (frame.type === "command") {
        const id = frame.id.toLowerCase();
        if (frame.method === "typing") {
          const who = state.chatSessions.get(frame.chatToken);
          const channel = channelFor(frame.channelId);
          if (!canParticipate(channel, identity(request)))
            return client.send({ type: "result", id, status: 404, body: { error: "resource not found" } });
          if (!who || !channel || typeof frame.body?.typing !== "boolean")
            return client.send({ type: "result", id, status: 401, body: { error: "guest session expired" } });
          broadcast("chat", channel.id, {
            type: "typing.updated",
            channelId: channel.id,
            author: who,
            typing: frame.body.typing,
            revision: String(++state.typingRevision),
          });
          client.send({ type: "result", id, status: 204, body: {} });
        } else client.send({ type: "result", id, status: 503, body: { error: "TEST FIXTURE: no live SFU." } });
      } else if (frame.type === "heartbeat") client.send({ type: "heartbeat" });
    };
    readFrames(socket, head, (opcode, payload) => {
      if (opcode !== 1) return false;
      receive(JSON.parse(payload));
    });
  };
  const servers = [...new Set([port, gatewayPort])].map(() => createServer(serve));
  for (let index = 0; index < servers.length; index++) {
    servers[index].on("upgrade", upgrade);
    await new Promise((resolve, reject) => {
      servers[index].once("error", reject);
      servers[index].listen(index === 0 ? port : gatewayPort, host, resolve);
    });
  }
  return {
    host,
    port: servers[0].address().port,
    gatewayPort: servers.at(-1).address().port,
    async close() {
      for (const client of sockets) client.socket.destroy();
      for (const release of heldSends) release();
      for (const release of heldThreads) release();
      for (const release of heldHistory) release();
      for (const release of heldAvatarRegenerations) release();
      await Promise.all(servers.map((server) => new Promise((resolve) => server.close(resolve))));
    },
  };
}

// Real paths on both sides: run from a symlinked directory (macOS /tmp is
// /private/tmp), argv[1] and import.meta.url name the same file differently.
if (process.argv[1] && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) {
  const fixture = await startFixture({
    port: Number(process.env.CAPER_FIXTURE_PORT ?? 3001),
    gatewayPort: Number(process.env.CAPER_FIXTURE_GATEWAY_PORT ?? 3002),
    host: process.env.CAPER_FIXTURE_HOST || undefined,
  });
  console.log(
    `TEST FIXTURE ONLY: local mock API on ${fixture.host}:${fixture.port}; code ABC234; no real email or SFU.`,
  );
  for (const signal of ["SIGINT", "SIGTERM"])
    process.on(signal, () => void fixture.close().then(() => process.exit(0)));
}
