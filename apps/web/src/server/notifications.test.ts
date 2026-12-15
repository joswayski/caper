import assert from "node:assert/strict";
import { test, vi } from "vitest";
import {
  SpacesApiError,
  getNotificationSettings,
  setChannelNotifications,
  setDirectNotifications,
  setSpaceNotifications,
  updateNotificationSettings,
} from "../spaces/client.ts";
import { isMuted, muteLabel, muteUntil, pauseLabel, pausePresets, pauseUntil } from "../spaces/notifications.ts";
import { notificationLocation, type MessageNotification } from "../account/browser-notifications.ts";
import { setApplicationBadge, setConversationTitle } from "../account/app-badge";
import { feedbackPlace, feedbackPreview, feedbackThreads } from "../spaces/FeedbackInbox.tsx";
import { RING_MS, ringingFrom } from "../spaces/IncomingCall.tsx";
import type { FeedbackReport } from "../spaces/client.ts";

test("app badges use absolute counts, clear after an in-flight write, and tolerate unsupported browsers", async () => {
  const document = { title: "Caper" };
  vi.stubGlobal("document", document);
  let finish!: () => void;
  let icon = 0;
  vi.stubGlobal("navigator", {
    setAppBadge: async (count: number) => {
      await new Promise<void>((resolve) => {
        finish = resolve;
      });
      icon = count;
    },
    clearAppBadge: async () => {
      icon = 0;
    },
  });
  setApplicationBadge(62);
  await vi.waitFor(() => assert.equal(typeof finish, "function"));
  assert.equal(document.title, "(62) Caper");
  setApplicationBadge(0);
  finish();
  await vi.waitFor(() => assert.equal(icon, 0));
  // Wait for the queue to drain, so this checks the late write as well.
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(icon, 0);
  assert.equal(document.title, "Caper");
  vi.stubGlobal("navigator", {});
  setApplicationBadge(7);
  setApplicationBadge(-1);
  assert.equal(document.title, "(7) Caper");
  // The open conversation sits between the count and the app name, and each
  // keeps its part when the other changes.
  setConversationTitle("#general · Weekend crew");
  assert.equal(document.title, "(7) #general · Weekend crew · Caper");
  setApplicationBadge(0);
  assert.equal(document.title, "#general · Weekend crew · Caper");
  setApplicationBadge(2);
  setConversationTitle(undefined);
  assert.equal(document.title, "(2) Caper");
  setApplicationBadge(0);
  await new Promise((resolve) => setTimeout(resolve, 0));
});

// Outside a component the store's hook reads its snapshot directly, and its
// subscribe function is kept so a test can listen the way React would.
let subscribe: (listener: () => void) => () => void = () => () => undefined;
vi.mock("react", async (importOriginal) => ({
  ...(await importOriginal<typeof import("react")>()),
  useSyncExternalStore: (listen: typeof subscribe, snapshot: () => unknown) => {
    subscribe = listen;
    return snapshot();
  },
}));

const settings = {
  level: "all",
  mobile: "whenInactive",
  overrides: [
    { spaceId: "space0000001", level: "mentions", mutedUntil: null },
    { spaceId: "space0000001", channelId: "chan00000002", level: null, mutedUntil: "forever" },
  ],
};

// Each store test gets a fresh module, so one test's state never leaks into the next.
async function freshStore() {
  vi.resetModules();
  return import("../spaces/notifications.ts");
}

function subscribeTo(store: Awaited<ReturnType<typeof freshStore>>, listener: () => void) {
  store.useNotificationSettings();
  return subscribe(listener);
}

function deferred() {
  let resolve!: (response: Response) => void;
  const promise = new Promise<Response>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

test("notification routes send only the changed fields and read unknown levels as mentions", async () => {
  const calls: Array<{ path: string; method?: string; body?: unknown }> = [];
  vi.spyOn(globalThis, "fetch").mockImplementation(async (input: string | URL | Request, init?: RequestInit) => {
    const path = String(input);
    calls.push({ path, method: init?.method, body: init?.body ? JSON.parse(String(init.body)) : undefined });
    if (path === "/api/notifications/settings")
      return Response.json({ ...settings, level: "someday", overrides: [{ conversationId: "dm0000000001" }] });
    return Response.json({ ...JSON.parse(String(init?.body)), spaceId: "space0000001", level: "loud" });
  });

  assert.deepEqual(await getNotificationSettings(), {
    level: "mentions",
    voiceStarted: true,
    mobile: "whenInactive",
    pausedUntil: null,
    presence: "online",
    overrides: [{ conversationId: "dm0000000001", level: null, mutedUntil: null }],
  });
  await updateNotificationSettings({ level: "nothing" });
  assert.equal((await setSpaceNotifications("space0000001", { level: null })).level, "mentions");
  await setChannelNotifications("space0000001", "chan00000002", { mutedUntil: "forever" });
  await setDirectNotifications("dm0000000001", { level: "nothing", mutedUntil: null });
  assert.deepEqual(calls, [
    { path: "/api/notifications/settings", method: undefined, body: undefined },
    { path: "/api/notifications/settings", method: "PUT", body: { level: "nothing" } },
    { path: "/api/spaces/space0000001/notifications", method: "PUT", body: { level: null } },
    {
      path: "/api/spaces/space0000001/channels/chan00000002/notifications",
      method: "PUT",
      body: { mutedUntil: "forever" },
    },
    { path: "/api/dms/dm0000000001/notifications", method: "PUT", body: { level: "nothing", mutedUntil: null } },
  ]);
});

test("voice preferences save independently and survive message preference changes", async () => {
  const store = await freshStore();
  const space = { spaceId: "space0000001" };
  const saved = { ...space, level: null, mutedUntil: null, voiceStarted: false };
  const calls: unknown[] = [];
  vi.spyOn(globalThis, "fetch").mockImplementation(async (_input, init) => {
    if (!init?.method) return Response.json({ ...settings, overrides: [saved] });
    const change = JSON.parse(String(init.body));
    calls.push(change);
    return Response.json({ ...saved, ...change });
  });
  await store.refreshNotificationSettings();
  const read = () => store.overrideFor(store.useNotificationSettings(), space);
  const changing = store.changeSpaceNotifications(space.spaceId, { mutedUntil: null });
  assert.equal(read()?.voiceStarted, false);
  await changing;
  await store.changeSpaceNotifications(space.spaceId, { voiceStarted: true });
  assert.equal(read()?.voiceStarted, true);
  await store.changeSpaceNotifications(space.spaceId, { voiceStarted: null });
  assert.equal(read(), undefined);
  const put = deferred();
  vi.mocked(fetch).mockImplementation(() => put.promise);
  const changingAccount = store.setVoiceStarted(false);
  assert.equal(store.useNotificationSettings().voiceStarted, false);
  put.resolve(Response.json({ error: "not saved" }, { status: 500 }));
  await assert.rejects(changingAccount, /not saved/);
  assert.equal(store.useNotificationSettings().voiceStarted, true);
  assert.deepEqual(calls, [{ mutedUntil: null }, { voiceStarted: true }, { voiceStarted: null }]);
});

test("hide muted channels hides only that space's own-muted channels and reverts a failed save", async () => {
  const store = await freshStore();
  const later = new Date(Date.now() + 3_600_000).toISOString();
  const overrides = [
    { spaceId: "space0000001", channelId: "chan00000001", level: null, mutedUntil: later },
    { spaceId: "space0000002", channelId: "chan00000003", level: null, mutedUntil: "forever" },
    // Notifications off is not a mute.
    { spaceId: "space0000001", channelId: "chan00000002", level: "nothing", mutedUntil: null },
  ];
  vi.spyOn(globalThis, "fetch").mockImplementation(async (_input, init) => {
    if (!init?.method) return Response.json({ ...settings, overrides });
    return Response.json({
      spaceId: "space0000001",
      level: null,
      mutedUntil: "forever",
      ...JSON.parse(String(init.body)),
    });
  });
  await store.refreshNotificationSettings();
  const hidden = (spaceId: string, channelId: string) =>
    store.hidesMutedChannel(store.useNotificationSettings(), spaceId, channelId);
  assert.equal(hidden("space0000001", "chan00000001"), false);
  await store.changeSpaceNotifications("space0000001", { hideMutedChannels: true });
  assert.equal(hidden("space0000001", "chan00000001"), true);
  // The saved space is muted (forever), which alone hides nothing.
  assert.equal(hidden("space0000001", "chan00000002"), false);
  // Another space's setting is its own.
  assert.equal(hidden("space0000002", "chan00000003"), false);
  // A timed mute that has ended shows the channel again.
  assert.equal(
    store.hidesMutedChannel(store.useNotificationSettings(), "space0000001", "chan00000001", Date.parse(later) + 1),
    false,
  );
  vi.mocked(fetch).mockImplementation(async () => Response.json({ error: "not saved" }, { status: 500 }));
  await assert.rejects(store.changeSpaceNotifications("space0000001", { hideMutedChannels: null }), /not saved/);
  assert.equal(hidden("space0000001", "chan00000001"), true);
});

test("notification route errors keep the server's message and IDs are checked before sending", async () => {
  vi.spyOn(globalThis, "fetch").mockImplementation(async () =>
    Response.json({ error: "mutedUntil must be forever or a time within the next year" }, { status: 400 }),
  );
  await assert.rejects(setSpaceNotifications("space0000001", { mutedUntil: "2020-01-01T00:00:00Z" }), (error) => {
    assert.ok(error instanceof SpacesApiError);
    assert.equal(error.status, 400);
    assert.equal(error.message, "mutedUntil must be forever or a time within the next year");
    return true;
  });
  await assert.rejects(setDirectNotifications("../account", { level: null }), /Invalid/);
});

test("mute presets send whole UTC seconds, and labels use local time with the date when it isn't today", () => {
  const now = new Date(2026, 9, 8, 9, 30, 15, 250);
  assert.equal(muteUntil(15, now.getTime()), new Date(2026, 9, 8, 9, 45, 15).toISOString().replace(".000Z", "Z"));
  assert.match(muteUntil(60, now.getTime())!, /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/);
  assert.equal(muteUntil(undefined), "forever");

  const label = (mutedUntil: string | null) => muteLabel(mutedUntil, now, "en-US")?.replace(/\s/g, " ");
  assert.equal(label(new Date(2026, 9, 8, 17, 0).toISOString()), "Muted until 5:00 PM");
  assert.equal(label(new Date(2026, 9, 9, 1, 0).toISOString()), "Muted until Oct 9, 1:00 AM");
  assert.equal(label(new Date(2027, 0, 2, 8, 5).toISOString()), "Muted until Jan 2, 2027, 8:05 AM");
  assert.equal(label("forever"), "Muted");
  assert.equal(label(null), undefined);
  assert.equal(label(new Date(2026, 9, 8, 9, 30).toISOString()), undefined, "an expired mute reads as unmuted");
  assert.equal(isMuted("not a time"), false);
});

test("Do Not Disturb presets end at local times, and labels say when it ends", () => {
  const evening = new Date(2026, 10, 24, 18, 10, 20);
  const iso = (date: Date) => date.toISOString().replace(".000Z", "Z");
  const [half, , eight, morning, forever] = pausePresets;
  assert.equal(pauseUntil(half, evening), iso(new Date(2026, 10, 24, 18, 40, 20)));
  assert.equal(pauseUntil(eight, evening), iso(new Date(2026, 10, 25, 2, 10, 20)));
  // Tomorrow morning is 8:00 the next day, but 8:00 today in the small hours.
  assert.equal(pauseUntil(morning, evening), iso(new Date(2026, 10, 25, 8)));
  assert.equal(pauseUntil(morning, new Date(2026, 10, 25, 4, 59)), iso(new Date(2026, 10, 25, 8)));
  assert.equal(pauseUntil(morning, new Date(2026, 10, 25, 5, 0)), iso(new Date(2026, 10, 26, 8)));
  assert.equal(pauseUntil(morning, new Date(2026, 10, 30, 23, 0)), iso(new Date(2026, 11, 1, 8)));
  assert.equal(pauseUntil(forever, evening), "forever");

  const label = (until: string | null) => pauseLabel(until, evening, "en-US")?.replace(/\s/g, " ");
  assert.equal(label(iso(new Date(2026, 10, 24, 18, 40))), "Until 6:40 PM");
  assert.equal(label(iso(new Date(2026, 10, 25, 8))), "Until tomorrow at 8:00 AM");
  assert.equal(label(iso(new Date(2026, 10, 27, 8))), "Until Fri 8:00 AM");
  assert.equal(label(iso(new Date(2026, 11, 3, 8))), "Until Dec 3, 8:00 AM");
  assert.equal(label("forever"), "Until you turn it off");
  assert.equal(label(null), undefined);
  assert.equal(label(iso(new Date(2026, 10, 24, 18, 0))), undefined, "an elapsed pause reads as off");
});

test("Do Not Disturb saves, follows other devices, reverts on failure and ends by itself", async () => {
  vi.useFakeTimers({ now: new Date("2026-11-24T23:00:00Z"), toFake: ["Date", "setTimeout", "clearTimeout"] });
  try {
    const store = await freshStore();
    const put = deferred();
    vi.spyOn(globalThis, "fetch").mockImplementation(async (_input: string | URL | Request, init?: RequestInit) =>
      init?.method ? put.promise : Response.json(settings),
    );
    await store.refreshNotificationSettings();
    assert.equal(store.notificationsPaused(), false);
    const until = "2026-11-24T23:30:00Z";
    const saving = store.setPausedUntil(until);
    assert.equal(store.notificationsPaused(), true, "optimistic");
    // Another device's push waits for this tab's own save to settle.
    store.receiveAccountNotificationSettings({
      level: "all",
      mobile: "whenInactive",
      voiceStarted: true,
      pausedUntil: null,
      presence: "online",
    });
    assert.equal(store.useNotificationSettings().pausedUntil, until);
    put.resolve(new Response(null, { status: 500 }));
    await assert.rejects(saving);
    assert.equal(store.notificationsPaused(), false, "a failed save reverts");

    store.receiveAccountNotificationSettings({
      level: "mentions",
      mobile: "always",
      voiceStarted: false,
      pausedUntil: until,
      presence: "invisible",
    });
    const state = store.useNotificationSettings();
    assert.equal(state.level, "mentions");
    assert.equal(state.presence, "invisible", "another device's status follows");
    assert.equal(store.notificationsPaused(), true);
    assert.equal(state.overrides.size, 2, "pushes carry no overrides and keep the loaded ones");
    vi.advanceTimersByTime(30 * 60_000 + 500);
    assert.equal(store.useNotificationSettings().pausedUntil, null, "an elapsed pause turns itself off");
  } finally {
    vi.useRealTimers();
  }
});

test("a failed change reverts to the saved state and rethrows; a success keeps the server's copy", async () => {
  const store = await freshStore();
  const put = deferred();
  vi.spyOn(globalThis, "fetch").mockImplementation(async (_input: string | URL | Request, init?: RequestInit) =>
    init?.method ? put.promise : Response.json(settings),
  );
  await store.refreshNotificationSettings();
  const channel = { spaceId: "space0000001", channelId: "chan00000002" };
  const read = () => store.overrideFor(store.useNotificationSettings(), channel);
  assert.equal(read()?.mutedUntil, "forever");

  const unmute = store.changeChannelNotifications("space0000001", "chan00000002", { mutedUntil: null });
  assert.equal(read(), undefined, "applied before the server answers; an empty override is dropped");
  put.resolve(Response.json({ error: "channel not found" }, { status: 404 }));
  await assert.rejects(unmute, /channel not found/);
  assert.deepEqual(read(), { ...channel, level: null, mutedUntil: "forever" });

  vi.mocked(globalThis.fetch).mockImplementation(async () =>
    Response.json({ ...channel, level: "all", mutedUntil: null }),
  );
  await store.changeChannelNotifications("space0000001", "chan00000002", { level: "nothing" });
  assert.deepEqual(read(), { ...channel, level: "all", mutedUntil: null }, "the server's answer wins");
});

test("the account level is optimistic and reverts on failure", async () => {
  const store = await freshStore();
  const put = deferred();
  vi.spyOn(globalThis, "fetch").mockImplementation(async (_input: string | URL | Request, init?: RequestInit) =>
    init?.method ? put.promise : Response.json(settings),
  );
  const changes: string[] = [];
  const listener = () => changes.push(store.useNotificationSettings().level);
  await store.refreshNotificationSettings();
  assert.equal(store.useNotificationSettings().loaded, true);
  const unsubscribe = subscribeTo(store, listener);

  const change = store.setNotificationLevel("nothing");
  assert.equal(store.useNotificationSettings().level, "nothing");
  put.resolve(new Response("upstream down", { status: 502 }));
  await assert.rejects(change, (error) => error instanceof Error && error.message === "That request did not work.");
  assert.equal(store.useNotificationSettings().level, "all");
  assert.deepEqual(changes, ["nothing", "all"]);
  unsubscribe();
});

test("a quick toggle and back shows at once and saves in the order chosen", async () => {
  const store = await freshStore();
  const puts: Array<{ body: unknown; reply: ReturnType<typeof deferred> }> = [];
  vi.spyOn(globalThis, "fetch").mockImplementation(async (_input: string | URL | Request, init?: RequestInit) => {
    if (!init?.method) return Response.json(settings);
    const reply = deferred();
    puts.push({ body: JSON.parse(String(init.body)), reply });
    return reply.promise;
  });
  await store.refreshNotificationSettings();
  const on = store.setVoiceStarted(false);
  const back = store.setVoiceStarted(true);
  assert.equal(store.useNotificationSettings().voiceStarted, true, "the second click shows at once");
  await vi.waitFor(() => assert.equal(puts.length, 1));
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(puts.length, 1, "the second save waits for the first");
  puts[0]!.reply.resolve(Response.json({ ...settings, voiceStarted: false }));
  await on;
  assert.equal(store.useNotificationSettings().voiceStarted, true, "the first answer does not undo the second");
  await vi.waitFor(() => assert.equal(puts.length, 2));
  assert.deepEqual(
    puts.map((put) => put.body),
    [{ voiceStarted: false }, { voiceStarted: true }],
  );
  puts[1]!.reply.resolve(Response.json({ ...settings, voiceStarted: true }));
  await back;
  assert.equal(store.useNotificationSettings().voiceStarted, true);
});

test("a failure only undoes fields it still owns, and a slower refresh never undoes a newer change", async () => {
  const store = await freshStore();
  const responses: Array<ReturnType<typeof deferred>> = [];
  vi.spyOn(globalThis, "fetch").mockImplementation(async () => {
    const next = deferred();
    responses.push(next);
    return next.promise;
  });
  const space = { spaceId: "space0000001" };
  const read = () => store.overrideFor(store.useNotificationSettings(), space);

  const refresh = store.refreshNotificationSettings();
  await Promise.resolve();
  const level = store.changeSpaceNotifications("space0000001", { level: "nothing" });
  const mute = store.changeSpaceNotifications("space0000001", { mutedUntil: "forever" });
  assert.deepEqual(read(), { ...space, level: "nothing", mutedUntil: "forever" });
  await new Promise((resolve) => setImmediate(resolve));
  const [loaded, levelSaved, muteSaved] = responses;
  loaded.resolve(Response.json(settings));
  await refresh;
  assert.deepEqual(read(), { ...space, level: "nothing", mutedUntil: "forever" }, "the stale refresh is ignored");

  levelSaved.resolve(Response.json({ error: "space not found" }, { status: 404 }));
  await assert.rejects(level, /space not found/);
  assert.deepEqual(read(), { ...space, level: null, mutedUntil: "forever" }, "the pending mute stays");
  muteSaved.resolve(Response.json({ ...space, level: null, mutedUntil: "forever" }));
  await mute;
  assert.deepEqual(read(), { ...space, level: null, mutedUntil: "forever" });

  const older = store.changeSpaceNotifications("space0000001", { level: "all" });
  const newer = store.changeSpaceNotifications("space0000001", { level: "mentions" });
  const [olderSaved, newerSaved] = responses.slice(3);
  olderSaved.resolve(Response.json({ error: "space not found" }, { status: 404 }));
  await assert.rejects(older);
  assert.equal(read()?.level, "mentions", "an older failure leaves the newer choice alone");
  newerSaved.resolve(Response.json({ ...space, level: "mentions", mutedUntil: "forever" }));
  await newer;
  assert.equal(read()?.level, "mentions");
});

test("a timed mute ends on its own, as it does on the server", async () => {
  vi.useFakeTimers({ now: new Date("2026-10-08T12:00:00Z") });
  const store = await freshStore();
  vi.spyOn(globalThis, "fetch").mockImplementation(async () =>
    Response.json({
      level: "all",
      mobile: "whenInactive",
      overrides: [{ conversationId: "dm0000000001", level: "nothing", mutedUntil: "2026-10-08T12:15:00Z" }],
    }),
  );
  await store.refreshNotificationSettings();
  const read = () => store.overrideFor(store.useNotificationSettings(), { conversationId: "dm0000000001" });
  assert.equal(read()?.mutedUntil, "2026-10-08T12:15:00Z");
  vi.advanceTimersByTime(15 * 60_000 + 1_000);
  assert.deepEqual(read(), { conversationId: "dm0000000001", level: "nothing", mutedUntil: null });
});

test("feedback notifications visit the conversation at the report's thread; others keep their routes", () => {
  const base = {
    type: "notification.created",
    seq: "1",
    messageId: "m".repeat(15),
    title: "Alice · Feedback",
    body: "help",
    createdAt: new Date().toISOString(),
  } as const satisfies Partial<MessageNotification>;
  const channel = { ...base, kind: "feedback", spaceId: "s".repeat(12), channelId: "c".repeat(12) };
  assert.equal(
    notificationLocation(channel),
    `/spaces?feedback=${"c".repeat(12)}&message=${"m".repeat(15)}&thread=${"m".repeat(15)}`,
  );
  assert.equal(
    notificationLocation({ ...channel, threadRootId: "r".repeat(15) }),
    `/spaces?feedback=${"c".repeat(12)}&message=${"m".repeat(15)}&thread=${"r".repeat(15)}`,
  );
  assert.equal(
    notificationLocation({ ...base, kind: "feedback", conversationId: "d".repeat(12) }),
    `/spaces?feedback=${"d".repeat(12)}&message=${"m".repeat(15)}&thread=${"m".repeat(15)}`,
  );
  assert.equal(
    notificationLocation({ ...channel, kind: "mention.user" }),
    `/spaces?space=${"s".repeat(12)}&channel=${"c".repeat(12)}`,
  );
  assert.equal(notificationLocation({ ...channel, channelId: "../x" }), undefined);
});

test("a call starting in a DM rings and opens the DM; voice in a space channel does not ring", () => {
  const now = Date.parse("2026-12-01T12:00:00Z");
  const call = {
    type: "notification.created",
    seq: "7",
    kind: "voice.started",
    notificationId: "42",
    conversationId: "d".repeat(12),
    title: "Alice",
    body: "Alice is calling you.",
    senderId: "a".repeat(12),
    senderAvatarId: 3,
    createdAt: new Date(now - 2_000).toISOString(),
  } as const;
  assert.equal(notificationLocation(call), `/spaces?dm=${"d".repeat(12)}`);
  assert.deepEqual(ringingFrom(call, now), {
    notificationId: "42",
    conversationId: "d".repeat(12),
    title: "Alice",
    body: "Alice is calling you.",
    caller: { id: "a".repeat(12), avatarId: 3, avatarUrl: undefined },
    at: now - 2_000,
  });
  const space = { ...call, conversationId: undefined, spaceId: "s".repeat(12), channelId: "c".repeat(12) };
  assert.equal(notificationLocation(space), `/spaces?space=${"s".repeat(12)}&channel=${"c".repeat(12)}`);
  assert.equal(ringingFrom(space, now), undefined);
  // A replayed call that already stopped ringing stays quiet.
  assert.equal(ringingFrom({ ...call, createdAt: new Date(now - RING_MS - 1).toISOString() }, now), undefined);
  assert.equal(ringingFrom({ ...call, kind: "direct.message" }, now), undefined);
});

test("the feedback inbox lists each thread once by its newest report", () => {
  const report = (id: string, root: string, extra: Partial<FeedbackReport> = {}): FeedbackReport => ({
    id,
    messageId: id,
    threadRootId: root,
    createdAt: "2026-10-11T19:00:00Z",
    text: "",
    attachments: 0,
    reporter: { id: "u", username: "alice", displayName: "Alice" },
    channel: { id: "c", name: "plans", direct: false },
    space: { id: "s", name: "Studio" },
    replyCount: 0,
    answered: false,
    ...extra,
  });
  const reports = [report("b", "a"), report("a", "a", { answered: true }), report("x", "x", { text: " hi " })];
  assert.deepEqual(
    feedbackThreads(reports).map((item) => item.id),
    ["b", "x"],
  );
  assert.equal(feedbackPlace(reports[0]), "#plans · Studio");
  assert.equal(
    feedbackPlace(report("d", "d", { space: null, channel: { id: "d", name: "Alice & Bob", direct: true } })),
    "DM · Alice & Bob",
  );
  assert.equal(feedbackPreview(reports[2]), "hi");
  assert.equal(feedbackPreview(report("f", "f", { attachments: 1 })), "Sent a file");
  assert.equal(feedbackPreview(report("g", "g", { attachments: 3 })), "Sent 3 files");
});
