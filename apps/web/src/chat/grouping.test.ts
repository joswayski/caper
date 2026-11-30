import { describe, expect, it } from "vitest";
import { groupsWithPrevious, joinRuns } from "./grouping.ts";

const at = (minutes: number) => new Date(Date.UTC(2026, 10, 30, 15, 0) + minutes * 60_000).toISOString();
const join = (id: string, minutes: number) => ({
  clientMessageId: id,
  createdAt: at(minutes),
  author: { id: `u-${id}` },
  content: { event: "joined" },
});
const text = (id: string, minutes: number, author = `u-${id}`) => ({
  clientMessageId: id,
  createdAt: at(minutes),
  author: { id: author },
  content: {},
});

describe("joinRuns", () => {
  it("collapses joins up to ten minutes apart and starts over after a longer gap or another message", () => {
    const runs = joinRuns([join("a", 0), join("b", 10), join("c", 20), join("d", 31), text("x", 32), join("e", 33)]);
    expect(runs.get("a")).toBe(runs.get("c"));
    expect(runs.get("c")!.people.map((item) => item.clientMessageId)).toEqual(["a", "b", "c"]);
    expect(runs.get("d")!.first).toBe("d");
    expect(runs.get("x")).toBeUndefined();
    expect(runs.get("e")!.people.map((item) => item.clientMessageId)).toEqual(["e"]);
  });

  it("never groups a join with the same person's messages around it", () => {
    const joined = { ...join("a", 0), author: { id: "u" } };
    expect(groupsWithPrevious(joined, text("b", 1, "u"))).toBe(false);
    expect(groupsWithPrevious(text("b", 1, "u"), { ...joined, createdAt: at(2) })).toBe(false);
  });
});
