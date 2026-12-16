import { describe, expect, it } from "vitest";
import {
  applySearchSuggestion,
  buildSearchUrl,
  countActiveFilters,
  describeHistoryFilters,
  EMPTY_SEARCH_FILTERS,
  formatMatchTimestamp,
  getSearchSuggestions,
} from "./search";

const MEMBERS = [
  { id: "u1", username: "joswayski", displayName: "Jose Valerio" },
  { id: "u2", username: "drbackwood", displayName: "Dr. Backwood" },
];

const CHANNELS = [
  { id: "c1", name: "announcements" },
  { id: "c2", name: "general" },
  { id: "c3", name: "no-joe-will-go" },
];

describe("search helpers", () => {
  it("builds space-scoped URLs with filters and sort", () => {
    const url = buildSearchUrl({
      q: "red car",
      scope: "space",
      spaceId: "sp_123",
      sort: "relevant",
      limit: 25,
      offset: 25,
      filters: {
        from: ["joswayski"],
        inChannels: ["general"],
        mentions: ["alice"],
        has: ["image", "voice"],
        authorType: "user",
        pinned: "true",
        after: "2026-11-01",
        before: "2026-12-15",
      },
    });
    const parsed = new URL(url, "https://caper.chat");
    expect(parsed.pathname).toBe("/api/search");
    expect(parsed.searchParams.get("q")).toBe("red car");
    expect(parsed.searchParams.get("scope")).toBe("space");
    expect(parsed.searchParams.get("spaceId")).toBe("sp_123");
    expect(parsed.searchParams.get("from")).toBe("joswayski");
    expect(parsed.searchParams.get("in")).toBe("general");
    expect(parsed.searchParams.get("mentions")).toBe("alice");
    expect(parsed.searchParams.get("has")).toBe("image,voice");
    expect(parsed.searchParams.get("authorType")).toBe("user");
    expect(parsed.searchParams.get("pinned")).toBe("true");
    expect(parsed.searchParams.get("after")).toBe("2026-11-01");
    expect(parsed.searchParams.get("before")).toBe("2026-12-15");
    expect(parsed.searchParams.get("offset")).toBe("25");
  });

  it("counts active filters accurately", () => {
    expect(countActiveFilters(EMPTY_SEARCH_FILTERS)).toBe(0);
    expect(
      countActiveFilters({
        ...EMPTY_SEARCH_FILTERS,
        from: ["joswayski", "alice"],
        has: ["image"],
        pinned: "true",
        after: "2026-12-01",
      }),
    ).toBe(5);
  });

  it("suggests members inline for from: and @ shorthands", () => {
    const group = getSearchSuggestions({
      query: "truth from:jos",
      cursor: "truth from:jos".length,
      members: MEMBERS,
      channels: CHANNELS,
    });
    expect(group?.heading).toBe("From user");
    expect(group?.items.map((i) => i.insertText)).toEqual(["from:@joswayski "]);

    const applied = applySearchSuggestion("truth from:jos", group!, group!.items[0]!);
    expect(applied.nextQuery).toBe("truth from:@joswayski ");
  });

  it("pins the current channel first when typing in:", () => {
    const group = getSearchSuggestions({
      query: "in:",
      cursor: 3,
      members: MEMBERS,
      channels: CHANNELS,
      currentChannelName: "general",
    });
    expect(group?.items[0]?.label).toBe("#general");
    expect(group?.items[0]?.detail).toBe("Current channel");
    expect(group?.items[0]?.insertText).toBe("in:#general ");
  });

  it("suggests has: options and does not trigger on plain prose", () => {
    const plain = getSearchSuggestions({
      query: "check in with me",
      cursor: 8,
      members: MEMBERS,
      channels: CHANNELS,
    });
    expect(plain).toBeNull();

    const hasGroup = getSearchSuggestions({
      query: "has:vo",
      cursor: 6,
      members: MEMBERS,
      channels: CHANNELS,
    });
    expect(hasGroup?.items.map((i) => i.insertText)).toEqual(["has:voice "]);
  });

  it("describes saved history filters as readable tokens", () => {
    expect(
      describeHistoryFilters({
        from: ["joswayski"],
        inChannels: ["general"],
        has: ["image"],
        pinned: "true",
      }),
    ).toEqual(["from:@joswayski", "in:#general", "has:image", "is:pinned"]);
  });

  it("formats matched video timestamps cleanly", () => {
    expect(formatMatchTimestamp(null)).toBeNull();
    expect(formatMatchTimestamp(0)).toBe("0:00");
    expect(formatMatchTimestamp(24)).toBe("0:24");
    expect(formatMatchTimestamp(135)).toBe("2:15");
    expect(formatMatchTimestamp(3665)).toBe("1:01:05");
  });

  it("includes global bias params, has:emoji, and DM suggestions for in:", () => {
    const url = buildSearchUrl({
      q: "screaming",
      scope: "all",
      preferSpaceId: "sp_1",
      preferChannelId: "ch_2",
      filters: { has: ["emoji"], inChannels: ["dms", "@alice"] },
    });
    const parsed = new URL(url, "https://caper.chat");
    expect(parsed.searchParams.get("scope")).toBe("all");
    expect(parsed.searchParams.get("preferSpaceId")).toBe("sp_1");
    expect(parsed.searchParams.get("preferChannelId")).toBe("ch_2");
    expect(parsed.searchParams.get("has")).toBe("emoji");
    expect(parsed.searchParams.get("in")).toBe("dms,@alice");

    const dmGroup = getSearchSuggestions({
      query: "in:",
      cursor: 3,
      members: MEMBERS,
      channels: CHANNELS,
      directs: [
        { id: "dm1", label: "Alice Smith", username: "alice", isGroup: false },
        { id: "dm2", label: "Weekend crew", isGroup: true },
      ],
      currentChannelName: "general",
    });
    expect(dmGroup?.heading).toBe("In channel or DM");
    expect(dmGroup?.items.some((i) => i.insertText === "in:dms ")).toBe(true);
    expect(dmGroup?.items.some((i) => i.insertText === "in:@alice ")).toBe(true);
    expect(dmGroup?.items.some((i) => i.insertText === 'in:"Weekend crew" ')).toBe(true);

    const dmOnly = getSearchSuggestions({
      query: "in:@ali",
      cursor: 7,
      members: MEMBERS,
      channels: CHANNELS,
      directs: [{ id: "dm1", label: "Alice Smith", username: "alice", isGroup: false }],
    });
    expect(dmOnly?.items.map((i) => i.insertText)).toEqual(["in:@alice "]);

    expect(describeHistoryFilters({ inChannels: ["dms", "@alice", "general"], has: ["emoji"] })).toEqual([
      "in:dms",
      "in:@alice",
      "in:#general",
      "has:emoji",
    ]);
  });
});
