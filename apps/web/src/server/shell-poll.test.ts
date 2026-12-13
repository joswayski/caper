import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { feedSession, setAccountFeedLive, shellPoll } from "../account/shell-poll.ts";

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  setAccountFeedLive(false);
  vi.useRealTimers();
});

test("the shell poll runs every 15 seconds without the live feed and every minute with it", () => {
  const run = vi.fn();
  const stop = shellPoll(run);
  vi.advanceTimersByTime(45_000);
  expect(run).toHaveBeenCalledTimes(3);

  setAccountFeedLive(true);
  vi.advanceTimersByTime(59_000);
  expect(run).toHaveBeenCalledTimes(3);
  vi.advanceTimersByTime(1_000);
  expect(run).toHaveBeenCalledTimes(4);
  vi.advanceTimersByTime(120_000);
  expect(run).toHaveBeenCalledTimes(6);

  // Losing the feed makes the poll the only source again, at its next tick.
  setAccountFeedLive(false);
  vi.advanceTimersByTime(15_000);
  expect(run).toHaveBeenCalledTimes(7);

  stop();
  vi.advanceTimersByTime(60_000);
  expect(run).toHaveBeenCalledTimes(7);
});

test("the feed session is unset while the feed is down and new after every reconnect", () => {
  expect(feedSession()).toBeUndefined();
  setAccountFeedLive(true);
  const first = feedSession();
  expect(first).toBeDefined();
  // A repeated status report is the same connection: nothing was missed.
  setAccountFeedLive(true);
  expect(feedSession()).toBe(first);
  setAccountFeedLive(false);
  expect(feedSession()).toBeUndefined();
  setAccountFeedLive(true);
  expect(feedSession()).not.toBe(first);
});
