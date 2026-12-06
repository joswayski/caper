import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { loadAudioWorkletModule } from "../media/audio-context.ts";
import { callAudio, provideCallAudio, type CallAudio } from "../media/call-audio.ts";
import { getAccount, getRememberedAccount, subscribeAccount, type Account } from "../account/client.ts";
import { ChatTimeline } from "../chat/timeline.ts";
import type { ChatMessage } from "../chat/types.ts";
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
