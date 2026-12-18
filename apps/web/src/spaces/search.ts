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
  | "emoji"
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
  preferSpaceId?: string;
  preferChannelId?: string;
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
  matchKind: "message" | "image" | "video" | "transcript" | "document" | "embed_image" | "emoji" | string;
  matchSource: "keyword" | "semantic" | "hybrid" | "filter" | string;
  matchedAssetId: string | null;
  matchedAssetUrl?: string | null;
  matchedTimestampSeconds?: number | null;
  snippet: string | null;
  score: number;
}

export function formatMatchTimestamp(seconds: number | null | undefined): string | null {
  if (typeof seconds !== "number" || !Number.isFinite(seconds) || seconds < 0) return null;
  const total = Math.floor(seconds);
  const hours = Math.floor(total / 3600);
  const mins = Math.floor((total % 3600) / 60);
  const secs = total % 60;
  if (hours > 0) {
    return `${hours}:${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
  }
  return `${mins}:${String(secs).padStart(2, "0")}`;
}

export interface SearchDidYouMean {
  query: string;
  corrections: { from: string; to: string }[];
}

export interface SearchResponse {
  results: SearchHit[];
  hasMore: boolean;
  nextOffset: number | null;
  engine: "turbopuffer" | "postgres_fallback" | string;
  sort: SearchSort;
  didYouMean?: SearchDidYouMean | null;
}

export interface SearchHistoryItem {
  id: string;
  scope: SearchScope;
  spaceId: string | null;
  query: string;
  filters: Partial<SearchFilters>;
  sort: SearchSort;
  lastUsedAt: string;
}

export interface SearchSuggestionMember {
  id: string;
  username: string;
  displayName: string;
}

export interface SearchSuggestionChannel {
  id: string;
  name: string;
}

export interface SearchSuggestionDirect {
  id: string;
  label: string;
  username?: string;
  isGroup?: boolean;
}

export interface SearchSuggestion {
  key: string;
  label: string;
  detail?: string;
  insertText: string;
  kind: "member" | "channel" | "dm" | "has" | "date" | "option";
}

export interface SearchSuggestionGroup {
  tokenStart: number;
  tokenEnd: number;
  heading: string;
  items: SearchSuggestion[];
}

export const SEARCH_HAS_OPTIONS: { value: SearchHasFilter; label: string; detail: string }[] = [
  { value: "image", label: "Image", detail: "Photos and screenshots" },
  { value: "video", label: "Video", detail: "Uploaded videos" },
  { value: "voice", label: "Voice note", detail: "Recorded voice messages" },
  { value: "audio", label: "Audio", detail: "Audio files" },
  { value: "file", label: "File / PDF", detail: "Documents and attachments" },
  { value: "gif", label: "GIF", detail: "GIFs and stickers" },
  { value: "link", label: "Link", detail: "Messages with URLs" },
  { value: "embed", label: "Embed", detail: "Link previews" },
  { value: "reaction", label: "Reaction", detail: "Messages with reactions" },
  { value: "emoji", label: "Custom emoji", detail: "Messages with custom emojis" },
  { value: "pin", label: "Pinned", detail: "Pinned messages" },
];

export function countActiveFilters(filters: Partial<SearchFilters> | undefined): number {
  if (!filters) return 0;
  let count = 0;
  count += filters.from?.length ?? 0;
  count += filters.inChannels?.length ?? 0;
  count += filters.mentions?.length ?? 0;
  count += filters.has?.length ?? 0;
  if (filters.authorType) count += 1;
  if (filters.pinned) count += 1;
  if (filters.after) count += 1;
  if (filters.before) count += 1;
  return count;
}

export function normalizeFilters(raw?: Partial<SearchFilters>): SearchFilters {
  return {
    from: Array.isArray(raw?.from) ? raw.from.filter((v): v is string => typeof v === "string") : [],
    inChannels: Array.isArray(raw?.inChannels) ? raw.inChannels.filter((v): v is string => typeof v === "string") : [],
    mentions: Array.isArray(raw?.mentions) ? raw.mentions.filter((v): v is string => typeof v === "string") : [],
    has: Array.isArray(raw?.has)
      ? (raw.has.filter((v): v is SearchHasFilter => typeof v === "string") as SearchHasFilter[])
      : [],
    authorType:
      raw?.authorType === "user" || raw?.authorType === "guest" || raw?.authorType === "bot" ? raw.authorType : "",
    pinned: raw?.pinned === "true" || raw?.pinned === "false" ? raw.pinned : "",
    after: typeof raw?.after === "string" ? raw.after : "",
    before: typeof raw?.before === "string" ? raw.before : "",
  };
}

export function formatInFilterToken(value: string): string {
  const trimmed = value.trim();
  if (!trimmed) return "";
  const lower = trimmed.toLowerCase();
  if (lower === "dm" || lower === "dms" || lower === "direct" || lower === "directs") {
    return "in:dms";
  }
  if (trimmed.startsWith("@")) {
    return `in:${trimmed}`;
  }
  if (trimmed.includes(" ")) {
    return `in:"${trimmed}"`;
  }
  return `in:#${trimmed.replace(/^#/, "")}`;
}

export function describeHistoryFilters(filters: Partial<SearchFilters> | undefined): string[] {
  const f = normalizeFilters(filters);
  const parts: string[] = [];
  for (const u of f.from) parts.push(`from:@${u}`);
  for (const ch of f.inChannels) parts.push(formatInFilterToken(ch));
  for (const h of f.has) parts.push(`has:${h}`);
  for (const m of f.mentions) parts.push(`mentions:@${m}`);
  if (f.after) parts.push(`after:${f.after}`);
  if (f.before) parts.push(`before:${f.before}`);
  if (f.authorType) parts.push(`author:${f.authorType}`);
  if (f.pinned === "true") parts.push("is:pinned");
  else if (f.pinned === "false") parts.push("pinned:false");
  return parts;
}

export function isoDateDaysAgo(days: number, nowMs = Date.now()): string {
  const date = new Date(nowMs - days * 86_400_000);
  return date.toISOString().slice(0, 10);
}

export function getSearchSuggestions(opts: {
  query: string;
  cursor: number;
  members: SearchSuggestionMember[];
  channels: SearchSuggestionChannel[];
  directs?: SearchSuggestionDirect[];
  currentChannelName?: string;
  currentDirectId?: string;
  nowMs?: number;
}): SearchSuggestionGroup | null {
  const { query, members, channels, directs = [], currentChannelName, currentDirectId, nowMs = Date.now() } = opts;
  const cursor = Math.max(0, Math.min(opts.cursor, query.length));
  const beforeCursor = query.slice(0, cursor);

  let tokenStart = cursor;
  while (tokenStart > 0 && !/\s/.test(beforeCursor[tokenStart - 1] ?? "")) {
    tokenStart -= 1;
  }
  const token = query.slice(tokenStart, cursor);
  if (!token) return null;

  const lower = token.toLowerCase();

  // Direct @user or #channel shorthand
  if (token.startsWith("@") && !token.includes(":")) {
    const partial = lower.slice(1);
    const items = matchMembers(members, partial, "from:@");
    return items.length ? { tokenStart, tokenEnd: cursor, heading: "From user", items } : null;
  }
  if (token.startsWith("#") && !token.includes(":")) {
    const partial = lower.slice(1);
    const items = matchChannels(channels, partial, currentChannelName);
    return items.length ? { tokenStart, tokenEnd: cursor, heading: "In channel", items } : null;
  }

  const colon = token.indexOf(":");
  if (colon <= 0) return null;

  const prefix = lower.slice(0, colon);
  const rawVal = token.slice(colon + 1);
  const val = rawVal.toLowerCase();

  if (prefix === "from" || (prefix === "author" && rawVal.startsWith("@"))) {
    const partial = val.replace(/^@/, "");
    const items = matchMembers(members, partial, "from:@");
    return items.length ? { tokenStart, tokenEnd: cursor, heading: "From user", items } : null;
  }

  if (prefix === "mentions" || prefix === "mention") {
    const partial = val.replace(/^@/, "");
    const items = matchMembers(members, partial, "mentions:@");
    return items.length ? { tokenStart, tokenEnd: cursor, heading: "Mentions user", items } : null;
  }

  if (prefix === "in" || prefix === "channel") {
    const dmOnly = rawVal.startsWith("@");
    const partial = val.replace(/^[#@]/, "");
    const items = matchChannelsAndDirects(channels, directs, partial, {
      dmOnly,
      currentChannelName,
      currentDirectId,
    });
    return items.length
      ? { tokenStart, tokenEnd: cursor, heading: directs.length > 0 ? "In channel or DM" : "In channel", items }
      : null;
  }

  if (prefix === "has") {
    const items: SearchSuggestion[] = SEARCH_HAS_OPTIONS.filter(
      (o) => !val || o.value.includes(val) || o.label.toLowerCase().includes(val),
    )
      .slice(0, 8)
      .map((o) => ({
        key: `has:${o.value}`,
        label: `has:${o.value}`,
        detail: o.detail,
        insertText: `has:${o.value} `,
        kind: "has",
      }));
    return items.length ? { tokenStart, tokenEnd: cursor, heading: "Contains", items } : null;
  }

  if (prefix === "is") {
    const optsList = [
      { value: "pinned", detail: "Pinned messages" },
      { value: "thread", detail: "Messages in threads" },
    ];
    const items: SearchSuggestion[] = optsList
      .filter((o) => !val || o.value.includes(val))
      .map((o) => ({
        key: `is:${o.value}`,
        label: `is:${o.value}`,
        detail: o.detail,
        insertText: `is:${o.value} `,
        kind: "option",
      }));
    return items.length ? { tokenStart, tokenEnd: cursor, heading: "Message state", items } : null;
  }

  if (prefix === "author") {
    const optsList = [
      { value: "user", label: "Member", detail: "Signed-in account" },
      { value: "guest", label: "Guest", detail: "Guest sender" },
      { value: "bot", label: "Bot", detail: "Automated sender" },
    ];
    const items: SearchSuggestion[] = optsList
      .filter((o) => !val || o.value.includes(val) || o.label.toLowerCase().includes(val))
      .map((o) => ({
        key: `author:${o.value}`,
        label: `author:${o.value}`,
        detail: o.detail,
        insertText: `author:${o.value} `,
        kind: "option",
      }));
    return items.length ? { tokenStart, tokenEnd: cursor, heading: "Author type", items } : null;
  }

  if (prefix === "after" || prefix === "before" || prefix === "during") {
    const presets = [
      { value: isoDateDaysAgo(0, nowMs), label: "Today", detail: isoDateDaysAgo(0, nowMs) },
      { value: isoDateDaysAgo(1, nowMs), label: "Yesterday", detail: isoDateDaysAgo(1, nowMs) },
      { value: isoDateDaysAgo(7, nowMs), label: "7 days ago", detail: isoDateDaysAgo(7, nowMs) },
      { value: isoDateDaysAgo(30, nowMs), label: "30 days ago", detail: isoDateDaysAgo(30, nowMs) },
    ];
    const items: SearchSuggestion[] = presets
      .filter((p) => !val || p.value.includes(val) || p.label.toLowerCase().includes(val))
      .map((p) => ({
        key: `${prefix}:${p.value}`,
        label: `${prefix}:${p.value}`,
        detail: p.label,
        insertText: `${prefix}:${p.value} `,
        kind: "date",
      }));
    return items.length ? { tokenStart, tokenEnd: cursor, heading: "Date", items } : null;
  }

  return null;
}

function matchMembers(
  members: SearchSuggestionMember[],
  partial: string,
  prefix: "from:@" | "mentions:@",
): SearchSuggestion[] {
  return members
    .filter((m) => {
      if (!partial) return true;
      return m.username.toLowerCase().includes(partial) || m.displayName.toLowerCase().includes(partial);
    })
    .slice(0, 7)
    .map((m) => ({
      key: `${prefix}${m.username}`,
      label: m.displayName,
      detail: `@${m.username}`,
      insertText: `${prefix}${m.username} `,
      kind: "member",
    }));
}

function matchChannels(
  channels: SearchSuggestionChannel[],
  partial: string,
  currentChannelName?: string,
): SearchSuggestion[] {
  const currentLower = currentChannelName?.toLowerCase();
  const filtered = channels.filter((c) => !partial || c.name.toLowerCase().includes(partial));
  filtered.sort((a, b) => {
    const aCur = a.name.toLowerCase() === currentLower ? 0 : 1;
    const bCur = b.name.toLowerCase() === currentLower ? 0 : 1;
    return aCur - bCur;
  });
  return filtered.slice(0, 8).map((c) => ({
    key: `in:#${c.name}`,
    label: `#${c.name}`,
    detail: c.name.toLowerCase() === currentLower ? "Current channel" : undefined,
    insertText: `in:#${c.name} `,
    kind: "channel",
  }));
}

function matchChannelsAndDirects(
  channels: SearchSuggestionChannel[],
  directs: SearchSuggestionDirect[],
  partial: string,
  opts: {
    dmOnly?: boolean;
    currentChannelName?: string;
    currentDirectId?: string;
  },
): SearchSuggestion[] {
  const out: SearchSuggestion[] = [];
  if (!opts.dmOnly) {
    out.push(...matchChannels(channels, partial, opts.currentChannelName));
  }

  if (
    directs.length > 0 &&
    !opts.dmOnly &&
    (!partial || "dms".includes(partial) || "direct messages".includes(partial))
  ) {
    out.push({
      key: "in:dms",
      label: "All DMs",
      detail: "in:dms",
      insertText: "in:dms ",
      kind: "dm",
    });
  }

  const matchedDirects = directs.filter((d) => {
    if (!partial) return true;
    return d.label.toLowerCase().includes(partial) || (d.username ? d.username.toLowerCase().includes(partial) : false);
  });
  matchedDirects.sort((a, b) => {
    const aCur = a.id === opts.currentDirectId ? 0 : 1;
    const bCur = b.id === opts.currentDirectId ? 0 : 1;
    return aCur - bCur;
  });

  for (const d of matchedDirects.slice(0, 6)) {
    const insertToken = d.username
      ? `in:@${d.username} `
      : d.label.includes(" ")
        ? `in:"${d.label}" `
        : `in:${d.label} `;
    out.push({
      key: `in:dm:${d.id}`,
      label: d.label,
      detail:
        d.id === opts.currentDirectId
          ? "Current DM"
          : d.username
            ? `@${d.username}`
            : d.isGroup
              ? "Group DM"
              : "Direct message",
      insertText: insertToken,
      kind: "dm",
    });
  }

  return out.slice(0, 10);
}

export function applySearchSuggestion(
  query: string,
  group: Pick<SearchSuggestionGroup, "tokenStart" | "tokenEnd">,
  item: Pick<SearchSuggestion, "insertText">,
): { nextQuery: string; nextCursor: number } {
  const before = query.slice(0, group.tokenStart);
  const after = query.slice(group.tokenEnd);
  const insert = after.startsWith(" ") ? item.insertText.trimEnd() : item.insertText;
  const nextQuery = `${before}${insert}${after}`;
  const nextCursor = before.length + item.insertText.length;
  return { nextQuery, nextCursor: Math.min(nextCursor, nextQuery.length) };
}

export function buildSearchUrl(req: SearchRequest): string {
  const params = new URLSearchParams();
  if (req.q.trim()) params.set("q", req.q.trim());
  params.set("scope", req.scope);
  if (req.scope === "space" && req.spaceId) params.set("spaceId", req.spaceId);
  if (req.preferSpaceId) params.set("preferSpaceId", req.preferSpaceId);
  if (req.preferChannelId) params.set("preferChannelId", req.preferChannelId);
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

const HISTORY_STORAGE_PREFIX = "caper:search-history:v1:";

function historyCacheKey(scope: SearchScope, spaceId?: string): string {
  return `${HISTORY_STORAGE_PREFIX}${scope}:${scope === "space" && spaceId ? spaceId : "global"}`;
}

export function readCachedSearchHistory(scope: SearchScope, spaceId?: string): SearchHistoryItem[] {
  try {
    if (typeof localStorage === "undefined") return [];
    const raw = localStorage.getItem(historyCacheKey(scope, spaceId));
    if (!raw) return [];
    const parsed = JSON.parse(raw) as unknown;
    return Array.isArray(parsed) ? (parsed as SearchHistoryItem[]) : [];
  } catch {
    return [];
  }
}

export function writeCachedSearchHistory(scope: SearchScope, spaceId: string | undefined, items: SearchHistoryItem[]) {
  try {
    if (typeof localStorage === "undefined") return;
    localStorage.setItem(historyCacheKey(scope, spaceId), JSON.stringify(items.slice(0, 12)));
  } catch {
    // Ignore quota/storage errors.
  }
}

export async function fetchSearchHistory(
  scope: SearchScope,
  spaceId?: string,
  signal?: AbortSignal,
): Promise<SearchHistoryItem[]> {
  const params = new URLSearchParams();
  params.set("scope", scope);
  if (scope === "space" && spaceId) params.set("spaceId", spaceId);
  const response = await fetch(`/api/search/history?${params.toString()}`, {
    credentials: "same-origin",
    cache: "no-store",
    signal,
  });
  if (!response.ok) return readCachedSearchHistory(scope, spaceId);
  const body = (await response.json().catch(() => null)) as { items?: SearchHistoryItem[] } | null;
  const items = Array.isArray(body?.items) ? body.items : [];
  writeCachedSearchHistory(scope, spaceId, items);
  return items;
}

export async function recordSearchHistory(entry: {
  scope: SearchScope;
  spaceId?: string;
  query: string;
  filters: SearchFilters;
  sort: SearchSort;
}): Promise<SearchHistoryItem | null> {
  const response = await fetch("/api/search/history", {
    method: "POST",
    credentials: "same-origin",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      scope: entry.scope,
      spaceId: entry.scope === "space" ? entry.spaceId : undefined,
      query: entry.query.trim(),
      filters: entry.filters,
      sort: entry.sort,
    }),
  });
  if (!response.ok) return null;
  return (await response.json().catch(() => null)) as SearchHistoryItem | null;
}

export async function deleteSearchHistoryItem(id: string): Promise<void> {
  await fetch(`/api/search/history/${encodeURIComponent(id)}`, {
    method: "DELETE",
    credentials: "same-origin",
  }).catch(() => undefined);
}

export async function clearSearchHistory(spaceId?: string): Promise<void> {
  const params = spaceId ? `?spaceId=${encodeURIComponent(spaceId)}` : "";
  await fetch(`/api/search/history${params}`, {
    method: "DELETE",
    credentials: "same-origin",
  }).catch(() => undefined);
}

export interface CustomEmojiSearchHit {
  id: string;
  spaceId: string;
  name: string;
  score: number;
  matchSource: "keyword" | "semantic" | "hybrid" | string;
}

export async function searchCustomEmojis(
  query: string,
  spaceId?: string,
  signal?: AbortSignal,
): Promise<CustomEmojiSearchHit[]> {
  const trimmed = query.trim();
  if (!trimmed) return [];
  const params = new URLSearchParams({ q: trimmed, limit: "24" });
  if (spaceId) params.set("spaceId", spaceId);
  const response = await fetch(`/api/emojis/search?${params.toString()}`, {
    credentials: "same-origin",
    cache: "no-store",
    signal,
  });
  if (!response.ok) return [];
  const body = (await response.json().catch(() => null)) as { items?: CustomEmojiSearchHit[] } | null;
  return Array.isArray(body?.items) ? body.items : [];
}
