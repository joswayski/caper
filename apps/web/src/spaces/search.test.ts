import { describe, expect, it } from "vitest";
import { buildSearchUrl, countActiveFilters, EMPTY_SEARCH_FILTERS } from "./search";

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
});
