import assert from "node:assert/strict";
import { test, type TestContext, vi } from "vitest";
import { AppGateway, setAppGateway, watchPresence } from "../gateway/client.ts";
import { watchPresence as watchMediaPresence } from "../media/presence.ts";
import { callSnapshot } from "../media/events.ts";
import { watchBrowserNotifications, setBrowserNotificationsEnabled } from "../account/browser-notifications.ts";

class FakeWindow extends EventTarget {
  location = { protocol: "https:", host: "caper.test" };
}

test("media projections reject wrong revisions and track shapes before reconciliation", () => {
  const person = { id: "peer", name: "Peer", muted: true, deafened: false };
  const spectator = { type: "snapshot", revision: 7, participants: [person] };
  assert.deepEqual(callSnapshot(spectator, true).participants, [{ ...person, tracks: [] }]);
  const authenticated = { ...spectator, participants: [{ ...person, tracks: [{ id: "mic", kind: "microphone" }] }] };
  assert.deepEqual(callSnapshot(authenticated, false), authenticated);
  assert.throws(() => callSnapshot(authenticated, true), /Invalid live update/);
  assert.throws(() => callSnapshot(spectator, false), /Invalid live update/);
  for (const revision of [-1, 1.5, Number.MAX_SAFE_INTEGER + 1, "7"]) {
    assert.throws(() => callSnapshot({ ...authenticated, revision }, false), /Invalid live update/);
  }
  for (const sessionStartedAt of [null, undefined, 1_234_567]) {
    assert.equal(callSnapshot({ ...authenticated, sessionStartedAt }, false).sessionStartedAt, sessionStartedAt);
    assert.equal(callSnapshot({ ...spectator, sessionStartedAt }, true).sessionStartedAt, sessionStartedAt);
  }
  for (const sessionStartedAt of [-1, 1.5, Number.MAX_SAFE_INTEGER + 1, "1234", Infinity]) {
    assert.throws(() => callSnapshot({ ...spectator, sessionStartedAt }, true), /Invalid live update/);
  }
  // Kinds this client doesn't know yet are listed, never pulled, so a newer
  // server's tracks can't break an open tab.
  const sharing = [
    { id: "mic", kind: "microphone" },
    { id: "screen", kind: "screen" },
    { id: "sound", kind: "screenAudio" },
    { id: "later", kind: "camera" },
  ];
  assert.deepEqual(
    callSnapshot({ ...authenticated, participants: [{ ...person, tracks: sharing }] }, false).participants[0].tracks,
    sharing,
  );
  for (const track of [{ id: "camera" }, { id: "camera", kind: 1 }, { kind: "screen" }]) {
    assert.throws(
      () => callSnapshot({ ...authenticated, participants: [{ ...person, tracks: [track] }] }, false),
      /Invalid live update/,
    );
  }
});

class FakeSocket extends EventTarget {
  readonly sent: Array<Record<string, unknown>> = [];
  closed = false;
  readonly url: string;

  constructor(url: string) {
    super();
    this.url = url;
  }
  send(data: string) {
    this.sent.push(JSON.parse(data));
  }
  close() {
    this.closed = true;
  }
  frame(value: unknown) {
    this.dispatchEvent(new MessageEvent("message", { data: JSON.stringify(value) }));
  }
  fail() {
    this.dispatchEvent(new Event("close"));
  }
}

function setup(t: TestContext) {
  const originalWindow = globalThis.window;
  Object.defineProperty(globalThis, "window", { configurable: true, value: new FakeWindow() });
  t.onTestFinished(() => {
    Object.defineProperty(globalThis, "window", { configurable: true, value: originalWindow });
  });
  let nextId = 0;
  vi.spyOn(globalThis.crypto, "randomUUID").mockImplementation(
    () => `00000000-0000-4000-8000-${String(++nextId).padStart(12, "0")}`,
  );
  const sockets: FakeSocket[] = [];
  const gateway = new AppGateway(
    (url) => {
      const socket = new FakeSocket(url);
      sockets.push(socket);
      return socket;
    },
    () => 0,
  );
  t.onTestFinished(() => gateway.destroy());
  const hello = (index: number, serverTime = Date.now()) =>
    sockets[index].frame({
      type: "hello",
      idleTimeoutSeconds: 600,
      serverTime,
    });
  const subscribe = (index: number, offset = 0) =>
    sockets[index].sent.filter((frame) => frame.type === "subscribe")[offset];
  return { gateway, sockets, hello, subscribe };
}

test("chat, media, and scoped presence share one credential-free same-origin socket", async (t) => {
  const f = setup(t);
  const chat = f.gateway.subscribe(
    { kind: "chat", channelId: "general", after: "4" },
    { event: () => undefined, cursor: () => "4" },
  );
  const media = f.gateway.subscribe({ kind: "media", token: "media-secret" }, { event: () => undefined });
  const presence = f.gateway.subscribe(
    { kind: "presence", spaceId: "space", userIds: ["one", "two"] },
    { event: () => undefined },
  );
  t.onTestFinished(() => {
    chat.unsubscribe();
    media.unsubscribe();
    presence.unsubscribe();
  });

  assert.equal(f.sockets.length, 1);
  assert.equal(f.sockets[0].url, "wss://caper.test/api/chat/events");
  assert.equal(new URL(f.sockets[0].url).search, "", "capabilities never enter the URL");
  f.hello(0);
  const frames = f.sockets[0].sent.filter((frame) => frame.type === "subscribe");
  assert.deepEqual(
    frames.map((frame) => frame.kind),
    ["chat", "media", "presence"],
  );
  assert.equal(frames[1].token, "media-secret");
  assert.deepEqual(frames[2].userIds, ["one", "two"]);
  for (const frame of frames) f.sockets[0].frame({ type: "subscribed", id: frame.id });
  await Promise.all([chat.ready, media.ready, presence.ready]);
});

test("handoff retains the old socket through overlap and promotes only after chat catches up", (t) => {
  const f = setup(t);
  let cursor = "5";
  const delivered: string[] = [];
  const subscription = f.gateway.subscribe(
    { kind: "chat", channelId: "general", after: cursor },
    {
      cursor: () => cursor,
      event: (event) => {
        const value = event as { type: string; seq?: string };
        if (value.type === "message.created" && BigInt(value.seq!) > BigInt(cursor)) {
          cursor = value.seq!;
          delivered.push(cursor);
        }
      },
    },
  );
  t.onTestFinished(() => subscription.unsubscribe());
  f.hello(0);
  const id = f.subscribe(0).id;
  f.sockets[0].frame({ type: "event", id, event: { type: "ready", cursor: "5" } });
  f.sockets[0].frame({ type: "subscribed", id });
  f.sockets[0].frame({ type: "migrating" });
  assert.equal(f.sockets.length, 2);
  f.hello(1);
  assert.equal(f.subscribe(1).after, "5");

  f.sockets[0].frame({ type: "event", id, event: { type: "message.created", seq: "6" } });
  f.sockets[1].frame({ type: "event", id, event: { type: "ready", cursor: "5" } });
  f.sockets[1].frame({ type: "subscribed", id });
  assert.equal(f.sockets[0].closed, false, "subscribed is not enough while the old stream is ahead");
  f.sockets[1].frame({ type: "event", id, event: { type: "message.created", seq: "6" } });
  assert.equal(f.sockets[0].closed, true);
  assert.deepEqual(delivered, ["6"], "overlap is delivered once to the logical consumer");
});

test("candidate gaps or failure cannot kill a healthy active stream", (t) => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const f = setup(t);
  let cursor = "2";
  const delivered: string[] = [];
  const subscription = f.gateway.subscribe(
    { kind: "chat", channelId: "general", after: cursor },
    {
      cursor: () => cursor,
      event: (event) => {
        const seq = (event as { seq?: string }).seq;
        if (seq && BigInt(seq) > BigInt(cursor)) {
          cursor = seq;
          delivered.push(seq);
        }
      },
    },
  );
  t.onTestFinished(() => subscription.unsubscribe());
  f.hello(0);
  const id = f.subscribe(0).id;
  f.sockets[0].frame({ type: "event", id, event: { type: "ready", cursor } });
  f.sockets[0].frame({ type: "subscribed", id });
  f.sockets[0].frame({ type: "migrating" });
  f.hello(1);
  f.sockets[1].frame({ type: "event", id, event: { type: "message.created", seq: "4" } });
  assert.equal(f.sockets[1].closed, true, "a candidate gap rejects only the candidate");
  assert.equal(f.sockets[0].closed, false);
  f.sockets[0].frame({ type: "event", id, event: { type: "message.created", seq: "3" } });
  assert.deepEqual(delivered, ["3"]);
});

test("candidate resync retries without resetting healthy chat; active resync still reaches chat", (t) => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const f = setup(t);
  let cursor = "5";
  const delivered: string[] = [];
  const subscription = f.gateway.subscribe(
    { kind: "chat", channelId: "general", after: cursor },
    {
      cursor: () => cursor,
      event: (event) => {
        const value = event as { type: string; seq?: string };
        delivered.push(value.type);
        if (value.seq) cursor = value.seq;
      },
    },
  );
  t.onTestFinished(() => subscription.unsubscribe());
  f.hello(0);
  const id = f.subscribe(0).id;
  f.sockets[0].frame({ type: "event", id, event: { type: "ready", cursor } });
  f.sockets[0].frame({ type: "subscribed", id });
  f.sockets[0].frame({ type: "migrating" });
  f.hello(1);
  f.sockets[1].frame({ type: "event", id, event: { type: "resync_required" } });
  assert.deepEqual(delivered, ["ready"], "a failed replacement cannot request a history reload");
  assert.equal(f.sockets[1].closed, true);
  assert.equal(f.sockets[0].closed, false);
  f.sockets[0].frame({ type: "event", id, event: { type: "message.created", seq: "6" } });
  assert.equal(cursor, "6");
  vi.advanceTimersByTime(1_000);
  assert.equal(f.sockets.length, 3, "the replacement is retried");
  f.hello(2);
  assert.equal(f.subscribe(2).after, "6", "retry resumes at the latest applied cursor");
  f.sockets[2].frame({ type: "event", id, event: { type: "ready", cursor } });
  f.sockets[2].frame({ type: "subscribed", id });
  assert.equal(f.sockets[0].closed, true);
  f.sockets[2].frame({ type: "event", id, event: { type: "resync_required" } });
  assert.deepEqual(delivered, ["ready", "message.created", "ready", "resync_required"]);
});

test("repeated deployments keep chat and media online through a failed candidate and delayed snapshots", (t) => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const f = setup(t);
  let cursor = "5";
  const delivered: string[] = [];
  const revisions: number[] = [];
  const chatStatus: boolean[] = [];
  const mediaStatus: boolean[] = [];
  const chat = f.gateway.subscribe(
    { kind: "chat", channelId: "general", after: cursor },
    {
      cursor: () => cursor,
      status: (online) => chatStatus.push(online),
      event: (event) => {
        const seq = (event as { seq?: string }).seq;
        if (seq && BigInt(seq) > BigInt(cursor)) {
          cursor = seq;
          delivered.push(seq);
        }
      },
    },
  );
  const media = f.gateway.subscribe(
    { kind: "media", channelId: "voice", token: "existing-session" },
    {
      status: (online) => mediaStatus.push(online),
      event: (event) => revisions.push((event as { revision: number }).revision),
    },
  );
  t.onTestFinished(() => {
    chat.unsubscribe();
    media.unsubscribe();
  });
  f.hello(0);
  f.sockets[0].frame({ type: "event", id: chat.id, event: { type: "ready", cursor } });
  f.sockets[0].frame({ type: "subscribed", id: chat.id });
  f.sockets[0].frame({ type: "event", id: media.id, event: { type: "snapshot", revision: 8, participants: [] } });
  f.sockets[0].frame({ type: "subscribed", id: media.id });

  f.sockets[0].frame({ type: "migrating" });
  f.sockets[1].fail();
  f.sockets[0].frame({ type: "event", id: chat.id, event: { type: "message.created", seq: "6" } });
  assert.equal(f.sockets[0].closed, false, "replacement failure leaves the draining socket usable");
  vi.advanceTimersByTime(188);
  assert.equal(f.sockets.length, 3);

  for (const [activeIndex, candidateIndex, seq, revision] of [
    [0, 2, "7", 9],
    [2, 3, "8", 10],
  ] as const) {
    if (activeIndex !== 0) f.sockets[activeIndex].frame({ type: "migrating" });
    f.hello(candidateIndex);
    const active = f.sockets[activeIndex];
    const candidate = f.sockets[candidateIndex];
    assert.equal(f.subscribe(candidateIndex).after, cursor, "each handoff resumes at the applied cursor");
    assert.equal(f.subscribe(candidateIndex, 1).token, "existing-session", "media keeps the same capability");
    candidate.frame({ type: "event", id: chat.id, event: { type: "ready", cursor } });
    active.frame({ type: "event", id: chat.id, event: { type: "message.created", seq } });
    candidate.frame({ type: "subscribed", id: chat.id });
    candidate.frame({ type: "event", id: chat.id, event: { type: "message.created", seq } });
    candidate.frame({
      type: "event",
      id: media.id,
      event: { type: "snapshot", revision: revision - 2, participants: [] },
    });
    candidate.frame({ type: "subscribed", id: media.id });
    assert.equal(active.closed, false, "chat catch-up cannot promote a stale media subscription");
    active.frame({ type: "event", id: media.id, event: { type: "snapshot", revision, participants: [] } });
    candidate.frame({
      type: "event",
      id: media.id,
      event: { type: "snapshot", revision: revision - 1, participants: [] },
    });
    assert.equal(active.closed, false, "the old stream continues carrying newer state during catch-up");
    candidate.frame({ type: "event", id: media.id, event: { type: "snapshot", revision, participants: [] } });
    assert.equal(active.closed, true);
    assert.equal(candidate.closed, false);
  }
  assert.deepEqual(delivered, ["6", "7", "8"], "overlap neither loses nor duplicates chat messages");
  assert.deepEqual(revisions, [8, 9, 10], "stale candidate snapshots never overwrite current media state");
  assert.deepEqual(chatStatus, [false, true, true, true], "handoffs do not mark established chat offline");
  assert.deepEqual(mediaStatus, [false, true, true, true], "handoffs do not mark established media offline");
});

test("pending commands retry with identical identity on reconnect, command_pending, and gateway draining", async (t) => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const f = setup(t);
  const result = f.gateway.command({ method: "media.state", token: "secret", body: { muted: true }, timeoutMs: 5_000 });
  f.hello(0);
  const first = f.sockets[0].sent.find((frame) => frame.type === "command")!;
  f.sockets[0].frame({
    type: "result",
    id: first.id,
    status: 409,
    body: { code: "command_pending", error: "pending" },
  });
  vi.advanceTimersByTime(100);
  const retry = f.sockets[0].sent.filter((frame) => frame.type === "command").at(-1)!;
  assert.deepEqual(retry, first);

  f.sockets[0].fail();
  vi.advanceTimersByTime(188);
  f.hello(1);
  const reconnectRetry = f.sockets[1].sent.find((frame) => frame.type === "command")!;
  assert.deepEqual(reconnectRetry, first, "reconnect preserves id and issuedAt for backend deduplication");
  f.sockets[1].frame({
    type: "result",
    id: first.id,
    status: 503,
    body: { code: "gateway_draining", error: "draining" },
  });
  assert.equal(f.sockets.length, 3);
  f.hello(2);
  const drainingRetry = f.sockets[2].sent.find((frame) => frame.type === "command")!;
  assert.deepEqual(drainingRetry, first, "drain retry waits for the replacement and keeps the command identity");
  f.sockets[2].frame({ type: "result", id: first.id, status: 200, body: { ok: true } });
  assert.deepEqual(await result, { ok: true });
});

for (const interruption of ["disconnect", "handoff", "draining", "pending"] as const) {
  test(`typing pulses are not queued or retried after ${interruption}`, async (t) => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const f = setup(t);
    await assert.rejects(f.gateway.command({ method: "typing" }), /reconnecting/);
    assert.equal(f.sockets.length, 0, "typing alone cannot open a connection or queue old activity");
    const subscription = f.gateway.subscribe(
      { kind: "chat", channelId: "general", after: "0" },
      { event: () => undefined },
    );
    void subscription.ready.catch(() => undefined);
    t.onTestFinished(() => subscription.unsubscribe());
    f.hello(0);
    f.sockets[0].frame({ type: "subscribed", id: subscription.id });
    const pulse = f.gateway.command({
      method: "typing",
      channelId: "general",
      body: { typing: true },
      timeoutMs: 2_000,
    });
    const lost = assert.rejects(pulse);
    const first = f.sockets[0].sent.find((frame) => frame.type === "command")!;
    assert.equal(first.method, "typing");

    if (interruption === "disconnect") {
      f.sockets[0].fail();
      vi.advanceTimersByTime(188);
      f.hello(1);
    } else if (interruption === "handoff") {
      f.sockets[0].frame({ type: "migrating" });
      f.hello(1);
      f.sockets[1].frame({ type: "subscribed", id: subscription.id });
      assert.equal(f.sockets[0].closed, true);
    } else {
      f.sockets[0].frame({
        type: "result",
        id: first.id,
        status: interruption === "draining" ? 503 : 409,
        body: { code: interruption === "draining" ? "gateway_draining" : "command_pending" },
      });
      vi.advanceTimersByTime(1_000);
    }
    await lost;
    assert.equal(f.sockets.flatMap((socket) => socket.sent).filter((frame) => frame.type === "command").length, 1);

    const current = f.sockets.at(-1)!;
    const stop = f.gateway.command({ method: "typing", channelId: "general", body: { typing: false } });
    const latest = current.sent.filter((frame) => frame.type === "command").at(-1)!;
    assert.deepEqual(latest.body, { typing: false });
    current.frame({ type: "result", id: latest.id, status: 204, body: null });
    await stop;
  });
}

test("local presence follows connection and the server idle timeout without a presence subscription", (t) => {
  const f = setup(t);
  let now = 10_000;
  vi.spyOn(Date, "now").mockImplementation(() => now);
  f.gateway.reportActivity();
  assert.equal(f.gateway.localPresence(false), "offline");
  const subscription = f.gateway.subscribe({ kind: "chat", channelId: "general" }, { event: () => undefined });
  void subscription.ready.catch(() => undefined);
  t.onTestFinished(() => subscription.unsubscribe());
  f.sockets[0].frame({ type: "hello", idleTimeoutSeconds: 12, serverTime: now });
  now += 11_999;
  assert.equal(f.gateway.localPresence(true), "online");
  now++;
  assert.equal(f.gateway.localPresence(true), "idle");
  assert.equal(f.gateway.localPresence(false), "offline");
  globalThis.window.dispatchEvent(new Event("pointerdown"));
  assert.equal(f.gateway.localPresence(true), "online");
  assert.equal(f.sockets[0].sent.filter((frame) => frame.type === "subscribe").length, 1);
});

test("pointer movement reports throttled activity without focus state", (t) => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const f = setup(t);
  const subscription = f.gateway.subscribe(
    { kind: "presence", spaceId: "space", userIds: [] },
    { event: () => undefined },
  );
  void subscription.ready.catch(() => undefined);
  t.onTestFinished(() => subscription.unsubscribe());
  f.hello(0);

  globalThis.window.dispatchEvent(new Event("pointermove"));
  globalThis.window.dispatchEvent(new Event("pointermove"));
  vi.advanceTimersByTime(999);
  assert.equal(f.sockets[0].sent.filter((frame) => frame.type === "activity").length, 0);
  vi.advanceTimersByTime(1);
  const activity = f.sockets[0].sent.filter((frame) => frame.type === "activity");
  assert.equal(activity.length, 1);
  assert.equal(typeof activity[0].activityAgeMs, "number");
});

test("typing wakes an idle tab immediately, but focus alone does not", (t) => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const f = setup(t);
  let now = 50_000;
  vi.spyOn(Date, "now").mockImplementation(() => now);
  f.gateway.reportActivity();
  const subscription = f.gateway.subscribe(
    { kind: "presence", spaceId: "space", userIds: [] },
    { event: () => undefined },
  );
  void subscription.ready.catch(() => undefined);
  t.onTestFinished(() => subscription.unsubscribe());
  f.sockets[0].frame({ type: "hello", idleTimeoutSeconds: 10, serverTime: now });
  now += 10_000;
  assert.equal(f.gateway.localPresence(true), "idle");

  globalThis.window.dispatchEvent(new Event("focus"));
  assert.equal(f.gateway.localPresence(true), "idle");
  globalThis.window.dispatchEvent(new Event("keydown"));
  assert.equal(f.gateway.localPresence(true), "online");
  assert.equal(f.sockets[0].sent.filter((frame) => frame.type === "activity").length, 1);

  now += 10_000;
  assert.equal(f.gateway.localPresence(true), "idle");
  globalThis.window.dispatchEvent(new Event("input"));
  assert.equal(f.gateway.localPresence(true), "online");
  assert.equal(f.sockets[0].sent.filter((frame) => frame.type === "activity").length, 2);
});

test("resubscribing during the idle grace period still closes the socket once idle again", (t) => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const f = setup(t);
  const listen = () => {
    const subscription = f.gateway.subscribe({ kind: "chat", channelId: "general" }, { event: () => undefined });
    void subscription.ready.catch(() => undefined);
    return subscription;
  };
  const first = listen();
  f.hello(0);
  // A channel switch: the old conversation leaves just before the new one subscribes.
  first.unsubscribe();
  const second = listen();
  vi.advanceTimersByTime(1_000);
  assert.equal(f.sockets[0].closed, false, "a live subscription keeps the socket");
  second.unsubscribe();
  vi.advanceTimersByTime(999);
  assert.equal(f.sockets[0].closed, false);
  vi.advanceTimersByTime(1);
  assert.equal(f.sockets[0].closed, true, "the idle socket closes after its grace period");
});

test("a command is stamped once from the first server clock and preserves that stamp on retry", (t) => {
  vi.useFakeTimers({ toFake: ["setTimeout", "Date", "clearTimeout"], now: 1_700_000_000_000 });
  const f = setup(t);
  const serverTime = Date.now() + 45_000;
  void f.gateway.command({ method: "media.snapshot", timeoutMs: 5_000 }).catch(() => undefined);
  assert.equal(
    f.sockets[0].sent.some((frame) => frame.type === "command"),
    false,
  );
  f.hello(0, serverTime);
  const first = f.sockets[0].sent.find((frame) => frame.type === "command")!;
  assert.equal(first.issuedAt, serverTime);

  f.sockets[0].fail();
  vi.advanceTimersByTime(188);
  f.hello(1, serverTime + 90_000);
  assert.deepEqual(
    f.sockets[1].sent.find((frame) => frame.type === "command"),
    first,
  );
});

test("queued frames for an unsubscribed logical ID do not disconnect healthy subscriptions", (t) => {
  const f = setup(t);
  const stale = f.gateway.subscribe({ kind: "chat", channelId: "old" }, { event: () => undefined });
  const received: unknown[] = [];
  const healthy = f.gateway.subscribe(
    { kind: "chat", channelId: "current" },
    { event: (event) => received.push(event) },
  );
  void stale.ready.catch(() => undefined);
  t.onTestFinished(() => healthy.unsubscribe());
  f.hello(0);
  const staleId = f.subscribe(0, 0).id as string;
  const healthyId = f.subscribe(0, 1).id as string;
  stale.unsubscribe();

  f.sockets[0].frame({ type: "event", id: staleId, event: { type: "typing.updated" } });
  f.sockets[0].frame({ type: "subscribed", id: staleId });
  f.sockets[0].frame({ type: "error", id: staleId, status: 403, error: "expired" });
  f.sockets[0].frame({ type: "event", id: healthyId, event: { type: "typing.updated" } });
  f.sockets[0].frame({ type: "subscribed", id: healthyId });

  assert.equal(f.sockets[0].closed, false);
  assert.deepEqual(received, [{ type: "typing.updated" }]);
});

test("subscription 503 retries the same ID while authorization errors terminate it", async (t) => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const f = setup(t);
  const live: boolean[] = [];
  const transient = f.gateway.subscribe(
    { kind: "presence", spaceId: "space", userIds: ["one"] },
    {
      event: () => undefined,
      status: (online) => live.push(online),
    },
  );
  f.hello(0);
  const transientId = f.subscribe(0).id;
  f.sockets[0].frame({ type: "error", id: transientId, status: 503, error: "draining" });
  vi.advanceTimersByTime(187);
  assert.equal(f.sockets[0].sent.filter((frame) => frame.type === "subscribe").length, 1);
  vi.advanceTimersByTime(1);
  const retried = f.sockets[0].sent.filter((frame) => frame.type === "subscribe");
  assert.equal(retried.length, 2);
  assert.equal(retried[1].id, transientId);
  f.sockets[0].frame({ type: "subscribed", id: transientId });
  await transient.ready;
  assert.deepEqual(live, [false, false, true]);

  f.sockets[0].frame({ type: "migrating" });
  f.hello(1);
  f.sockets[1].frame({ type: "error", id: transientId, status: 503, error: "candidate draining" });
  assert.equal(f.sockets[1].closed, true);
  assert.equal(f.sockets[0].closed, false);
  assert.deepEqual(live, [false, false, true], "candidate failure does not mark the healthy active stream offline");

  const errors: number[] = [];
  const denied = f.gateway.subscribe(
    { kind: "presence", spaceId: "space", userIds: ["two"] },
    {
      event: () => undefined,
      error: (error) => errors.push(error.status),
    },
  );
  const deniedId = f.sockets[0].sent.filter((frame) => frame.type === "subscribe").at(-1)!.id;
  f.sockets[0].frame({ type: "error", id: deniedId, status: 403, error: "forbidden" });
  await assert.rejects(denied.ready, (error: unknown) => (error as { status?: number }).status === 403);
  assert.equal(
    f.sockets[0].sent.some((frame) => frame.type === "unsubscribe" && frame.id === deniedId),
    true,
    "terminal subscription errors release the server-side active slot",
  );
  vi.advanceTimersByTime(5_000);
  assert.equal(f.sockets[0].sent.filter((frame) => frame.type === "subscribe" && frame.id === deniedId).length, 1);
  assert.deepEqual(errors, [403]);
  transient.unsubscribe();
});

test("promotion resolves a subscription first established on the candidate", async (t) => {
  const f = setup(t);
  const existing = f.gateway.subscribe(
    { kind: "chat", channelId: "existing", after: "0" },
    { event: () => undefined, cursor: () => "0" },
  );
  f.hello(0);
  const existingId = f.subscribe(0).id;
  f.sockets[0].frame({ type: "event", id: existingId, event: { type: "ready", cursor: "0" } });
  f.sockets[0].frame({ type: "subscribed", id: existingId });
  await existing.ready;
  t.onTestFinished(() => existing.unsubscribe());

  f.sockets[0].frame({ type: "migrating" });
  const candidateOnly = f.gateway.subscribe(
    { kind: "chat", channelId: "new", after: "0" },
    { event: () => undefined, cursor: () => "0" },
  );
  t.onTestFinished(() => candidateOnly.unsubscribe());
  f.hello(1);
  for (const frame of f.sockets[1].sent.filter((value) => value.type === "subscribe")) {
    f.sockets[1].frame({ type: "event", id: frame.id, event: { type: "ready", cursor: "0" } });
    f.sockets[1].frame({ type: "subscribed", id: frame.id });
  }
  await candidateOnly.ready;
  assert.equal(f.sockets[0].closed, true);
});

test("handoff waits for a media snapshot at least as new as the applied revision", (t) => {
  const f = setup(t);
  const revisions: number[] = [];
  const subscription = f.gateway.subscribe(
    { kind: "media" },
    {
      event: (event) => revisions.push((event as { revision: number }).revision),
    },
  );
  t.onTestFinished(() => subscription.unsubscribe());
  f.hello(0);
  const id = f.subscribe(0).id;
  f.sockets[0].frame({ type: "event", id, event: { type: "snapshot", revision: 5, participants: [] } });
  f.sockets[0].frame({ type: "subscribed", id });
  f.sockets[0].frame({ type: "migrating" });
  f.hello(1);
  f.sockets[1].frame({ type: "event", id, event: { type: "snapshot", revision: 4, participants: [] } });
  f.sockets[1].frame({ type: "subscribed", id });
  assert.equal(f.sockets[0].closed, false);

  f.sockets[0].frame({ type: "event", id, event: { type: "snapshot", revision: 6, participants: [] } });
  f.sockets[1].frame({ type: "event", id, event: { type: "snapshot", revision: 5, participants: [] } });
  assert.equal(f.sockets[0].closed, false);
  f.sockets[1].frame({ type: "event", id, event: { type: "snapshot", revision: 6, participants: [] } });
  assert.equal(f.sockets[0].closed, true);
  assert.deepEqual(revisions, [5, 6]);
});

test("candidate presence snapshots remain hidden until promotion and only the latest is applied", (t) => {
  const f = setup(t);
  const states: string[] = [];
  const subscription = f.gateway.subscribe(
    { kind: "presence", spaceId: "space", userIds: ["one"] },
    {
      event: (event) => states.push((event as { members: Array<{ status: string }> }).members[0].status),
    },
  );
  t.onTestFinished(() => subscription.unsubscribe());
  f.hello(0);
  const id = f.subscribe(0).id;
  const snapshot = (status: string) => ({ type: "snapshot", members: [{ userId: "one", status }] });
  f.sockets[0].frame({ type: "event", id, event: snapshot("online") });
  f.sockets[0].frame({ type: "subscribed", id });
  f.sockets[0].frame({ type: "migrating" });
  f.hello(1);
  f.sockets[1].frame({ type: "event", id, event: snapshot("offline") });
  f.sockets[1].frame({ type: "event", id, event: snapshot("idle") });
  assert.deepEqual(states, ["online"]);
  f.sockets[0].frame({ type: "event", id, event: snapshot("online") });
  assert.deepEqual(states, ["online", "online"]);
  f.sockets[1].frame({ type: "subscribed", id });
  assert.equal(f.sockets[0].closed, true);
  assert.deepEqual(states, ["online", "online", "idle"]);
});

test("legacy spectator presence reports live status across gateway reconnect", (t) => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const f = setup(t);
  setAppGateway(f.gateway);
  t.onTestFinished(() => setAppGateway(undefined));
  const live: boolean[] = [];
  const stop = watchMediaPresence(
    () => undefined,
    (online) => live.push(online),
  );
  t.onTestFinished(stop);
  f.hello(0);
  const id = f.subscribe(0).id;
  f.sockets[0].frame({ type: "event", id, event: { type: "snapshot", revision: 1, participants: [] } });
  f.sockets[0].frame({ type: "subscribed", id });
  f.sockets[0].fail();
  vi.advanceTimersByTime(188);
  f.hello(1);
  f.sockets[1].frame({ type: "event", id, event: { type: "snapshot", revision: 2, participants: [] } });
  f.sockets[1].frame({ type: "subscribed", id });
  assert.deepEqual(live, [false, true, false, true]);
});

test("presence subscriptions reject more than 100 users", (t) => {
  const f = setup(t);
  assert.throws(
    () =>
      f.gateway.subscribe(
        {
          kind: "presence",
          spaceId: "space",
          userIds: Array.from({ length: 101 }, (_, index) => String(index)),
        },
        { event: () => undefined },
      ),
    /at most 100/,
  );
  assert.equal(f.sockets.length, 0);
});

test.for([false, true])("watchPresence delivers explicit or whole-space member states (all=%s)", (all, t) => {
  const f = setup(t);
  setAppGateway(f.gateway);
  t.onTestFinished(() => setAppGateway(undefined));
  const received: unknown[] = [];
  const stop = watchPresence("space", all ? "all" : ["one"], (members) => received.push(members));
  t.onTestFinished(stop);
  f.hello(0);
  const { id, ...request } = f.subscribe(0);
  assert.deepEqual(request, {
    type: "subscribe",
    kind: "presence",
    spaceId: "space",
    ...(all ? { allMembers: true } : { userIds: ["one"] }),
  });
  const members = all
    ? Array.from({ length: 151 }, (_, i) => ({ userId: String(i), status: "online" }))
    : [{ userId: "one", status: "idle" }];
  f.sockets[0].frame({ type: "event", id, event: { type: "snapshot", members } });
  f.sockets[0].frame({ type: "subscribed", id });
  assert.deepEqual(received, [members]);
  // Do Not Disturb replaces online or idle; an offline person never shows it.
  f.sockets[0].frame({
    type: "event",
    id,
    event: {
      type: "snapshot",
      members: [
        { userId: "one", status: "idle", doNotDisturb: true },
        { userId: "two", status: "offline", doNotDisturb: true },
        { userId: "three", status: "online" },
      ],
    },
  });
  assert.deepEqual(received[1], [
    { userId: "one", status: "dnd" },
    { userId: "two", status: "offline" },
    { userId: "three", status: "online" },
  ]);
});

for (const type of ["message.created", "message.reactions", "message.pin", "message.forward", "message.edited"]) {
  test(`${type} advances gateway handoff positions using the event sequence`, (t) => {
    const f = setup(t);
    let cursor = "4";
    const subscription = f.gateway.subscribe(
      { kind: "chat", channelId: "room", after: cursor },
      {
        cursor: () => cursor,
        event: (event) => {
          const seq = (event as { seq?: string }).seq;
          if (seq && BigInt(seq) > BigInt(cursor)) cursor = seq;
        },
      },
    );
    t.onTestFinished(() => subscription.unsubscribe());
    f.hello(0);
    const id = f.subscribe(0).id;
    f.sockets[0].frame({ type: "event", id, event: { type: "ready", cursor } });
    f.sockets[0].frame({ type: "subscribed", id });
    f.sockets[0].frame({ type: "migrating" });
    f.hello(1);
    const event = { type, channelId: "room", seq: "5", message: { seq: "1" } };
    f.sockets[0].frame({ type: "event", id, event });
    f.sockets[1].frame({ type: "event", id, event });
    f.sockets[1].frame({ type: "event", id, event: { type: "ready", cursor: "5" } });
    f.sockets[1].frame({ type: "subscribed", id });
    assert.equal(f.sockets[1].closed, false, "ready checkpoint accounts for every durable event");
    assert.equal(f.sockets[0].closed, true, "caught-up candidate replaces the original socket");
    assert.equal(cursor, "5");

    f.sockets[1].frame({ type: "event", id, event: { type: "message.created", seq: "6" } });
    assert.equal(cursor, "6", "the next live message must not be mistaken for a replay gap");
    assert.equal(f.sockets[1].closed, false);
  });
}

test("forward updates trigger a chat resync on replay gaps without closing the shared socket", (t) => {
  const f = setup(t);
  const delivered: unknown[] = [];
  const subscription = f.gateway.subscribe(
    { kind: "chat", channelId: "room", after: "9007199254740992" },
    { event: (event) => delivered.push(event) },
  );
  void subscription.ready.catch(() => undefined);
  t.onTestFinished(() => subscription.unsubscribe());
  f.hello(0);
  f.sockets[0].frame({
    type: "event",
    id: subscription.id,
    event: { type: "message.forward", seq: "9007199254740994" },
  });
  assert.equal(f.sockets[0].closed, false, "a single chat gap must not kill the shared socket");
  assert.deepEqual(delivered, [{ type: "resync_required", channelId: "room" }]);
});

test("reconnect backoff restarts after a stream stays healthy", (t) => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval"] });
  const f = setup(t);
  const subscription = f.gateway.subscribe({ kind: "chat", channelId: "general" }, { event: () => undefined });
  void subscription.ready.catch(() => undefined);
  t.onTestFinished(() => subscription.unsubscribe());
  // Repeated drops before any heartbeat back off to the 5s ceiling.
  for (let drop = 0; drop < 6; drop++) {
    f.sockets[drop].fail();
    vi.advanceTimersByTime(6_250);
  }
  const healthy = f.sockets.length - 1;
  f.hello(healthy);
  f.sockets[healthy].frame({ type: "heartbeat" });
  f.sockets[healthy].fail();
  vi.advanceTimersByTime(200);
  assert.equal(f.sockets.length, healthy + 2, "a drop after a healthy stream reconnects with the base delay");
});

test("notification handoff replays sparse account IDs once and waits for a real checkpoint", (t) => {
  const f = setup(t);
  const delivered: string[] = [];
  const sub = f.gateway.subscribe(
    { kind: "notifications" },
    {
      event: (value) => {
        const event = value as { type: string; seq: string };
        if (event.type === "notification.created") delivered.push(event.seq);
        if (event.type === "inbox.changed") delivered.push("inbox");
      },
    },
  );
  t.onTestFinished(() => sub.unsubscribe());
  f.hello(0);
  assert.deepEqual(f.subscribe(0), { type: "subscribe", id: sub.id, kind: "notifications", inbox: true });
  const event = (index: number, value: object) => f.sockets[index].frame({ type: "event", id: sub.id, event: value });
  event(0, { type: "ready", cursor: "9007199254740993" });
  f.sockets[0].frame({ type: "subscribed", id: sub.id });
  f.sockets[0].frame({ type: "migrating" });
  f.hello(1);
  assert.equal(f.subscribe(1).after, "9007199254740993");
  f.sockets[1].frame({ type: "subscribed", id: sub.id });
  assert.equal(f.sockets[0].closed, false, "an echoed after cursor is not proof of catch-up");
  event(0, { type: "notification.created", seq: "9007199254740999" });
  event(1, { type: "notification.created", seq: "9007199254740999" });
  // Both sockets announce one inbox change; only the serving one reports it.
  event(0, { type: "inbox.changed" });
  event(1, { type: "inbox.changed" });
  assert.equal(f.sockets[0].closed, false);
  event(1, { type: "ready", cursor: "9007199254741005" }); // Suppressed records also advance the checkpoint.
  assert.equal(f.sockets[0].closed, true);
  event(1, { type: "inbox.changed" });
  assert.deepEqual(delivered, ["9007199254740999", "inbox", "inbox"]);
  f.sockets[1].frame({ type: "migrating" });
  f.hello(2);
  assert.equal(f.subscribe(2).after, "9007199254741005");
});

test("browser alerts show the sender avatar, suppress reading/disabled/stale messages and fence clicks on logout", async (t) => {
  const f = setup(t);
  setAppGateway(f.gateway);
  let focused = true;
  const doc = Object.assign(new EventTarget(), { visibilityState: "visible", hasFocus: () => focused });
  const storage = new Map<string, string>();
  vi.stubGlobal("document", doc);
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => storage.get(key) ?? null,
    setItem: (key: string, value: string) => storage.set(key, value),
    removeItem: (key: string) => storage.delete(key),
  });
  vi.stubGlobal("navigator", {});
  const shown: FakeNotification[] = [];
  class FakeNotification {
    static permission = "granted";
    closed = false;
    onclick?: () => void;
    onclose?: () => void;
    constructor(
      readonly title: string,
      readonly options: NotificationOptions,
    ) {
      shown.push(this);
    }
    close() {
      this.closed = true;
      this.onclose?.();
    }
  }
  vi.stubGlobal("Notification", FakeNotification);
  let destination: string | undefined;
  Object.assign(window, {
    focus: () => {
      focused = true;
    },
    location: {
      protocol: "https:",
      host: "caper.test",
      assign: (url: string) => {
        destination = url;
      },
    },
  });
  const stop = watchBrowserNotifications("account", () => "chan00000001");
  t.onTestFinished(() => {
    stop();
    setAppGateway(undefined);
  });
  f.hello(0);
  const id = f.subscribe(0).id;
  const emit = (seq: number, change: object = {}) =>
    f.sockets[0].frame({
      type: "event",
      id,
      event: {
        type: "notification.created",
        seq: String(seq),
        messageId: `message${seq}`,
        title: "Maya · #design",
        body: "A new sketch",
        spaceId: "space0000001",
        channelId: "chan00000002",
        senderAvatarId: 317,
        createdAt: new Date().toISOString(),
        ...change,
      },
    });
  emit(1, { channelId: "chan00000001" });
  assert.equal(shown.length, 0, "do not alert the conversation currently being read");
  emit(3);
  assert.equal(shown.length, 1);
  assert.equal(shown[0].options.icon, "/images/avatars/v3/317.svg");
  assert.equal(shown[0].options.body, "A new sketch");
  emit(4, { messageId: "message3" });
  assert.equal(shown.length, 1, "duplicate messages do not redisplay even with a newer notification ID");
  setBrowserNotificationsEnabled(false);
  emit(5);
  setBrowserNotificationsEnabled(true);
  emit(6, { createdAt: new Date(Date.now() - 121_000).toISOString() });
  FakeNotification.permission = "denied";
  emit(7);
  FakeNotification.permission = "granted";
  assert.equal(shown.length, 1);
  shown[0].onclick?.();
  assert.equal(destination, "/spaces?space=space0000001&channel=chan00000002");
  emit(8, { conversationId: "dm0000000001", senderAvatarId: null });
  assert.equal(shown[1].options.icon, undefined, "accounts without an avatar retain the OS fallback");
  shown[1].onclick?.();
  assert.equal(destination, "/spaces?dm=dm0000000001");
  const customAvatar = "https://cdn.test/original/Avatar000000001?exp=123&sig=test";
  emit(9, { senderAvatarUrl: customAvatar });
  assert.equal(shown[2].options.icon, customAvatar, "the uploaded picture wins over the preset mascot");
  const media = {
    attachmentUrl: "https://cdn.test/original/photo1?exp=123&sig=test",
    attachmentContentType: "image/png",
    attachmentSize: 3,
  };
  vi.spyOn(globalThis, "fetch").mockResolvedValueOnce(new Response("too many bytes"));
  emit(10, media);
  await vi.waitFor(() => assert.equal(shown.length, 4));
  assert.equal(shown[3].options.body, "A new sketch", "a rejected original preserves the notification text");
  emit(11, { kind: "space.invitation", notificationId: "91", messageId: undefined, channelId: undefined });
  assert.equal(shown.length, 5, "a space invitation needs no message or channel");
  shown[4].onclick?.();
  assert.equal(destination, "/spaces?space=space0000001");
  emit(12, { kind: "space.invitation", notificationId: "91", messageId: undefined, channelId: undefined });
  assert.equal(shown.length, 5, "invitation replay is deduplicated independently of messages");
  emit(13, {
    kind: "channel.invitation",
    notificationId: "92",
    messageId: undefined,
    channelId: "chan00000001",
    senderAvatarUrl: "javascript:invalid",
  });
  assert.equal(shown.length, 6, "reading a channel does not suppress an invitation");
  assert.equal(shown[5].options.icon, "/images/avatars/v3/317.svg", "invalid picture URLs retain the mascot");
  shown[5].onclick?.();
  assert.equal(destination, "/spaces?space=space0000001&invite=chan00000001");
  emit(14, { kind: "space.invitation", notificationId: "93" });
  emit(15, { kind: "channel.invitation", notificationId: "94", conversationId: "dm0000000001" });
  assert.equal(shown.length, 6, "malformed invitations cannot fall through to conversation navigation");
  const request = {
    kind: "direct.request",
    notificationId: "95",
    messageId: undefined,
    spaceId: undefined,
    channelId: undefined,
    conversationId: "dm0000000001",
  };
  emit(16, request);
  assert.equal(shown.length, 7, "a message request is an alert without a message preview");
  assert.equal(shown[6].options.tag, "caper:account:request:95");
  shown[6].onclick?.();
  assert.equal(destination, "/spaces?dm=dm0000000001", "request taps open existing conversation review");
  emit(17, request);
  emit(18, { ...request, notificationId: undefined });
  emit(19, { ...request, notificationId: "96", channelId: "chan00000001" });
  assert.equal(shown.length, 7, "request replay and malformed requests cannot alert");
  const profiles = f.subscribe(0, 1);
  assert.equal(profiles.kind, "profiles");
  const retract = (messageId: string) =>
    f.sockets[0].frame({ type: "event", id: profiles.id, event: { type: "notification.retracted", messageId } });
  retract("message10");
  assert.ok(shown[3].closed, "a deleted message's notification closes");
  assert.ok(!shown[2].closed, "other notifications stay");
  retract("message20");
  emit(20);
  assert.equal(shown.length, 7, "a retraction that arrives first keeps the late notification from showing");
  let complete!: (response: Response) => void;
  vi.mocked(fetch).mockImplementationOnce(
    () =>
      new Promise<Response>((resolve) => {
        complete = resolve;
      }),
  );
  emit(21, media);
  stop();
  complete(new Response("png"));
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(shown.length, 7, "an original finishing after logout cannot create another notification");
  destination = undefined;
  shown[2].onclick?.();
  assert.equal(destination, undefined, "old-account notifications cannot navigate after logout");
  assert.ok(shown.every((notification) => notification.closed));
  assert.ok(![...storage.values()].some((value) => value.includes("A new sketch")), "storage never contains previews");
});

test("a clicked browser alert opens in place when the page can, and loads its location otherwise", async (t) => {
  const f = setup(t);
  setAppGateway(f.gateway);
  vi.stubGlobal("document", Object.assign(new EventTarget(), { visibilityState: "hidden", hasFocus: () => false }));
  vi.stubGlobal("localStorage", { getItem: () => null, setItem: () => undefined, removeItem: () => undefined });
  vi.stubGlobal("navigator", {});
  const shown: Array<{ onclick?: () => void; close(): void }> = [];
  vi.stubGlobal(
    "Notification",
    class {
      static permission = "granted";
      onclick?: () => void;
      constructor() {
        shown.push(this);
      }
      close() {}
    },
  );
  let loaded: string | undefined;
  Object.assign(window, {
    focus: () => undefined,
    location: { protocol: "https:", host: "caper.test", assign: (url: string) => (loaded = url) },
  });
  const offered: string[] = [];
  const stop = watchBrowserNotifications(
    "account",
    () => undefined,
    undefined,
    (location) => {
      offered.push(location);
      return location.includes("channel=");
    },
  );
  t.onTestFinished(() => {
    stop();
    setAppGateway(undefined);
  });
  f.hello(0);
  const id = f.subscribe(0).id;
  const emit = (seq: number, change: object) =>
    f.sockets[0].frame({
      type: "event",
      id,
      event: {
        type: "notification.created",
        seq: String(seq),
        messageId: `message${seq}`,
        title: "Maya · #design",
        body: "A new sketch",
        createdAt: new Date().toISOString(),
        ...change,
      },
    });
  emit(1, { spaceId: "space0000001", channelId: "chan00000002" });
  emit(2, { conversationId: "dm0000000001" });
  await vi.waitFor(() => assert.equal(shown.length, 2));
  shown[0].onclick?.();
  assert.deepEqual(offered, ["/spaces?space=space0000001&channel=chan00000002"]);
  assert.equal(loaded, undefined, "a conversation shown in place keeps the page (and any call)");
  shown[1].onclick?.();
  assert.equal(loaded, "/spaces?dm=dm0000000001", "what the page can't show in place still loads");
  const voice = {
    kind: "voice.started",
    notificationId: "101",
    messageId: undefined,
    spaceId: "space0000001",
    channelId: "chan00000002",
  };
  emit(3, voice);
  assert.equal(shown.length, 3, "voice starts alert without a message ID");
  shown[2].onclick?.();
  assert.equal(
    offered.at(-1),
    "/spaces?space=space0000001&channel=chan00000002",
    "voice alerts only navigate, without a join or message jump",
  );
  emit(4, { ...voice, notificationId: undefined });
  emit(5, { ...voice, channelId: undefined });
  emit(6, { ...voice, conversationId: "dm0000000001" });
  assert.equal(shown.length, 3, "malformed voice events cannot fall through to other destinations");
});

test("browser alerts download images outside the cross-tab lock and coalesce unread refreshes", async (t) => {
  const f = setup(t);
  setAppGateway(f.gateway);
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval"] });
  vi.stubGlobal("document", Object.assign(new EventTarget(), { visibilityState: "hidden", hasFocus: () => false }));
  const storage = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => storage.get(key) ?? null,
    setItem: (key: string, value: string) => storage.set(key, value),
    removeItem: (key: string) => storage.delete(key),
  });
  // Serializes callbacks like the Web Locks API.
  let tail: Promise<unknown> = Promise.resolve();
  vi.stubGlobal("navigator", {
    locks: {
      request: (_name: string, callback: () => unknown) => {
        const run = tail.then(callback);
        tail = run.catch(() => undefined);
        return run;
      },
    },
  });
  const shown: string[] = [];
  vi.stubGlobal(
    "Notification",
    class {
      static permission = "granted";
      onclick?: () => void;
      onclose?: () => void;
      constructor(_title: string, options: NotificationOptions) {
        shown.push(options.tag ?? "");
      }
      close() {
        this.onclose?.();
      }
    },
  );
  let refreshes = 0;
  const stop = watchBrowserNotifications(
    "account",
    () => undefined,
    () => refreshes++,
  );
  t.onTestFinished(() => {
    stop();
    setAppGateway(undefined);
  });
  f.hello(0);
  const id = f.subscribe(0).id;
  const emit = (seq: number, change: object = {}) =>
    f.sockets[0].frame({
      type: "event",
      id,
      event: {
        type: "notification.created",
        seq: String(seq),
        messageId: `message${seq}`,
        title: "Maya · #design",
        body: "A new sketch",
        spaceId: "space0000001",
        channelId: "chan00000002",
        createdAt: new Date().toISOString(),
        ...change,
      },
    });
  let complete!: (response: Response) => void;
  vi.spyOn(globalThis, "fetch").mockImplementationOnce(
    () =>
      new Promise<Response>((resolve) => {
        complete = resolve;
      }),
  );
  emit(1, {
    attachmentUrl: "https://cdn.test/original/photo1?exp=123&sig=test",
    attachmentContentType: "image/png",
    attachmentSize: 3,
  });
  emit(2);
  emit(3);
  await vi.waitFor(() => assert.deepEqual(shown, ["caper:account:message2", "caper:account:message3"]));
  assert.equal(refreshes, 0);
  vi.advanceTimersByTime(1_000);
  assert.equal(refreshes, 1, "a burst of notifications triggers one unread refresh");
  complete(new Response("too many bytes"));
  await vi.waitFor(() => assert.equal(shown.length, 3));
  assert.equal(shown[2], "caper:account:message1", "the slow download still presents its own alert");
});

test("profiles subscribe with only a kind, survive handoff without a snapshot, and re-subscribe after reconnect", (t) => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const f = setup(t);
  const events: unknown[] = [];
  const profiles = f.gateway.subscribe({ kind: "profiles" }, { event: (event) => events.push(event) });
  t.onTestFinished(() => profiles.unsubscribe());
  f.hello(0);
  const frame = f.subscribe(0);
  assert.deepEqual(Object.keys(frame).sort(), ["id", "kind", "type"]);
  assert.equal(frame.kind, "profiles");
  f.sockets[0].frame({ type: "subscribed", id: frame.id });
  const update = { type: "profile.updated", person: { id: "maya", username: "maya", displayName: "Maya" } };
  f.sockets[0].frame({ type: "event", id: frame.id, event: update });
  assert.deepEqual(events, [update]);

  // A deployment: the replacement is promoted once subscribed, with no event to wait for.
  f.sockets[0].frame({ type: "migrating" });
  f.hello(1);
  f.sockets[1].frame({ type: "subscribed", id: frame.id });
  assert.equal(f.sockets[0].closed, true);

  // A dropped socket re-subscribes on the next one.
  f.sockets[1].fail();
  vi.advanceTimersByTime(5_000);
  f.hello(2);
  assert.equal(f.subscribe(2).kind, "profiles");
});

test("an older gateway refusing profiles leaves the socket and other subscriptions alone and is not retried", async (t) => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const f = setup(t);
  const chatEvents: string[] = [];
  const chat = f.gateway.subscribe(
    { kind: "chat", channelId: "general", after: "1" },
    { event: (event) => chatEvents.push((event as { type: string }).type), cursor: () => "1" },
  );
  const errors: number[] = [];
  const profiles = f.gateway.subscribe(
    { kind: "profiles" },
    { event: () => undefined, error: (e) => errors.push(e.status) },
  );
  t.onTestFinished(() => {
    chat.unsubscribe();
    profiles.unsubscribe();
  });
  f.hello(0);
  const [chatFrame, profilesFrame] = f.sockets[0].sent.filter((frame) => frame.type === "subscribe");
  f.sockets[0].frame({ type: "event", id: chatFrame.id, event: { type: "ready", cursor: "1" } });
  f.sockets[0].frame({ type: "subscribed", id: chatFrame.id });
  f.sockets[0].frame({ type: "error", id: profilesFrame.id, status: 400, error: "invalid subscription" });
  await assert.rejects(profiles.ready, (error: unknown) => (error as { status?: number }).status === 400);
  assert.deepEqual(errors, [400]);
  vi.advanceTimersByTime(10_000);
  assert.equal(f.sockets[0].closed, false);
  assert.equal(f.sockets[0].sent.filter((frame) => frame.kind === "profiles").length, 1, "no retry loop");
  f.sockets[0].frame({ type: "event", id: chatFrame.id, event: { type: "message.created", seq: "2" } });
  assert.deepEqual(chatEvents, ["ready", "message.created"]);
});

test("a replacement socket refusing profiles is still promoted for everything else", (t) => {
  const f = setup(t);
  const chat = f.gateway.subscribe(
    { kind: "chat", channelId: "general", after: "1" },
    { event: () => undefined, cursor: () => "1" },
  );
  const profiles = f.gateway.subscribe({ kind: "profiles" }, { event: () => undefined, error: () => undefined });
  void profiles.ready.catch(() => undefined);
  t.onTestFinished(() => {
    chat.unsubscribe();
    profiles.unsubscribe();
  });
  f.hello(0);
  for (const frame of f.sockets[0].sent.filter((value) => value.type === "subscribe")) {
    if (frame.kind === "chat")
      f.sockets[0].frame({ type: "event", id: frame.id, event: { type: "ready", cursor: "1" } });
    f.sockets[0].frame({ type: "subscribed", id: frame.id });
  }
  f.sockets[0].frame({ type: "migrating" });
  f.hello(1);
  const [chatFrame, profilesFrame] = f.sockets[1].sent.filter((frame) => frame.type === "subscribe");
  f.sockets[1].frame({ type: "error", id: profilesFrame.id, status: 400, error: "invalid subscription" });
  assert.equal(f.sockets[1].closed, false);
  f.sockets[1].frame({ type: "event", id: chatFrame.id, event: { type: "ready", cursor: "1" } });
  f.sockets[1].frame({ type: "subscribed", id: chatFrame.id });
  assert.equal(f.sockets[0].closed, true, "promoted");
  assert.equal(f.sockets[1].closed, false);
});

test("commands route to ready candidate while active is migrating and retry api_draining", async (t) => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const f = setup(t);
  const sub = f.gateway.subscribe({ kind: "media", channelId: "general", token: "tok" }, { event: () => undefined });
  t.onTestFinished(() => sub.unsubscribe());
  f.hello(0);
  const subId = f.subscribe(0).id;
  f.sockets[0].frame({ type: "event", id: subId, event: { type: "snapshot", revision: 1, participants: [] } });
  f.sockets[0].frame({ type: "subscribed", id: subId });
  await sub.ready;

  // Active begins migrating; candidate opens and finishes hello while subscription is still catching up.
  f.sockets[0].frame({ type: "migrating" });
  assert.equal(f.sockets.length, 2);
  f.hello(1);
  assert.equal(f.sockets[0].closed, false, "candidate is not promoted before subscription catches up");

  // A new command must go straight to the ready candidate instead of the draining active socket.
  const pending = f.gateway.command({ method: "media.snapshot", channelId: "general", token: "tok" });
  assert.equal(f.sockets[0].sent.filter((frame) => frame.type === "command").length, 0);
  const first = f.sockets[1].sent.find((frame) => frame.type === "command")!;
  assert.equal(first.method, "media.snapshot");

  // Explicit api_draining retries cleanly on the candidate without dropping the call.
  f.sockets[1].frame({
    type: "result",
    id: first.id,
    status: 503,
    body: { code: "api_draining", error: "API is draining" },
  });
  vi.advanceTimersByTime(250);
  const retries = f.sockets[1].sent.filter((frame) => frame.type === "command");
  assert.equal(retries.length, 2);
  assert.deepEqual(retries[1], first);
  f.sockets[1].frame({ type: "result", id: first.id, status: 200, body: { participants: [] } });
  assert.deepEqual(await pending, { participants: [] });
});

test("unknown future gateway frames are ignored without disconnecting active calls", (t) => {
  const f = setup(t);
  const sub = f.gateway.subscribe({ kind: "media", channelId: "general", token: "tok" }, { event: () => undefined });
  void sub.ready.catch(() => undefined);
  t.onTestFinished(() => sub.unsubscribe());
  f.hello(0);
  f.sockets[0].frame({ type: "future_rollout_notice", detail: 1 });
  assert.equal(f.sockets[0].closed, false);
});
