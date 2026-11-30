import { describe, expect, it } from "vitest";
import { callDuration, callLine, isChatCallEvent, laterCall } from "./calls.ts";

const at = (minutes: number, seconds = 0) => new Date(Date.UTC(2026, 10, 30, 21, minutes, seconds)).toISOString();
const record = { author: { id: "maya", name: "Maya", isGuest: false }, createdAt: at(0) };
const sentence = (call: Parameters<typeof callLine>[1], viewer?: string) => {
  const line = callLine(record, call, viewer);
  return `${line.tone}: ${line.before}Maya${line.after}`;
};

describe("call records", () => {
  it("formats durations at each boundary", () => {
    expect(callDuration(at(0), at(0, 59))).toBe("a few seconds");
    expect(callDuration(at(0), at(1))).toBe("1 minute");
    expect(callDuration(at(0), at(59, 59))).toBe("59 minutes");
    expect(callDuration(at(0), at(60))).toBe("1 hour");
    expect(callDuration(at(0), at(65, 30))).toBe("1 hour 5 minutes");
    expect(callDuration(at(0), at(121))).toBe("2 hours 1 minute");
    // A clock that ran backwards never shows a negative call.
    expect(callDuration(at(5), at(0))).toBe("a few seconds");
  });

  it("reads differently to the caller and to whoever missed it", () => {
    expect(sentence({ endedAt: null, answered: false }, "maya")).toBe("live: Maya started a call.");
    expect(sentence({ endedAt: at(20), answered: true }, "sam")).toBe(
      "ended: Maya started a call that lasted 20 minutes.",
    );
    expect(sentence({ endedAt: at(1), answered: false }, "maya")).toBe("ended: Maya started a call. No answer.");
    expect(sentence({ endedAt: at(1), answered: false }, "sam")).toBe("missed: You missed a call from Maya.");
  });

  it("never reopens an ended call", () => {
    const open = { endedAt: null, answered: false };
    const ended = { endedAt: at(3), answered: true };
    expect(laterCall(ended, open)).toBe(ended);
    expect(laterCall(open, ended)).toBe(ended);
    expect(laterCall(undefined, open)).toBe(open);
  });

  it("validates the event", () => {
    const event = {
      type: "message.call",
      schemaVersion: 1,
      channelId: "c",
      seq: "4",
      messageId: "m",
      call: { endedAt: at(2), answered: false },
    };
    expect(isChatCallEvent(event)).toBe(true);
    expect(isChatCallEvent({ ...event, seq: "04" })).toBe(false);
    expect(isChatCallEvent({ ...event, call: { endedAt: "soon", answered: false } })).toBe(false);
  });
});
