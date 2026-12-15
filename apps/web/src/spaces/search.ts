import type { ChatMessage } from "../chat/types.ts";

export type SearchScope = "space" | "direct" | "all";
export type SearchSort = "relevant" | "newest" | "oldest";

export type SearchHasFilter =
  | "image"
  | "video"
  | "audio"
  | "voice"
  | "file"
  | "gif"
  | "link"
  | "embed"
  | "reaction"
  | "pin";

export type SearchAuthorType = "user" | "guest" | "bot";

export interface SearchFilters {
  from: string[];
  inChannels: string[];
  mentions: string[];
  has: SearchHasFilter[];
  authorType: SearchAuthorType | "";
  pinned: "" | "true" | "false";
  after: string;
  before: string;
}

export const EMPTY_SEARCH_FILTERS: SearchFilters = {
  from: [],
  inChannels: [],
  mentions: [],
  has: [],
  authorType: "",
  pinned: "",
  after: "",
  before: "",
};

export interface SearchRequest {
  q: string;
  scope: SearchScope;
  spaceId?: string;
  filters?: Partial<SearchFilters>;
  sort?: SearchSort;
  limit?: number;
  offset?: number;
}

export interface SearchHit {
  message: ChatMessage;
  spaceId: string | null;
  spaceName: string | null;
  channelId: string;
  channelName: string;
  channelKind: "space" | "dm" | "group_dm";
  matchKind: "message" | "image" | "video" | "transcript" | "document" | "embed_image" | string;
  matchSource: "keyword" | "semantic" | "hybrid" | "filter" | string;
  matchedAssetId: string | null;
  snippet: string | null;
  score: number;
}

export interface SearchResponse {
  results: SearchHit[];
  hasMore: boolean;
  nextOffset: number | null;
  engine: "turbopuffer" | "postgres_fallback" | string;
  sort: SearchSort;
}

export function countActiveFilters(filters: SearchFilters): number {
  let count = 0;
  count += filters.from.length;
  count += filters.inChannels.length;
  count += filters.mentions.length;
  count += filters.has.length;
  if (filters.authorType) count += 1;
  if (filters.pinned) count += 1;
  if (filters.after) count += 1;
  if (filters.before) count += 1;
  return count;
}

export function buildSearchUrl(req: SearchRequest): string {
  const params = new URLSearchParams();
  if (req.q.trim()) params.set("q", req.q.trim());
  params.set("scope", req.scope);
  if (req.scope === "space" && req.spaceId) params.set("spaceId", req.spaceId);
  if (req.sort) params.set("sort", req.sort);
  if (req.limit) params.set("limit", String(req.limit));
  if (req.offset && req.offset > 0) params.set("offset", String(req.offset));

  const f = req.filters;
  if (f) {
    if (f.from?.length) params.set("from", f.from.join(","));
    if (f.inChannels?.length) params.set("in", f.inChannels.join(","));
    if (f.mentions?.length) params.set("mentions", f.mentions.join(","));
    if (f.has?.length) params.set("has", f.has.join(","));
    if (f.authorType) params.set("authorType", f.authorType);
    if (f.pinned === "true") params.set("pinned", "true");
    else if (f.pinned === "false") params.set("pinned", "false");
    if (f.after) params.set("after", f.after);
    if (f.before) params.set("before", f.before);
  }
  return `/api/search?${params.toString()}`;
}

export async function searchMessages(req: SearchRequest, signal?: AbortSignal): Promise<SearchResponse> {
  const response = await fetch(buildSearchUrl(req), {
    credentials: "same-origin",
    cache: "no-store",
    signal,
  });
  if (!response.ok) {
    const body = (await response.json().catch(() => null)) as { error?: unknown } | null;
    throw new Error(typeof body?.error === "string" ? body.error : "Couldn’t run search. Try again.");
  }
  return (await response.json()) as SearchResponse;
}
