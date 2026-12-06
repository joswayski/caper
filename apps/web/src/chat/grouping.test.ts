import { describe, expect, it } from "vitest";
import { groupsWithPrevious, isJoin } from "./grouping.ts";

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

describe("join messages", () => {
  it("recognises join announcements by content.event", () => {
    expect(isJoin(join("a", 0))).toBe(true);
    expect(isJoin(text("b", 1))).toBe(false);
  });

  it("never groups a join with the same person's messages around it", () => {
    const joined = { ...join("a", 0), author: { id: "u" } };
    expect(groupsWithPrevious(joined, text("b", 1, "u"))).toBe(false);
    expect(groupsWithPrevious(text("b", 1, "u"), { ...joined, createdAt: at(2) })).toBe(false);
    expect(groupsWithPrevious(joined, { ...join("c", 1), author: { id: "u" } })).toBe(false);
  });
});
