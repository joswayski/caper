import { afterEach, expect, test, vi } from "vitest";
import type { CallPhase, Participant } from "./types.ts";
import { startVoiceRing, voiceSoundFor } from "./voice-sounds.ts";

const person = (id: string): Participant => ({ id, name: id, muted: false, deafened: false, tracks: [] });
const call = (phase: CallPhase, ids: string[] = ["me"], deafened = false, selfId = "me", muted = false) => ({
  phase,
  selfId,
  muted,
  deafened,
  participants: ids.map(person),
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("chimes for your own join and leave, but not a cancelled join or a reconnect", () => {
  expect(voiceSoundFor(call("joining", []), call("connected"))).toBe("join");
  expect(voiceSoundFor(call("connected"), call("leaving"))).toBe("leave");
  expect(voiceSoundFor(call("reconnecting"), call("failed"))).toBe("leave");
  expect(voiceSoundFor(call("joining", []), call("idle", []))).toBeUndefined();
  expect(voiceSoundFor(call("connected"), call("reconnecting"))).toBeUndefined();
  expect(voiceSoundFor(call("reconnecting", ["me"]), call("connected", ["me2"], false, "me2"))).toBeUndefined();
});

test("plays distinct peer cues as others come and go, unless you are deafened", () => {
  expect(voiceSoundFor(call("connected", ["me"]), call("connected", ["me", "ana"]))).toBe("peer-join");
  expect(voiceSoundFor(call("connected", ["me", "ana"]), call("connected", ["me"]))).toBe("peer-leave");
  expect(voiceSoundFor(call("connected", ["me", "ana"]), call("connected", ["me", "ana"]))).toBeUndefined();
  expect(voiceSoundFor(call("connected", ["me"], true), call("connected", ["me", "ana"], true))).toBeUndefined();
});

test("plays subtle toggle cues when muting or deafening in a call", () => {
  expect(
    voiceSoundFor(call("connected", ["me"], false, "me", false), call("connected", ["me"], false, "me", true)),
  ).toBe("mute");
  expect(
    voiceSoundFor(call("connected", ["me"], false, "me", true), call("connected", ["me"], false, "me", false)),
  ).toBe("unmute");
  expect(
    voiceSoundFor(call("connected", ["me"], false, "me", false), call("connected", ["me"], true, "me", true)),
  ).toBe("deafen");
  expect(
    voiceSoundFor(call("connected", ["me"], true, "me", true), call("connected", ["me"], false, "me", false)),
  ).toBe("undeafen");
});

test("repeats ring pulses after initialDelayMs and stops immediately on cleanup", async () => {
  vi.useFakeTimers();
  const created: Array<{ play: ReturnType<typeof vi.fn>; pause: ReturnType<typeof vi.fn>; volume: number }> = [];
  class FakeAudio {
    volume = 1;
    currentTime = 0;
    play = vi.fn().mockResolvedValue(undefined);
    pause = vi.fn();
    constructor() {
      created.push(this);
    }
  }
  vi.stubGlobal("Audio", FakeAudio);

  const stop = startVoiceRing({ volume: 75, initialDelayMs: 1_000, intervalMs: 3_200 });
  expect(created).toHaveLength(0);

  await vi.advanceTimersByTimeAsync(1_000);
  expect(created).toHaveLength(1);
  expect(created[0].volume).toBeCloseTo(0.75);
  expect(created[0].play).toHaveBeenCalledTimes(1);

  await vi.advanceTimersByTimeAsync(3_200);
  expect(created).toHaveLength(2);
  expect(created[0].pause).toHaveBeenCalledTimes(1);
  expect(created[1].play).toHaveBeenCalledTimes(1);

  stop();
  expect(created[1].pause).toHaveBeenCalledTimes(1);
  await vi.advanceTimersByTimeAsync(10_000);
  expect(created).toHaveLength(2);
});
