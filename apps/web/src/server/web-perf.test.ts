import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { loadAudioWorkletModule } from "../media/audio-context.ts";
import { callAudio, provideCallAudio, type CallAudio } from "../media/call-audio.ts";
import { getAccount, getRememberedAccount, subscribeAccount, type Account } from "../account/client.ts";
import { getProfiles, receiveProfile, resetProfilesForTests } from "../account/profiles.ts";
import { parseMessageBlocks } from "../chat/code.ts";
import { countCodePoints } from "../chat/Composer.tsx";
import { formattedMessage, formattedRuns } from "../chat/formatting.ts";
import { linkSegments } from "../chat/links.ts";
import { draftMentionSegments, mentionSegments } from "../chat/mentions.ts";
import { ChatTimeline } from "../chat/timeline.ts";
import { attachmentsOf, type ChatMessage } from "../chat/types.ts";
import { coloredRoles, memberColor, memberColorFromSorted } from "../spaces/permissions.ts";

function fakeContext(addModule: (url: string) => Promise<void>): AudioContext {
  return { audioWorklet: { addModule } } as unknown as AudioContext;
}

test("loadAudioWorkletModule deduplicates in-flight and resolved loads per AudioContext and evicts rejections", async () => {
  const calls: string[] = [];
  let release!: () => void;
  let shouldFail = false;
  const ctxA = fakeContext((url) => {
    calls.push(`A:${url}`);
    if (shouldFail) return Promise.reject(new Error("boom"));
    return new Promise<void>((resolve) => {
      release = resolve;
    });
  });
  const ctxB = fakeContext((url) => {
    calls.push(`B:${url}`);
    return Promise.resolve();
  });

  // Concurrent calls for the same (context, url) share one addModule promise.
  const first = loadAudioWorkletModule(ctxA, "/audio/worklet.js");
  const second = loadAudioWorkletModule(ctxA, "/audio/worklet.js");
  assert.equal(first, second);
  assert.deepEqual(calls, ["A:/audio/worklet.js"]);
  release();
  await first;

  // Subsequent load on the same context reuses the resolved cache.
  await loadAudioWorkletModule(ctxA, "/audio/worklet.js");
  assert.deepEqual(calls, ["A:/audio/worklet.js"]);

  // A different AudioContext loads independently.
  await loadAudioWorkletModule(ctxB, "/audio/worklet.js");
  assert.deepEqual(calls, ["A:/audio/worklet.js", "B:/audio/worklet.js"]);

  // Rejected loads are evicted so a retry can succeed.
  shouldFail = true;
  await assert.rejects(loadAudioWorkletModule(ctxA, "/audio/retry.js"), /boom/);
  shouldFail = false;
  const retry = loadAudioWorkletModule(ctxA, "/audio/retry.js");
  release();
  await retry;
  assert.deepEqual(calls, ["A:/audio/worklet.js", "B:/audio/worklet.js", "A:/audio/retry.js", "A:/audio/retry.js"]);
});

test("provideCallAudio disposer clears only when still active", () => {
  const first = { noiseSuppression: "off" } as CallAudio;
  const second = { noiseSuppression: "browser" } as CallAudio;
  const releaseFirst = provideCallAudio(() => first);
  assert.equal(callAudio(), first);
  const releaseSecond = provideCallAudio(() => second);
  assert.equal(callAudio(), second);
  // Releasing an already-replaced provider must not clear the newer one.
  releaseFirst();
  assert.equal(callAudio(), second);
  // Releasing the active provider restores the standalone fallback.
  releaseSecond();
  assert.notEqual(callAudio(), second);
});

test("rememberAccount keeps referential stability and skips listeners when account is unchanged", async (t) => {
  const payload: Account = {
    id: "acc-stable-1",
    username: "alex",
    displayName: "Alex",
    quickReactions: ["👍", "❤️", "😂"],
  };
  let responsePayload: Account = { ...payload };
  const fetchSpy = vi.spyOn(globalThis, "fetch").mockImplementation(async () => Response.json(responsePayload));
  t.onTestFinished(() => fetchSpy.mockRestore());

  const first = await getAccount();
  assert.ok(first);
  assert.equal(getRememberedAccount(), first);

  let notifications = 0;
  const unsubscribe = subscribeAccount(() => {
    notifications++;
  });
  t.onTestFinished(unsubscribe);

  // Returning an equal fresh JSON object preserves the cached reference and notifies nobody.
  responsePayload = { ...payload, quickReactions: ["👍", "❤️", "😂"] };
  const second = await getAccount();
  assert.equal(second, first);
  assert.equal(getRememberedAccount(), first);
  assert.equal(notifications, 0);

  // Changing a field updates the reference and notifies listeners once.
  responsePayload = { ...payload, displayName: "Alex Updated" };
  const third = await getAccount();
  assert.notEqual(third, first);
  assert.equal(third?.displayName, "Alex Updated");
  assert.equal(notifications, 1);
});

function makeMessage(id: string, seq: string, overrides: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id,
    channelId: "chan-1",
    seq,
    createdAt: "2026-12-01T00:00:00Z",
    clientMessageId: `c-${id}`,
    author: { id: "u-1", name: "Alex", isGuest: false },
    content: { version: 1, type: "text", text: `hello ${id}` },
    ...overrides,
  };
}

test("ChatTimeline caches pinnedMessages and preserves sortedMessages on unloaded thread summaries", () => {
  const timeline = new ChatTimeline();
  const m1 = makeMessage("m1", "1", {
    pin: { createdAt: "2026-12-01T00:01:00Z", author: { id: "u-1", name: "Alex", isGuest: false } },
    pinSeq: "10",
  });
  const m2 = makeMessage("m2", "2");
  timeline.reset([m1, m2], "2", [m1]);

  const firstPins = timeline.pinnedMessages;
  const secondPins = timeline.pinnedMessages;
  assert.equal(firstPins, secondPins, "repeated pinnedMessages reads return the same cached array");
  assert.equal(firstPins.length, 1);
  assert.equal(firstPins[0].id, "m1");

  // Unloaded thread summary should not invalidate sortedMessages when the root is not in the timeline.
  const reply = makeMessage("reply-unloaded", "3", { threadRootId: "root-not-loaded" });
  timeline.prepend([reply]);
  const afterReply = timeline.messages;
  assert.equal(timeline.pinnedMessages, firstPins, "non-pin updates do not invalidate pinnedMessages cache");
  // Merging a thread summary for an unloaded root via a reply that's already loaded only updates the reply if changed.
  timeline.prepend([
    {
      ...reply,
      thread: { replyCount: 1, participants: [], seq: "3" },
    },
  ]);
  assert.notEqual(timeline.messages, afterReply);
  assert.equal(timeline.pinnedMessages, firstPins);

  // Reaction on pinned message invalidates pinnedMessages cache.
  timeline.mergeReactions({
    type: "message.reactions",
    schemaVersion: 1,
    channelId: "chan-1",
    messageId: "m1",
    seq: "20",
    reactions: [{ emoji: "👍", authorIds: ["u-1"] }],
  });
  const updatedPins = timeline.pinnedMessages;
  assert.notEqual(updatedPins, firstPins);
  assert.equal(updatedPins[0].reactions?.[0].emoji, "👍");

  // Unpinning invalidates pinnedMessages cache.
  timeline.mergePin({
    type: "message.pin",
    schemaVersion: 1,
    channelId: "chan-1",
    seq: "21",
    message: { ...m1, pin: null, pinSeq: "21" },
  });
  assert.equal(timeline.pinnedMessages.length, 0);
});

test("coloredRoles and memberColorFromSorted match memberColor", () => {
  const roles = [
    { id: "everyone", color: 0xff0000, position: 100, everyone: true },
    { id: "low", color: 0x00ff00, position: 1, everyone: false },
    { id: "nocolor", color: null, position: 10, everyone: false },
    { id: "high", color: 0x0000ff, position: 5, everyone: false },
  ];
  const sorted = coloredRoles(roles);
  assert.deepEqual(sorted, [
    { id: "high", color: "#0000ff", position: 5 },
    { id: "low", color: "#00ff00", position: 1 },
  ]);
  assert.equal(memberColorFromSorted(["low", "high"], sorted), "#0000ff");
  assert.equal(memberColor(["low", "high"], roles), "#0000ff");
  assert.equal(memberColorFromSorted(["everyone", "nocolor"], sorted), undefined);
  assert.equal(memberColor(["everyone", "nocolor"], roles), undefined);
});

test("hot-path message parsers fast-path plain text with exact parity", () => {
  // formatting.ts
  assert.deepEqual(formattedRuns(""), []);
  assert.deepEqual(formattedMessage(""), { runs: [], styles: [], sourceIndices: [] });
  const plain = "Hello world 12345!\nSecond line without markdown.";
  const plainRuns = formattedRuns(plain);
  assert.equal(plainRuns.length, 1);
  assert.equal(plainRuns[0].text, plain);
  assert.equal(plainRuns[0].bold, false);
  const plainMsg = formattedMessage(plain);
  assert.deepEqual(plainMsg.runs, plainRuns);
  assert.equal(plainMsg.styles.length, plain.length);
  assert.equal(plainMsg.sourceIndices[plain.length - 1], plain.length - 1);

  // code.ts
  assert.deepEqual(parseMessageBlocks(""), []);
  assert.deepEqual(parseMessageBlocks(plain), [{ kind: "prose", text: plain, start: 0, end: plain.length }]);

  // links.ts (including case-insensitive scheme)
  assert.deepEqual(linkSegments(""), []);
  assert.deepEqual(linkSegments(plain), [{ text: plain }]);
  assert.deepEqual(linkSegments("Visit HTTPS://Example.com/ok now"), [
    { text: "Visit " },
    { text: "HTTPS://Example.com/ok", href: "https://Example.com/ok" },
    { text: " now" },
  ]);

  // mentions.ts
  assert.deepEqual(draftMentionSegments(""), []);
  assert.deepEqual(draftMentionSegments(plain, [{ id: "u1", username: "alex", displayName: "Alex" }], true), [
    { text: plain, mention: false },
  ]);
  assert.deepEqual(mentionSegments(plain, [{ type: "user", id: "u1", username: "alex" }]), [
    { text: plain, mention: false },
  ]);

  // Composer code-point counter matches Array.from().length across ASCII and surrogate pairs
  for (const sample of ["", "hello", "🙂👍🏽 family 👨‍👩‍👧‍👦", "a".repeat(3700) + "🔥".repeat(20)]) {
    assert.equal(countCodePoints(sample), Array.from(sample).length);
  }
});

test("ChatTimeline maintains sortedMessages incrementally for tail appends and in-place updates", () => {
  const timeline = new ChatTimeline();
  const initial = Array.from({ length: 10 }, (_, i) => makeMessage(`m${i + 1}`, String(i + 1)));
  timeline.reset(initial, "10");
  const snap0 = timeline.messages;
  assert.deepEqual(
    snap0.map((m) => m.id),
    initial.map((m) => m.id),
  );

  // Tail append preserves order and yields a fresh array reference without mutating the prior snapshot.
  const m11 = makeMessage("m11", "11");
  assert.equal(timeline.applyEvent(m11), "applied");
  const snap1 = timeline.messages;
  assert.notEqual(snap1, snap0);
  assert.equal(snap0.length, 10, "previous snapshot must stay immutable");
  assert.equal(snap1.length, 11);
  assert.equal(snap1[10].id, "m11");

  // In-place single-message update (reaction) updates only that slot and returns a new array reference.
  timeline.mergeReactions({
    type: "message.reactions",
    schemaVersion: 1,
    channelId: "chan-1",
    messageId: "m5",
    seq: "12",
    reactions: [{ emoji: "🔥", authorIds: ["u-2"] }],
  });
  const snap2 = timeline.messages;
  assert.notEqual(snap2, snap1);
  assert.equal(snap1[4].reactions, undefined, "prior snapshot stays untouched");
  assert.equal(snap2[4].reactions?.[0].emoji, "🔥");
  assert.deepEqual(
    snap2.map((m) => m.id),
    [...initial.map((m) => m.id), "m11"],
  );

  // Out-of-order prepend still sorts cleanly.
  const m0 = makeMessage("m0", "0");
  timeline.prepend([m0]);
  const snap3 = timeline.messages;
  assert.equal(snap3[0].id, "m0");
  assert.equal(snap3.length, 12);
});

test("profiles store caps cached entries with LRU eviction at 2,000 entries", (t) => {
  resetProfilesForTests();
  t.onTestFinished(resetProfilesForTests);
  for (let i = 0; i < 2_050; i++) {
    receiveProfile({ id: `u-${i}`, username: `user_${i}`, displayName: `User ${i}` });
  }
  const map = getProfiles();
  assert.equal(map.size, 2_000);
  assert.equal(map.has("u-0"), false, "oldest entries are evicted");
  assert.equal(map.has("u-49"), false);
  assert.equal(map.has("u-50"), true);
  assert.equal(map.has("u-2049"), true);

  // Refreshing an older entry moves it to most-recently-used so it survives further inserts.
  receiveProfile({ id: "u-50", username: "user_50", displayName: "User 50 Updated" });
  receiveProfile({ id: "u-2050", username: "user_2050", displayName: "User 2050" });
  assert.equal(getProfiles().has("u-50"), true);
  assert.equal(getProfiles().has("u-51"), false);
});

test("attachmentsOf caches validated attachments per raw array reference", () => {
  const raw = [
    { id: "a1", name: "photo.png", contentType: "image/png", size: 123, kind: "image" as const },
    { id: "bad", name: 42 as unknown as string },
  ];
  const msg = { content: { version: 1 as const, type: "text" as const, text: "", attachments: raw as never } };
  const first = attachmentsOf(msg);
  const second = attachmentsOf(msg);
  assert.equal(first, second, "repeated calls reuse the cached validated array");
  assert.deepEqual(
    first.map((a) => a.id),
    ["a1"],
  );
  const emptyA = attachmentsOf({ content: { version: 1, type: "text", text: "" } });
  const emptyB = attachmentsOf({ content: { version: 1, type: "text", text: "" } });
  assert.equal(emptyA, emptyB);
});

test("editDraft debounces localStorage writes while keeping reads immediate and flushing on clear or flush", async () => {
  vi.useFakeTimers();
  try {
    const items = new Map<string, string>();
    const setItem = vi.fn((key: string, value: string) => void items.set(key, value));
    const removeItem = vi.fn((key: string) => void items.delete(key));
    vi.stubGlobal("localStorage", {
      getItem: (key: string) => items.get(key) ?? null,
      setItem,
      removeItem,
    });
    vi.resetModules();
    const drafts = await import("../chat/drafts.ts");

    drafts.editDraft("acct:chan1", "h");
    drafts.editDraft("acct:chan1", "he");
    drafts.editDraft("acct:chan1", "hel");
    drafts.editDraft("acct:chan1", "hello");
    assert.equal(drafts.readDraft("acct:chan1"), "hello", "in-memory read sees edits immediately");
    assert.equal(setItem.mock.calls.length, 0, "rapid keystrokes defer localStorage writes");

    await vi.advanceTimersByTimeAsync(250);
    assert.equal(setItem.mock.calls.length, 1, "debounced writes coalesce into a single setItem");
    assert.equal(items.get("caper:draft:acct:chan1"), "hello");

    // Flushing immediately persists pending edits without waiting for the timer.
    drafts.editDraft("acct:chan1", "hello world");
    assert.equal(setItem.mock.calls.length, 1);
    drafts.flushDraftStorage();
    assert.equal(setItem.mock.calls.length, 2);
    assert.equal(items.get("caper:draft:acct:chan1"), "hello world");

    // Clearing a draft writes through immediately.
    drafts.editDraft("acct:chan1", "");
    assert.equal(drafts.readDraft("acct:chan1"), "");
    assert.equal(items.has("caper:draft:acct:chan1"), false);
  } finally {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  }
});
