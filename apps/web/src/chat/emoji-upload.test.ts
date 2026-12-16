import { readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";
import { emojiFit, emojiFitsUnchanged } from "./emoji-upload.ts";
import {
  creatableEmojiSpaces,
  customOf,
  normalizedEmojiName,
  reactionLabel,
  suggestedEmojiName,
  typedEmojiName,
  usableEmojiSpaces,
  validEmojiName,
  type EmojiSpace,
} from "./custom-emoji.ts";

describe("custom emoji preparation", () => {
  test("stills fit whole inside a centred square, never enlarged", () => {
    expect(emojiFit(400, 100)).toEqual({ side: 128, x: 0, y: 48, width: 128, height: 32 });
    expect(emojiFit(50, 200)).toEqual({ side: 128, x: 48, y: 0, width: 32, height: 128 });
    expect(emojiFit(40, 30)).toEqual({ side: 40, x: 0, y: 5, width: 40, height: 30 });
  });

  test("animations upload unchanged only within 256 KB and 256 px", () => {
    expect(emojiFitsUnchanged(256 * 1024, { width: 256, height: 256 })).toBe(true);
    expect(emojiFitsUnchanged(256 * 1024 + 1, { width: 64, height: 64 })).toBe(false);
    expect(emojiFitsUnchanged(1000, { width: 257, height: 64 })).toBe(false);
  });

  test("names are suggested from the file and checked like the API", () => {
    expect(suggestedEmojiName("Party Parrot!.gif")).toBe("party_parrot");
    expect(suggestedEmojiName("__ok__.png")).toBe("ok");
    const cases = JSON.parse(
      readFileSync(new URL("../../../../shared/names/emoji-cases.json", import.meta.url), "utf8"),
    ) as Record<"typed" | "normalized", { input: string; output: string }[]>;
    for (const { input, output } of cases.typed) expect(typedEmojiName(input), input).toBe(output);
    for (const { input, output } of cases.normalized) expect(normalizedEmojiName(input), input).toBe(output);
    expect(validEmojiName("ok")).toBe(true);
    for (const name of ["a", "dash-ed", "has space", "x".repeat(33)]) expect(validEmojiName(name)).toBe(false);
  });

  test("reactions name a custom emoji as :name:, and standard ones keep their glyph", () => {
    const custom = { id: "abcdefghijkl", name: "parrot", emojiAsset: "a".repeat(20) };
    expect(reactionLabel("👍")).toBe("👍");
    expect(reactionLabel("custom:abcdefghijkl", custom)).toBe(":parrot:");
    expect(customOf({ emoji: "custom:abcdefghijkl", custom })).toEqual(custom);
    expect(customOf({ emoji: "👍", custom })).toBeUndefined();
  });

  test("picker filtering keeps unshared space emoji inside their own space", () => {
    const emoji = { id: "abcdefghijkl", name: "parrot", emojiAsset: "a".repeat(20) };
    const catalog: EmojiSpace[] = [
      { id: "home", name: "Home", canCreate: true, emojiSharing: false, emojis: [emoji] },
      { id: "shared", name: "Shared", canCreate: true, emojiSharing: true, emojis: [emoji] },
      { id: "empty", name: "Empty", canCreate: true, emojiSharing: true, emojis: [] },
    ];
    expect(usableEmojiSpaces(catalog, "home").map((s) => s.id)).toEqual(["home", "shared"]);
    expect(usableEmojiSpaces(catalog, "other").map((s) => s.id)).toEqual(["shared"]);
    expect(usableEmojiSpaces(catalog, undefined).map((s) => s.id)).toEqual(["shared"]);
    expect(creatableEmojiSpaces(catalog, "home").map((s) => s.id)).toEqual(["home", "shared", "empty"]);
    expect(creatableEmojiSpaces(catalog, undefined).map((s) => s.id)).toEqual(["shared", "empty"]);
  });
});
