import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createMemoryHistory, createRootRoute, createRouter, RouterContextProvider } from "@tanstack/react-router";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { test, vi } from "vitest";
import InvitePage, { alreadyMemberLabel } from "../spaces/InvitePage";
import type { InvitePageState } from "../spaces/invite-server";
import { androidAssetLinks, appleAppSiteAssociation } from "./app-links.ts";
import {
  appInviteUrl,
  createInviteLink,
  ensureDefaultInviteLink,
  DEFAULT_INVITE_EXPIRY,
  DEFAULT_INVITE_MAX_USES,
  inviteExpirySeconds,
  inviteMaxUses,
  inviteCode,
  inviteExpiry,
  inviteLinkSummary,
  invitedSpacePath,
  beforeSpaces,
  carryPending,
  inviteFromSearch,
  joinInvite,
  previewInvite,
  regenerateInviteLink,
  signedInPath,
  SpacesApiError,
} from "../spaces/client.ts";

test("invite HTML contains the resolved content and session action without waiting for browser effects", () => {
  const router = createRouter({
    routeTree: createRootRoute(),
    history: createMemoryHistory({ initialEntries: ["/"] }),
    isServer: true,
  });
  const ready: Extract<InvitePageState, { status: "ready" }> = {
    status: "ready",
    preview: {
      code: "AbCdE12345",
      space: { name: "Test space" },
      inviter: { username: "host", displayName: "Test host" },
      channel: { name: "introductions" },
      memberCount: 7,
      expiresAt: "2026-01-01T00:00:00Z",
    },
    account: null,
  };
  const account = { id: "visitor", username: "visitor", displayName: "Visitor" };
  const states: Array<[InvitePageState, string]> = [
    [ready, "Sign in to join"],
    [{ ...ready, account }, "Join space"],
    [{ ...ready, account: { ...account, username: null } }, "Finish your profile to join"],
    [{ ...ready, account, preview: { ...ready.preview, alreadyMember: true } }, "Open space"],
    [{ status: "invalid" }, "Invite link invalid or expired"],
    [{ status: "unavailable" }, "Try again"],
  ];
  for (const [state, action] of states) {
    const html = renderToStaticMarkup(
      createElement(RouterContextProvider, {
        router,
        children: createElement(InvitePage, { code: ready.preview.code, state }),
      }),
    );
    assert.ok(html.includes(action), action);
    assert.doesNotMatch(html, /Loading invite/);
    if (state.status === "ready") {
      const members = state.preview.alreadyMember ? "You’re already a member, along with 6 others" : "7 members";
      for (const text of ["Test space", "Test host", "#introductions", members]) assert.ok(html.includes(text), text);
      // Invitees aren't shown link bookkeeping such as expiry.
      assert.doesNotMatch(html, /expires|invited to join/i);
    }
  }
});

test("members hear how many others are in the space", () => {
  assert.equal(alreadyMemberLabel(1), "You’re already a member");
  assert.equal(alreadyMemberLabel(2), "You’re already a member, along with 1 other");
  assert.equal(alreadyMemberLabel(12), "You’re already a member, along with 11 others");
});

test("invite codes come from full, scheme-less or bare pasted links", () => {
  for (const input of [
    "AbCdE12345",
    "  AbCdE12345 ",
    "https://caper.chat/invite/AbCdE12345",
    "https://caper.chat/invite/AbCdE12345/",
    "http://localhost:3000/invite/AbCdE12345?utm=x#top",
    "caper.chat/invite/AbCdE12345",
    "/invite/AbCdE12345",
  ])
    assert.equal(inviteCode(input), "AbCdE12345", input);
  for (const input of [
    "",
    "ab",
    "atlas-",
    "https://caper.chat/invite/AbCdE1234!",
    "https://caper.chat/spaces?space=AbCdE12345",
    "https://caper.chat/invite/AbCdE12345/extra",
    "javascript:alert(1)//invite/AbCdE12345x",
  ])
    assert.equal(inviteCode(input), undefined, input);
  for (const input of ["atlasos", "https://caper.chat/invite/atlasos", "caper.chat/invite/atlas-os/"])
    assert.match(inviteCode(input) ?? "", /^atlas-?os$/, input);
});

test("sign-in returns to a pending invite only for valid codes", () => {
  assert.equal(inviteFromSearch("?invite=AbCdE12345"), "AbCdE12345");
  assert.equal(inviteFromSearch("?invite=//evil.example"), undefined);
  assert.equal(signedInPath({ username: "jose" }, "?invite=AbCdE12345"), "/invite/AbCdE12345");
  assert.equal(
    signedInPath({ username: "jose" }, "?invite=AbCdE12345", { autoJoin: true }),
    "/invite/AbCdE12345?join=1",
  );
  assert.equal(
    signedInPath({ username: "jose", displayName: null }, "?invite=AbCdE12345"),
    "/profile?invite=AbCdE12345",
  );
  assert.equal(signedInPath({ username: null }, "?invite=AbCdE12345"), "/profile?invite=AbCdE12345");
  assert.equal(signedInPath({ username: "jose" }, ""), "/spaces");
  assert.equal(signedInPath({ username: null }, "?invite=b%40d"), "/profile");
  assert.equal(signedInPath({ username: "jose" }, "?invite=atlas-os"), "/invite/atlas-os");
});

test("a signed-out conversation link returns to its conversation after sign-in", () => {
  const link = "?space=s1&channel=c1&message=m1";
  const login = beforeSpaces("/login", link);
  assert.equal(login, "/login?next=space%3Ds1%26channel%3Dc1%26message%3Dm1");
  const search = login.slice(login.indexOf("?"));
  assert.equal(signedInPath({ username: "jose" }, search), "/spaces?space=s1&channel=c1&message=m1");
  // An unfinished profile comes first and carries the conversation on.
  const profile = signedInPath({ username: null }, search);
  assert.equal(profile, "/profile?next=space%3Ds1%26channel%3Dc1%26message%3Dm1");
  assert.equal(
    signedInPath({ username: "jose" }, profile.slice(profile.indexOf("?"))),
    "/spaces?space=s1&channel=c1&message=m1",
  );
  assert.equal(carryPending("/login", profile.slice(profile.indexOf("?"))), login);
  assert.equal(beforeSpaces("/login", ""), "/login");
  // `next` is only ever a /spaces query: it cannot name another page or site.
  assert.equal(
    signedInPath({ username: "jose" }, "?next=https%3A%2F%2Fevil.example%2F"),
    "/spaces?https%3A%2F%2Fevil.example%2F=",
  );
  assert.equal(signedInPath({ username: "jose" }, "?next=%2F%2Fevil.example"), "/spaces?%2F%2Fevil.example=");
  // An invite wins: joining lands in its own channel.
  assert.equal(signedInPath({ username: "jose" }, "?invite=AbCdE12345&next=space%3Ds1"), "/invite/AbCdE12345");
  assert.equal(invitedSpacePath("space1234567", "chan12345678"), "/spaces?space=space1234567&channel=chan12345678");
  assert.equal(invitedSpacePath("space1234567", null), "/spaces?space=space1234567");
});

test("invite link summaries show remaining joins and time", () => {
  const now = Date.parse("2026-10-11T00:00:00Z");
  const link = {
    code: "AbCdE12345",
    channel: { id: "chan12345678", name: "feedback" },
    createdBy: { username: "jose", displayName: "Jose" },
    uses: 3,
    maxUses: 10,
    expiresAt: "2026-10-17T00:00:00Z",
    createdAt: "2026-10-10T00:00:00Z",
  };
  assert.equal(inviteLinkSummary(link, now), "#feedback · 7 of 10 joins remaining · Expires in 6 days");
  assert.equal(
    inviteLinkSummary({ ...link, channel: null, uses: 1, maxUses: null, expiresAt: null }, now),
    "1 use · Never expires",
  );
  assert.equal(
    inviteLinkSummary({ ...link, uses: 1_234, maxUses: 10_000, expiresAt: "2026-11-10T00:00:00Z" }, now),
    "#feedback · 8,766 of 10,000 joins remaining · Expires in 30 days",
  );
  assert.equal(inviteExpiry("2026-10-11T00:30:00Z", now), "Expires in 30 minutes");
  assert.equal(inviteExpiry("2026-10-11T01:00:00Z", now), "Expires in 1 hour");
  assert.equal(inviteExpiry("2026-10-10T23:00:00Z", now), "Expired");
  assert.equal(inviteExpiry("2026-10-11T00:00:00Z", now), "Expired");
  assert.match(inviteLinkSummary({ ...link, uses: 10 }, now), /0 of 10 joins remaining/);
});

test("invite requests use the documented endpoints and reject malformed codes locally", async () => {
  const calls: Array<{ path: string; method?: string; body?: string }> = [];
  vi.spyOn(globalThis, "fetch").mockImplementation(async (input: string | URL | Request, init?: RequestInit) => {
    calls.push({ path: String(input), method: init?.method, body: init?.body as string | undefined });
    return new Response(JSON.stringify({}), { status: 200, headers: { "content-type": "application/json" } });
  });
  await createInviteLink("space1234567", { channelId: null, maxAge: 604800, maxUses: null });
  await ensureDefaultInviteLink("space1234567");
  await ensureDefaultInviteLink("space1234567", "chan12345678");
  await regenerateInviteLink("space1234567", "AbCdE12345");
  await previewInvite("AbCdE12345");
  await joinInvite("AbCdE12345");
  assert.deepEqual(calls, [
    {
      path: "/api/spaces/space1234567/invite-links",
      method: "POST",
      body: JSON.stringify({ channelId: null, maxAge: 604800, maxUses: null }),
    },
    { path: "/api/spaces/space1234567/invite-links/default", method: "POST", body: undefined },
    { path: "/api/spaces/space1234567/invite-links/default?channelId=chan12345678", method: "POST", body: undefined },
    { path: "/api/spaces/space1234567/invite-links/AbCdE12345/regenerate", method: "POST", body: undefined },
    { path: "/api/invites/AbCdE12345", method: undefined, body: undefined },
    { path: "/api/invites/AbCdE12345/join", method: "POST", body: undefined },
  ]);
  await assert.rejects(() => previewInvite("../x"), SpacesApiError);
  await assert.rejects(() => regenerateInviteLink("space1234567", "../x"), SpacesApiError);
});

test("native apps verify caper.chat invite links and open caper:// links", async () => {
  const apple = await appleAppSiteAssociation().json();
  assert.deepEqual(apple.applinks.details[0].appIDs, ["NAUU43LATL.chat.caper.ios"]);
  assert.deepEqual(
    apple.applinks.details[0].components.map((component: { "/": string }) => component["/"]),
    ["/invite/*", "/m/*"],
  );
  const android = await androidAssetLinks().json();
  assert.equal(android[0].target.package_name, "chat.caper.android");
  for (const fingerprint of android[0].target.sha256_cert_fingerprints)
    assert.match(fingerprint, /^([0-9A-F]{2}:){31}[0-9A-F]{2}$/);
  assert.equal(appInviteUrl("AbCdE12345"), "caper://invite/AbCdE12345");
  assert.equal(inviteCode("caper://invite/AbCdE12345"), "AbCdE12345");
});

test("expiry and max uses are free-form within the API's bounds", () => {
  assert.deepEqual(inviteExpirySeconds(DEFAULT_INVITE_EXPIRY.amount, DEFAULT_INVITE_EXPIRY.unit), { value: 2_592_000 });
  assert.deepEqual(inviteMaxUses(DEFAULT_INVITE_MAX_USES), { value: 100 });
  assert.deepEqual(inviteExpirySeconds("7", "days"), { value: 604_800 });
  assert.deepEqual(inviteExpirySeconds(" 90 ", "minutes"), { value: 5_400 });
  assert.deepEqual(inviteExpirySeconds("1", "minutes"), { value: 60 });
  assert.deepEqual(inviteExpirySeconds("365", "days"), { value: 31_536_000 });
  assert.deepEqual(inviteExpirySeconds("", "never"), { value: null });
  for (const [amount, unit] of [
    ["0", "minutes"],
    ["", "hours"],
    ["366", "days"],
    ["8761", "hours"],
    ["1.5", "days"],
    ["-1", "days"],
  ] as const)
    assert.ok(inviteExpirySeconds(amount, unit).error, `${amount} ${unit}`);
  assert.deepEqual(inviteMaxUses(""), { value: null });
  assert.deepEqual(inviteMaxUses(" 7 "), { value: 7 });
  assert.deepEqual(inviteMaxUses("10000"), { value: 10_000 });
  for (const text of ["0", "10001", "2.5", "abc", "-3"]) assert.ok(inviteMaxUses(text).error, text);
});

// Generated from inviteCode; every native client replays them through
// shared/invites/code.rs. Only the code comes back, never the link's host.
test("invite codes follow the shared cases", () => {
  const shared = JSON.parse(
    readFileSync(new URL("../../../../shared/invites/invite-cases.json", import.meta.url), "utf8"),
  ) as { cases: { input: string; code: string | null }[] };
  assert.ok(shared.cases.some(({ input, code }) => input.includes("evil.example") && code !== null));
  for (const { input, code } of shared.cases) assert.equal(inviteCode(input) ?? null, code, JSON.stringify(input));
});
