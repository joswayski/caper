import { describe, expect, it } from "vitest";
import { typingIndicator } from "./typing.ts";
import type { ChatAuthor } from "./types.ts";

const person = (name: string, typingStatus?: ChatAuthor["typingStatus"]): ChatAuthor => ({
  id: name,
  name,
  isGuest: false,
  typingStatus,
});

describe("typingIndicator", () => {
  it("shows one person's own status", () => {
    expect(typingIndicator([person("Rose", { emojis: ["🦆", "💯", "🦆"], verb: "yapping" })])).toEqual({
      label: "Rose is yapping…",
      emojis: ["🦆", "💯", "🦆"],
    });
    expect(typingIndicator([person("Cap", { emojis: ["😡"], verb: null })])).toEqual({
      label: "Cap is typing…",
      emojis: ["😡"],
    });
    expect(typingIndicator([person("Loky")])).toEqual({ label: "Loky is typing…", emojis: [] });
  });

  it("keeps the plain wording for groups", () => {
    const rose = person("Rose", { emojis: ["🦆"], verb: "yapping" });
    expect(typingIndicator([rose, person("Cap")])).toEqual({ label: "Rose and Cap are typing…", emojis: [] });
    expect(typingIndicator([rose, person("Cap"), person("Loky")]).label).toBe("Several people are typing…");
    expect(typingIndicator([])).toEqual({ label: "", emojis: [] });
  });
});
