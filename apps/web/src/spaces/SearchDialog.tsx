import {
  Fragment,
  memo,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type MouseEvent as ReactMouseEvent,
} from "react";
import {
  ArrowRight,
  Check,
  ChevronDown,
  Clock,
  FileText,
  Globe,
  Hash,
  Loader2,
  MessageCircle,
  Mic,
  Search,
  SlidersHorizontal,
  User,
  X,
} from "lucide-react";
import { avatarUrl } from "../account/avatar";
import { gifOf } from "../chat/klipy";
import Picture from "../components/Picture";
import { useBackdropDismiss } from "../components/dialogBackdrop";
import { dialogKeyDown } from "../components/dialogKeyboard";
import { detectCaperQLTypos, tokenizeCaperQLForHighlight, type CaperQLDidYouMean } from "./caperql";
import type { Channel, Member } from "./client";
import {
  applySearchSuggestion,
  clearSearchHistory,
  countActiveFilters,
  deleteSearchHistoryItem,
  describeHistoryFilters,
  EMPTY_SEARCH_FILTERS,
  fetchSearchHistory,
  formatInFilterToken,
  formatMatchTimestamp,
  getSearchSuggestions,
  isoDateDaysAgo,
  normalizeFilters,
  readCachedSearchHistory,
  recordSearchHistory,
  SEARCH_HAS_OPTIONS,
  searchMessages,
  writeCachedSearchHistory,
  type SearchAuthorType,
  type SearchFilters,
  type SearchHasFilter,
  type SearchHistoryItem,
  type SearchHit,
  type SearchScope,
  type SearchSort,
  type SearchSuggestion,
  type SearchSuggestionDirect,
} from "./search";
import { keyLabel } from "./shortcuts";
import "./search.css";

interface SearchDialogProps {
  currentSpace?: { id: string; name: string };
  currentChannel?: { id: string; name: string };
  currentDirect?: SearchSuggestionDirect;
  inDirect?: boolean;
  channels: Channel[];
  directs?: SearchSuggestionDirect[];
  members: Member[];
  onClose: () => void;
  onOpenHit: (hit: SearchHit) => void;
  onOpenMemberProfile?: (member: Member) => void;
}

const MATCH_KIND_LABELS: Record<string, string> = {
  image: "Photo match",
  video: "Video match",
  transcript: "Transcript",
  document: "Document match",
  embed_image: "Link image",
  emoji: "Emoji match",
};

function formatMatchBadge(hit: SearchHit): string | null {
  if (hit.matchKind === "video") {
    const ts = formatMatchTimestamp(hit.matchedTimestampSeconds);
    return ts ? `Video match · ${ts}` : "Video match";
  }
  if (hit.matchKind === "transcript") {
    const att = hit.message.content.attachments?.find((a) => a.id === hit.matchedAssetId);
    if (att?.kind === "video") return "Video transcript";
    if (att?.voice) return "Voice transcript";
    return "Transcript";
  }
  return MATCH_KIND_LABELS[hit.matchKind] ?? null;
}

function gifThumbnail(content: { gif?: unknown }): { url: string; title: string } | null {
  const gif = gifOf(content);
  if (!gif) return null;
  const url = gif.still ?? gif.webp ?? gif.gif;
  if (!url) return null;
  return { url, title: gif.title || "GIF" };
}

function embedThumbnail(embeds: unknown): { url: string; title: string } | null {
  if (!Array.isArray(embeds)) return null;
  for (const raw of embeds) {
    if (!raw || typeof raw !== "object") continue;
    const e = raw as Record<string, unknown>;
    if (Array.isArray(e.blocks)) {
      let title = "Link preview";
      let url: string | null = null;
      for (const b of e.blocks) {
        if (!b || typeof b !== "object") continue;
        const blk = b as Record<string, unknown>;
        if ((blk.type === "title" || blk.type === "text") && typeof blk.text === "string" && blk.text.trim()) {
          if (title === "Link preview") title = blk.text.trim();
        }
        if (!url && blk.type === "images" && Array.isArray(blk.items)) {
          const first = blk.items[0] as Record<string, unknown> | undefined;
          if (typeof first?.url === "string" && first.url) url = first.url;
        } else if (
          !url &&
          (blk.type === "video" || blk.type === "player") &&
          typeof blk.poster === "string" &&
          blk.poster
        ) {
          url = blk.poster;
        }
      }
      if (url) return { url, title };
    }
    const image = e.image as Record<string, unknown> | undefined;
    const thumb = e.thumbnail as Record<string, unknown> | undefined;
    const url =
      (typeof image?.url === "string" && image.url) ||
      (typeof thumb?.url === "string" && thumb.url) ||
      (typeof e.imageUrl === "string" && e.imageUrl) ||
      (typeof e.thumbnailUrl === "string" && e.thumbnailUrl) ||
      null;
    if (url) {
      return { url, title: typeof e.title === "string" && e.title ? e.title : "Link preview" };
    }
  }
  return null;
}

const HIT_TIME_SAME_YEAR = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric" });
const HIT_TIME_WITH_YEAR = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric", year: "numeric" });

function formatHitTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  const sameYear = date.getFullYear() === new Date().getFullYear();
  return (sameYear ? HIT_TIME_SAME_YEAR : HIT_TIME_WITH_YEAR).format(date);
}

let lastHighlightQuery = "";
let lastHighlightRegex: RegExp | null = null;

function highlightRegexFor(query: string): RegExp | null {
  if (query === lastHighlightQuery) return lastHighlightRegex;
  lastHighlightQuery = query;
  const terms = query
    .split(/\s+/)
    .map((t) => t.replace(/^"|"$/g, "").trim())
    .filter((t) => t.length >= 2 && !t.includes(":"));
  if (!terms.length) {
    lastHighlightRegex = null;
    return null;
  }
  const escaped = terms.map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  lastHighlightRegex = new RegExp(`(${escaped.join("|")})`, "gi");
  return lastHighlightRegex;
}

function renderHighlighted(text: string, query: string) {
  const regex = highlightRegexFor(query);
  if (!regex) return text;
  const parts = text.split(regex);
  return parts.map((part, index) =>
    index % 2 === 1 ? <mark key={index}>{part}</mark> : <Fragment key={index}>{part}</Fragment>,
  );
}

interface FilterMemberPickerProps {
  id: string;
  label: string;
  description: string;
  placeholder: string;
  members: Member[];
  selected: string[];
  value: string;
  onValueChange: (next: string) => void;
  onAdd: (username: string) => void;
  onRemove: (username: string) => void;
}

function FilterMemberPicker({
  id,
  label,
  description,
  placeholder,
  members,
  selected,
  value,
  onValueChange,
  onAdd,
  onRemove,
}: FilterMemberPickerProps) {
  const [open, setOpen] = useState(false);
  const [highlight, setHighlight] = useState(0);

  const options = useMemo(() => {
    const needle = value.trim().replace(/^@/, "").toLowerCase();
    return members
      .filter((m) => !selected.includes(m.username))
      .filter((m) => {
        if (!needle) return true;
        return m.username.toLowerCase().includes(needle) || m.displayName.toLowerCase().includes(needle);
      })
      .slice(0, 8);
  }, [members, selected, value]);

  const activeIdx = Math.min(highlight, Math.max(0, options.length - 1));

  return (
    <div className="search-filter-group">
      <div className="search-filter-group-head">
        <label htmlFor={id}>{label}</label>
        <span>{description}</span>
      </div>
      <div className="search-combobox">
        <input
          id={id}
          className="search-filter-input"
          type="text"
          autoComplete="off"
          placeholder={placeholder}
          value={value}
          onFocus={() => {
            setOpen(true);
            setHighlight(0);
          }}
          onBlur={() => setOpen(false)}
          onChange={(e) => {
            onValueChange(e.target.value);
            setOpen(true);
            setHighlight(0);
          }}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown" && options.length > 0) {
              e.preventDefault();
              setOpen(true);
              setHighlight((i) => (i + 1) % options.length);
            } else if (e.key === "ArrowUp" && options.length > 0) {
              e.preventDefault();
              setOpen(true);
              setHighlight((i) => (i - 1 + options.length) % options.length);
            } else if (e.key === "Enter") {
              e.preventDefault();
              if (open && options[activeIdx]) {
                onAdd(options[activeIdx].username);
                onValueChange("");
              } else if (value.trim()) {
                onAdd(value);
                onValueChange("");
              }
            } else if (e.key === "Escape" && open) {
              e.stopPropagation();
              setOpen(false);
            }
          }}
        />
        {members.length > 0 && <ChevronDown className="search-combobox-chevron" size={15} aria-hidden="true" />}
        {open && options.length > 0 && (
          <ul className="search-combobox-menu" role="listbox" aria-label={label}>
            {options.map((m, idx) => (
              <li
                key={m.id}
                role="option"
                aria-selected={idx === activeIdx}
                className="search-combobox-option"
                onMouseMove={() => idx !== activeIdx && setHighlight(idx)}
                onMouseDown={(e) => {
                  e.preventDefault();
                  onAdd(m.username);
                  onValueChange("");
                }}
              >
                <span className="search-combobox-option-main">
                  <User size={14} aria-hidden="true" />
                  <span>{m.displayName}</span>
                </span>
                <span className="search-combobox-option-detail">@{m.username}</span>
              </li>
            ))}
          </ul>
        )}
      </div>
      {selected.length > 0 && (
        <div className="search-has-grid">
          {selected.map((u) => (
            <span key={u} className="search-chip">
              @{u}
              <button type="button" aria-label={`Remove ${u}`} onClick={() => onRemove(u)}>
                <X size={12} />
              </button>
            </span>
          ))}
        </div>
      )}
    </div>
  );
}

interface FilterChannelPickerProps {
  id: string;
  channels: Channel[];
  directs: SearchSuggestionDirect[];
  currentChannel?: { id: string; name: string };
  currentDirect?: SearchSuggestionDirect;
  selected: string[];
  onToggle: (selector: string) => void;
  onAdd: (selector: string) => void;
  onRemove: (selector: string) => void;
}

interface FilterInOption {
  key: string;
  value: string;
  label: string;
  detail?: string;
  isDm: boolean;
}

function directSelectorValue(d: SearchSuggestionDirect): string {
  return d.username ? `@${d.username}` : d.label;
}

function FilterChannelPicker({
  id,
  channels,
  directs,
  currentChannel,
  currentDirect,
  selected,
  onToggle,
  onAdd,
  onRemove,
}: FilterChannelPickerProps) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [highlight, setHighlight] = useState(0);

  const options = useMemo<FilterInOption[]>(() => {
    const raw = query.trim();
    const dmOnly = raw.startsWith("@");
    const needle = raw.replace(/^[#@]/, "").toLowerCase();
    const currentLower = currentChannel?.name.toLowerCase();
    const out: FilterInOption[] = [];

    if (!dmOnly) {
      const chList = channels
        .filter((ch) => !selected.includes(ch.name))
        .filter((ch) => !needle || ch.name.toLowerCase().includes(needle));
      chList.sort((a, b) => {
        const aCur = a.name.toLowerCase() === currentLower ? 0 : 1;
        const bCur = b.name.toLowerCase() === currentLower ? 0 : 1;
        return aCur - bCur;
      });
      for (const ch of chList.slice(0, 8)) {
        out.push({
          key: `ch:${ch.id}`,
          value: ch.name,
          label: ch.name,
          detail: currentChannel && ch.id === currentChannel.id ? "Current" : undefined,
          isDm: false,
        });
      }
    }

    if (
      directs.length > 0 &&
      !dmOnly &&
      !selected.includes("dms") &&
      (!needle || "dms".includes(needle) || "direct messages".includes(needle))
    ) {
      out.push({
        key: "dm:all",
        value: "dms",
        label: "All direct messages",
        detail: "in:dms",
        isDm: true,
      });
    }

    const dmList = directs
      .filter((d) => !selected.includes(directSelectorValue(d)))
      .filter(
        (d) =>
          !needle ||
          d.label.toLowerCase().includes(needle) ||
          (d.username ? d.username.toLowerCase().includes(needle) : false),
      );
    dmList.sort((a, b) => {
      const aCur = a.id === currentDirect?.id ? 0 : 1;
      const bCur = b.id === currentDirect?.id ? 0 : 1;
      return aCur - bCur;
    });
    for (const d of dmList.slice(0, 6)) {
      out.push({
        key: `dm:${d.id}`,
        value: directSelectorValue(d),
        label: d.label,
        detail:
          d.id === currentDirect?.id ? "Current DM" : d.username ? `@${d.username}` : d.isGroup ? "Group DM" : "DM",
        isDm: true,
      });
    }

    return out.slice(0, 12);
  }, [channels, directs, currentChannel, currentDirect?.id, selected, query]);

  const activeIdx = Math.min(highlight, Math.max(0, options.length - 1));
  const currentSelected = !!currentChannel && selected.includes(currentChannel.name);
  const currentDmVal = currentDirect ? directSelectorValue(currentDirect) : null;
  const currentDmSelected = !!currentDmVal && selected.includes(currentDmVal);

  return (
    <div className="search-filter-group">
      <div className="search-filter-group-head-row">
        <div className="search-filter-group-head">
          <label htmlFor={id}>In</label>
          <span>Sent in any of the selected channels or DMs</span>
        </div>
        {currentChannel && (
          <button
            type="button"
            className="search-has-pill"
            aria-pressed={currentSelected}
            onClick={() => onToggle(currentChannel.name)}
          >
            This channel (#{currentChannel.name})
          </button>
        )}
        {!currentChannel && currentDirect && currentDmVal && (
          <button
            type="button"
            className="search-has-pill"
            aria-pressed={currentDmSelected}
            onClick={() => onToggle(currentDmVal)}
          >
            This DM ({currentDirect.label})
          </button>
        )}
      </div>
      <div className="search-combobox">
        <input
          id={id}
          className="search-filter-input"
          type="text"
          autoComplete="off"
          placeholder={
            currentChannel
              ? `Pick a channel or DM (current: #${currentChannel.name})`
              : currentDirect
                ? `Pick a channel or DM (current: ${currentDirect.label})`
                : "Pick a channel or DM (e.g. #general, @alice, dms)…"
          }
          value={query}
          onFocus={() => {
            setOpen(true);
            setHighlight(0);
          }}
          onBlur={() => setOpen(false)}
          onChange={(e) => {
            setQuery(e.target.value);
            setOpen(true);
            setHighlight(0);
          }}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown" && options.length > 0) {
              e.preventDefault();
              setOpen(true);
              setHighlight((i) => (i + 1) % options.length);
            } else if (e.key === "ArrowUp" && options.length > 0) {
              e.preventDefault();
              setOpen(true);
              setHighlight((i) => (i - 1 + options.length) % options.length);
            } else if (e.key === "Enter") {
              e.preventDefault();
              if (open && options[activeIdx]) {
                onAdd(options[activeIdx].value);
                setQuery("");
              } else if (query.trim()) {
                onAdd(query);
                setQuery("");
              }
            } else if (e.key === "Escape" && open) {
              e.stopPropagation();
              setOpen(false);
            }
          }}
        />
        <ChevronDown className="search-combobox-chevron" size={15} aria-hidden="true" />
        {open && options.length > 0 && (
          <ul className="search-combobox-menu" role="listbox" aria-label="Channels and DMs">
            {options.map((opt, idx) => (
              <li
                key={opt.key}
                role="option"
                aria-selected={idx === activeIdx}
                className="search-combobox-option"
                onMouseMove={() => idx !== activeIdx && setHighlight(idx)}
                onMouseDown={(e) => {
                  e.preventDefault();
                  onAdd(opt.value);
                  setQuery("");
                }}
              >
                <span className="search-combobox-option-main">
                  {opt.isDm ? <MessageCircle size={14} aria-hidden="true" /> : <Hash size={14} aria-hidden="true" />}
                  <span>{opt.label}</span>
                </span>
                {opt.detail && <span className="search-combobox-option-detail">{opt.detail}</span>}
              </li>
            ))}
          </ul>
        )}
      </div>
      {selected.length > 0 && (
        <div className="search-has-grid">
          {selected.map((ch) => (
            <span key={ch} className="search-chip">
              {formatInFilterToken(ch)}
              <button type="button" aria-label={`Remove ${ch}`} onClick={() => onRemove(ch)}>
                <X size={12} />
              </button>
            </span>
          ))}
        </div>
      )}
    </div>
  );
}

interface SearchAnchorStyle {
  left: number;
  top: number;
  width: number;
  maxHeight: number;
}

function measureSearchAnchor(): SearchAnchorStyle | null {
  if (typeof window === "undefined" || typeof document === "undefined") return null;
  const vw = window.innerWidth;
  const vh = window.innerHeight;
  if (vw <= 640) return null;
  const trigger = document.querySelector<HTMLElement>(".channel-search-trigger");
  if (!trigger) return null;
  const rect = trigger.getBoundingClientRect();
  if (rect.width < 120 || rect.height <= 0) return null;
  const pad = 12;
  const width = Math.min(Math.max(Math.round(rect.width + 24), 640), Math.min(760, vw - pad * 2));
  const left = Math.round(Math.max(pad, Math.min(rect.left - 12, vw - width - pad)));
  const top = Math.round(Math.max(4, rect.top - 10));
  const maxHeight = Math.round(Math.min(Math.max(320, vh - top - 16), 760));
  return { left, top, width, maxHeight };
}

export function SearchDialog({
  currentSpace,
  currentChannel,
  currentDirect,
  channels,
  directs = [],
  members,
  onClose,
  onOpenHit,
  onOpenMemberProfile,
}: SearchDialogProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const inputAnchorRef = useRef<HTMLDivElement>(null);
  const [hoveredMember, setHoveredMember] = useState<{ member: Member; left: number; tokenText: string } | null>(null);
  const hoverCloseTimerRef = useRef<number | null>(null);
  const listId = useId();
  const backdrop = useBackdropDismiss(onClose);
  const [anchorStyle, setAnchorStyle] = useState<SearchAnchorStyle | null>(measureSearchAnchor);

  // Default to global search across all spaces & DMs, with soft ranking bias
  // toward the current space/channel or DM. Optional 1-click pills can narrow.
  const [scope, setScope] = useState<SearchScope>("all");
  const [sort, setSort] = useState<SearchSort>("relevant");
  const [sortTouched, setSortTouched] = useState(false);
  const [query, setQuery] = useState("");
  const [cursorPos, setCursorPos] = useState(0);
  const [typeaheadDismissed, setTypeaheadDismissed] = useState(false);
  const [suggestionIndex, setSuggestionIndex] = useState(0);

  const [filters, setFilters] = useState<SearchFilters>(EMPTY_SEARCH_FILTERS);
  const [draftFilters, setDraftFilters] = useState<SearchFilters>(EMPTY_SEARCH_FILTERS);
  const [filtersOpen, setFiltersOpen] = useState(false);
  const [scopeMenuOpen, setScopeMenuOpen] = useState(false);
  const scopeMenuRef = useRef<HTMLDivElement>(null);
  const [fromInput, setFromInput] = useState("");
  const [mentionInput, setMentionInput] = useState("");

  const [history, setHistory] = useState<SearchHistoryItem[]>(() => readCachedSearchHistory("all", currentSpace?.id));

  const [hits, setHits] = useState<SearchHit[]>([]);
  const [hasMore, setHasMore] = useState(false);
  const [nextOffset, setNextOffset] = useState<number | null>(null);
  const [loading, setLoading] = useState(false);
  const [settledCriteriaKey, setSettledCriteriaKey] = useState("");
  const [loadingMore, setLoadingMore] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [serverDidYouMean, setServerDidYouMean] = useState<CaperQLDidYouMean | null>(null);
  const [activeIndex, setActiveIndex] = useState(0);
  const mirrorRef = useRef<HTMLDivElement>(null);

  const localDidYouMean = useMemo(() => detectCaperQLTypos(query), [query]);
  const didYouMean = localDidYouMean ?? serverDidYouMean;
  const highlightSpans = useMemo(() => tokenizeCaperQLForHighlight(query), [query]);

  const lastSavedKey = useRef("");

  const activeFilterCount = useMemo(() => countActiveFilters(filters), [filters]);
  const hasSearchCriteria = query.trim().length > 0 || activeFilterCount > 0;
  const effectiveSort: SearchSort = sortTouched ? sort : query.trim() ? "relevant" : "newest";
  const criteriaKey = useMemo(
    () =>
      hasSearchCriteria
        ? JSON.stringify([
            query,
            scope,
            currentSpace?.id ?? "",
            currentChannel?.id ?? "",
            currentDirect?.id ?? "",
            filters,
            effectiveSort,
          ])
        : "",
    [hasSearchCriteria, query, scope, currentSpace?.id, currentChannel?.id, currentDirect?.id, filters, effectiveSort],
  );
  const isSearchPending = hasSearchCriteria && (loading || settledCriteriaKey !== criteriaKey);

  const suggestionGroup = useMemo(() => {
    if (typeaheadDismissed || filtersOpen) return null;
    return getSearchSuggestions({
      query,
      cursor: cursorPos,
      members,
      channels,
      directs,
      currentChannelName: currentChannel?.name,
      currentDirectId: currentDirect?.id,
    });
  }, [
    typeaheadDismissed,
    filtersOpen,
    query,
    cursorPos,
    members,
    channels,
    directs,
    currentChannel?.name,
    currentDirect?.id,
  ]);

  const activeSuggestionIdx = suggestionGroup
    ? Math.min(suggestionIndex, Math.max(0, suggestionGroup.items.length - 1))
    : 0;

  useLayoutEffect(() => {
    const computeAnchor = () => setAnchorStyle(measureSearchAnchor());
    computeAnchor();
    window.addEventListener("resize", computeAnchor);
    const dialog = dialogRef.current!;
    const opener = document.activeElement as HTMLElement | null;
    dialog.showModal();
    inputRef.current?.focus();
    return () => {
      window.removeEventListener("resize", computeAnchor);
      dialog.close();
      if (opener?.isConnected) opener.focus({ preventScroll: true });
    };
  }, []);

  useEffect(() => {
    if (!scopeMenuOpen) return;
    const onDocMouseDown = (event: MouseEvent) => {
      if (scopeMenuRef.current && !scopeMenuRef.current.contains(event.target as Node)) {
        setScopeMenuOpen(false);
      }
    };
    document.addEventListener("mousedown", onDocMouseDown);
    return () => document.removeEventListener("mousedown", onDocMouseDown);
  }, [scopeMenuOpen]);

  // Load recent searches from cache + Postgres when scope changes.
  useEffect(() => {
    const cached = readCachedSearchHistory(scope, currentSpace?.id);
    if (cached.length > 0) setHistory(cached);
    const controller = new AbortController();
    void fetchSearchHistory(scope, currentSpace?.id, controller.signal).then((items) => {
      if (!controller.signal.aborted) setHistory(items);
    });
    return () => controller.abort();
  }, [scope, currentSpace?.id]);

  const persistCurrentSearch = useCallback(
    (override?: { query?: string; filters?: SearchFilters; scope?: SearchScope; sort?: SearchSort }) => {
      const q = (override?.query ?? query).trim();
      const f = override?.filters ?? filters;
      const sc = override?.scope ?? scope;
      const so = override?.sort ?? effectiveSort;
      if (q.length < 2 && countActiveFilters(f) === 0) return;
      const key = `${sc}:${currentSpace?.id ?? ""}:${q.toLowerCase()}:${JSON.stringify(f)}`;
      if (lastSavedKey.current === key) return;
      lastSavedKey.current = key;
      void recordSearchHistory({
        scope: sc,
        spaceId: sc === "space" ? currentSpace?.id : undefined,
        query: q,
        filters: f,
        sort: so,
      }).then((saved) => {
        if (!saved) return;
        setHistory((prev) => {
          const next = [saved, ...prev.filter((item) => item.id !== saved.id)].slice(0, 12);
          writeCachedSearchHistory(sc, currentSpace?.id, next);
          return next;
        });
      });
    },
    [query, filters, scope, effectiveSort, currentSpace?.id],
  );

  // Execute search on input/filter/sort change.
  useEffect(() => {
    if (!hasSearchCriteria) {
      setHits([]);
      setHasMore(false);
      setNextOffset(null);
      setError(null);
      setServerDidYouMean(null);
      setSettledCriteriaKey("");
      setLoading(false);
      return;
    }

    const controller = new AbortController();
    setLoading(true);
    setError(null);
    const timer = window.setTimeout(async () => {
      try {
        const res = await searchMessages(
          {
            q: query,
            scope,
            spaceId: scope === "space" ? currentSpace?.id : undefined,
            preferSpaceId: scope === "all" ? currentSpace?.id : undefined,
            preferChannelId: scope === "all" ? (currentChannel?.id ?? currentDirect?.id) : undefined,
            filters,
            sort: effectiveSort,
            limit: 25,
            offset: 0,
          },
          controller.signal,
        );
        setHits(res.results);
        setHasMore(res.hasMore);
        setNextOffset(res.nextOffset);
        setServerDidYouMean(res.didYouMean ?? null);
        setSettledCriteriaKey(criteriaKey);
        setActiveIndex(0);
      } catch (err) {
        if (controller.signal.aborted) return;
        setError(err instanceof Error ? err.message : "Couldn’t run search. Try again.");
        setSettledCriteriaKey(criteriaKey);
      } finally {
        if (!controller.signal.aborted) setLoading(false);
      }
    }, 220);

    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [
    query,
    scope,
    currentSpace?.id,
    currentChannel?.id,
    currentDirect?.id,
    filters,
    effectiveSort,
    hasSearchCriteria,
    criteriaKey,
  ]);

  // Save finished queries to Postgres history once the user pauses typing for 1.2s.
  useEffect(() => {
    if (!hasSearchCriteria) return;
    if (query.trim().length < 2 && activeFilterCount === 0) return;
    const timer = window.setTimeout(() => {
      persistCurrentSearch();
    }, 1200);
    return () => window.clearTimeout(timer);
  }, [hasSearchCriteria, query, activeFilterCount, persistCurrentSearch]);

  const loadMore = async () => {
    if (!hasMore || nextOffset === null || loadingMore) return;
    setLoadingMore(true);
    try {
      const res = await searchMessages({
        q: query,
        scope,
        spaceId: scope === "space" ? currentSpace?.id : undefined,
        preferSpaceId: scope === "all" ? currentSpace?.id : undefined,
        preferChannelId: scope === "all" ? (currentChannel?.id ?? currentDirect?.id) : undefined,
        filters,
        sort: effectiveSort,
        limit: 25,
        offset: nextOffset,
      });
      setHits((prev) => [...prev, ...res.results]);
      setHasMore(res.hasMore);
      setNextOffset(res.nextOffset);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Couldn’t load more results.");
    } finally {
      setLoadingMore(false);
    }
  };

  const acceptSuggestion = (item: SearchSuggestion) => {
    if (!suggestionGroup) return;
    const { nextQuery, nextCursor } = applySearchSuggestion(query, suggestionGroup, item);
    setQuery(nextQuery);
    setCursorPos(nextCursor);
    setSuggestionIndex(0);
    setTypeaheadDismissed(false);
    requestAnimationFrame(() => {
      inputRef.current?.focus();
      inputRef.current?.setSelectionRange(nextCursor, nextCursor);
    });
  };

  const insertQuickToken = (token: string) => {
    const needsSpace = query.length > 0 && !/\s$/.test(query);
    const nextQuery = `${query}${needsSpace ? " " : ""}${token}`;
    setQuery(nextQuery);
    setCursorPos(nextQuery.length);
    setTypeaheadDismissed(false);
    setSuggestionIndex(0);
    requestAnimationFrame(() => {
      inputRef.current?.focus();
      inputRef.current?.setSelectionRange(nextQuery.length, nextQuery.length);
    });
  };

  const openFilters = () => {
    if (!filtersOpen) {
      setDraftFilters(filters);
      setFromInput("");
      setMentionInput("");
    }
    setFiltersOpen((open) => !open);
  };

  const applyDraftFilters = () => {
    const next = { ...draftFilters };
    if (fromInput.trim()) {
      const cleaned = fromInput.trim().replace(/^@/, "");
      if (!next.from.includes(cleaned)) next.from = [...next.from, cleaned];
    }
    if (mentionInput.trim()) {
      const cleaned = mentionInput.trim().replace(/^@/, "");
      if (!next.mentions.includes(cleaned)) next.mentions = [...next.mentions, cleaned];
    }
    setFilters(next);
    setFiltersOpen(false);
    persistCurrentSearch({ filters: next });
    inputRef.current?.focus();
  };

  const clearAllFilters = () => {
    setDraftFilters(EMPTY_SEARCH_FILTERS);
    setFilters(EMPTY_SEARCH_FILTERS);
    setFromInput("");
    setMentionInput("");
  };

  const toggleHas = (tag: SearchHasFilter) => {
    setDraftFilters((prev) => ({
      ...prev,
      has: prev.has.includes(tag) ? prev.has.filter((t) => t !== tag) : [...prev.has, tag],
    }));
  };

  const addUnique = (field: "from" | "inChannels" | "mentions", value: string) => {
    const cleaned = field === "inChannels" ? value.trim().replace(/^#/, "") : value.trim().replace(/^[@#]/, "");
    if (!cleaned) return;
    setDraftFilters((prev) => ({
      ...prev,
      [field]: prev[field].includes(cleaned) ? prev[field] : [...prev[field], cleaned],
    }));
  };

  const currentDirectToken = currentDirect ? directSelectorValue(currentDirect) : null;
  const currentDirectActive = !!currentDirectToken && filters.inChannels.includes(currentDirectToken);

  const selectScopePreset = (preset: "all" | "space" | "channel" | "current_dm" | "direct") => {
    const quickTokens = [currentChannel?.name, currentDirectToken].filter((v): v is string => !!v);
    const stripQuick = (inCh: string[]) => inCh.filter((c) => !quickTokens.includes(c));
    if (preset === "all") {
      setScope("all");
      setFilters((prev) => ({ ...prev, inChannels: stripQuick(prev.inChannels) }));
    } else if (preset === "space" && currentSpace) {
      setScope("space");
      setFilters((prev) => ({ ...prev, inChannels: stripQuick(prev.inChannels) }));
    } else if (preset === "channel" && currentChannel) {
      setScope(currentSpace ? "space" : "all");
      setFilters((prev) => ({ ...prev, inChannels: [...stripQuick(prev.inChannels), currentChannel.name] }));
    } else if (preset === "current_dm" && currentDirectToken) {
      setScope("direct");
      setFilters((prev) => ({ ...prev, inChannels: [...stripQuick(prev.inChannels), currentDirectToken] }));
    } else if (preset === "direct") {
      setScope("direct");
      setFilters((prev) => ({ ...prev, inChannels: stripQuick(prev.inChannels) }));
    }
    setScopeMenuOpen(false);
    inputRef.current?.focus();
  };

  const activeScopePreset: "all" | "space" | "channel" | "current_dm" | "direct" =
    currentChannel && filters.inChannels.includes(currentChannel.name)
      ? "channel"
      : currentDirectToken && filters.inChannels.includes(currentDirectToken)
        ? "current_dm"
        : scope === "space" && currentSpace
          ? "space"
          : scope === "direct"
            ? "direct"
            : "all";

  const scopeTriggerLabel =
    activeScopePreset === "channel" && currentChannel
      ? `#${currentChannel.name}`
      : activeScopePreset === "current_dm" && currentDirect
        ? currentDirect.label
        : activeScopePreset === "space" && currentSpace
          ? currentSpace.name
          : activeScopePreset === "direct"
            ? "Direct messages"
            : "Everywhere";

  const applyHistoryItem = (item: SearchHistoryItem) => {
    const nextFilters = normalizeFilters(item.filters);
    const nextScope: SearchScope = item.scope === "space" && !currentSpace ? "all" : item.scope;
    setScope(nextScope);
    setFilters(nextFilters);
    setDraftFilters(nextFilters);
    setQuery(item.query);
    setCursorPos(item.query.length);
    setTypeaheadDismissed(true);
    if (item.sort) {
      setSort(item.sort);
      setSortTouched(true);
    }
    setFiltersOpen(false);
    requestAnimationFrame(() => inputRef.current?.focus());
  };

  const removeHistoryItem = (id: string) => {
    setHistory((prev) => {
      const next = prev.filter((item) => item.id !== id);
      writeCachedSearchHistory(scope, currentSpace?.id, next);
      return next;
    });
    void deleteSearchHistoryItem(id);
  };

  const clearAllHistory = () => {
    setHistory([]);
    writeCachedSearchHistory(scope, currentSpace?.id, []);
    void clearSearchHistory(scope === "space" ? currentSpace?.id : undefined);
  };

  const chooseHit = (hit: SearchHit | undefined) => {
    if (!hit) return;
    persistCurrentSearch();
    onClose();
    onOpenHit(hit);
  };

  const currentIndex = Math.min(activeIndex, Math.max(0, hits.length - 1));
  const isScopeNarrowed = activeScopePreset !== "all";
  void currentDirectActive;

  return (
    <dialog
      ref={dialogRef}
      className="search-dialog"
      data-anchored={anchorStyle ? "true" : undefined}
      style={
        anchorStyle
          ? ({
              "--search-left": `${anchorStyle.left}px`,
              "--search-top": `${anchorStyle.top}px`,
              "--search-width": `${anchorStyle.width}px`,
              "--search-max-h": `${anchorStyle.maxHeight}px`,
            } as React.CSSProperties)
          : undefined
      }
      aria-label="Search messages, media, and files"
      onKeyDown={dialogKeyDown}
      onCancel={(event) => {
        event.preventDefault();
        event.stopPropagation();
        onClose();
      }}
      {...backdrop}
    >
      <div className="search-header">
        <div ref={inputAnchorRef} className="search-input-anchor">
          <div className="search-input-wrap">
            {isSearchPending ? (
              <Loader2 className="search-spinner" aria-hidden="true" />
            ) : (
              <Search aria-hidden="true" />
            )}
            <label className="sr-only" htmlFor={`${listId}-input`}>
              Search messages, photos, transcripts, and files
            </label>
            <div className="search-input-stack">
              <div ref={mirrorRef} className="search-input-mirror" aria-hidden="true">
                {highlightSpans.map((span, idx) => (
                  <span
                    key={idx}
                    data-user={span.kind === "user" ? span.text : undefined}
                    className={`cql-${span.kind}${
                      span.kind === "user" && hoveredMember?.tokenText === span.text ? " is-hovered" : ""
                    }`}
                  >
                    {span.text}
                  </span>
                ))}
              </div>
              <input
                id={`${listId}-input`}
                ref={inputRef}
                type="text"
                autoComplete="off"
                spellCheck={false}
                placeholder={
                  scope === "space" && currentSpace
                    ? `Search ${currentSpace.name} — try from:(alice OR bob), -has:emoji`
                    : scope === "direct"
                      ? "Search direct messages — words, photos, videos, voice notes, files"
                      : "Search everywhere — try from:, in:, has:video, OR, -exclude"
                }
                value={query}
                data-hover-user={hoveredMember ? "true" : undefined}
                onMouseMove={(event: ReactMouseEvent<HTMLInputElement>) => {
                  const mirror = mirrorRef.current;
                  const anchor = inputAnchorRef.current;
                  if (!mirror || !anchor) return;
                  const userEls = mirror.querySelectorAll<HTMLElement>("[data-user]");
                  for (const el of userEls) {
                    const rect = el.getBoundingClientRect();
                    if (
                      event.clientX >= rect.left - 2 &&
                      event.clientX <= rect.right + 2 &&
                      event.clientY >= rect.top - 4 &&
                      event.clientY <= rect.bottom + 4
                    ) {
                      const tokenText = el.dataset.user ?? "";
                      const clean = tokenText.replace(/^@/, "").replace(/^"|"$/g, "").trim().toLowerCase();
                      const match =
                        members.find(
                          (m) => m.username.toLowerCase() === clean || m.displayName.toLowerCase() === clean,
                        ) ??
                        (clean.length >= 2
                          ? members.find((m) => m.username.toLowerCase().startsWith(clean))
                          : undefined);
                      if (match) {
                        if (hoverCloseTimerRef.current !== null) {
                          window.clearTimeout(hoverCloseTimerRef.current);
                          hoverCloseTimerRef.current = null;
                        }
                        const anchorRect = anchor.getBoundingClientRect();
                        const maxLeft = Math.max(0, anchorRect.width - 268);
                        const left = Math.max(0, Math.min(maxLeft, rect.left - anchorRect.left));
                        setHoveredMember((prev) =>
                          prev && prev.member.id === match.id && Math.abs(prev.left - left) < 4
                            ? prev
                            : { member: match, left, tokenText },
                        );
                        return;
                      }
                    }
                  }
                  if (hoveredMember) {
                    if (hoverCloseTimerRef.current !== null) window.clearTimeout(hoverCloseTimerRef.current);
                    hoverCloseTimerRef.current = window.setTimeout(() => setHoveredMember(null), 180);
                  }
                }}
                onMouseLeave={() => {
                  if (hoverCloseTimerRef.current !== null) window.clearTimeout(hoverCloseTimerRef.current);
                  hoverCloseTimerRef.current = window.setTimeout(() => setHoveredMember(null), 180);
                }}
                onScroll={(event) => {
                  if (mirrorRef.current) mirrorRef.current.scrollLeft = event.currentTarget.scrollLeft;
                }}
                onChange={(event) => {
                  setQuery(event.target.value);
                  setCursorPos(event.target.selectionStart ?? event.target.value.length);
                  setTypeaheadDismissed(false);
                  setSuggestionIndex(0);
                  setHoveredMember(null);
                }}
                onClick={(event) => {
                  const target = event.currentTarget;
                  setCursorPos(target.selectionStart ?? target.value.length);
                }}
                onKeyUp={(event) => {
                  if (
                    event.key === "ArrowLeft" ||
                    event.key === "ArrowRight" ||
                    event.key === "Home" ||
                    event.key === "End"
                  ) {
                    const target = event.currentTarget;
                    setCursorPos(target.selectionStart ?? target.value.length);
                  }
                }}
                onKeyDown={(event) => {
                  if (event.nativeEvent.isComposing) return;
                  if (suggestionGroup && suggestionGroup.items.length > 0) {
                    if (event.key === "ArrowDown") {
                      event.preventDefault();
                      setSuggestionIndex((i) => (i + 1) % suggestionGroup.items.length);
                      return;
                    }
                    if (event.key === "ArrowUp") {
                      event.preventDefault();
                      setSuggestionIndex((i) => (i - 1 + suggestionGroup.items.length) % suggestionGroup.items.length);
                      return;
                    }
                    if (event.key === "Tab" || event.key === "Enter") {
                      event.preventDefault();
                      const picked = suggestionGroup.items[activeSuggestionIdx];
                      if (picked) acceptSuggestion(picked);
                      return;
                    }
                    if (event.key === "Escape") {
                      event.preventDefault();
                      event.stopPropagation();
                      setTypeaheadDismissed(true);
                      return;
                    }
                  }
                  if (event.key === "ArrowDown" && hits.length > 0) {
                    event.preventDefault();
                    setActiveIndex((i) => (i + 1) % hits.length);
                  } else if (event.key === "ArrowUp" && hits.length > 0) {
                    event.preventDefault();
                    setActiveIndex((i) => (i - 1 + hits.length) % hits.length);
                  } else if (event.key === "Enter" && !filtersOpen) {
                    if (hits.length > 0) {
                      event.preventDefault();
                      chooseHit(hits[currentIndex]);
                    } else if (hasSearchCriteria) {
                      persistCurrentSearch();
                    }
                  }
                }}
              />
            </div>
            {query && (
              <button
                type="button"
                className="search-clear-btn"
                aria-label="Clear search"
                onClick={() => {
                  setQuery("");
                  setCursorPos(0);
                  setTypeaheadDismissed(false);
                  inputRef.current?.focus();
                }}
              >
                <X size={15} aria-hidden="true" />
              </button>
            )}
          </div>

          {hoveredMember && !(suggestionGroup && suggestionGroup.items.length > 0) && (
            <div
              className="search-user-card"
              style={{ left: `${hoveredMember.left}px` }}
              role="dialog"
              aria-label={`${hoveredMember.member.displayName} profile`}
              onMouseEnter={() => {
                if (hoverCloseTimerRef.current !== null) {
                  window.clearTimeout(hoverCloseTimerRef.current);
                  hoverCloseTimerRef.current = null;
                }
              }}
              onMouseLeave={() => {
                if (hoverCloseTimerRef.current !== null) window.clearTimeout(hoverCloseTimerRef.current);
                hoverCloseTimerRef.current = window.setTimeout(() => setHoveredMember(null), 180);
              }}
            >
              <div className="search-user-card-head">
                <div className="search-user-card-avatar">
                  {avatarUrl(hoveredMember.member.avatarId) ? (
                    <img src={avatarUrl(hoveredMember.member.avatarId)} alt="" />
                  ) : (
                    <span>{hoveredMember.member.displayName.slice(0, 1).toUpperCase()}</span>
                  )}
                  <Picture asset={hoveredMember.member.avatarAsset} url={hoveredMember.member.avatarUrl} />
                </div>
                <div className="search-user-card-meta">
                  <strong>{hoveredMember.member.displayName}</strong>
                  <span>@{hoveredMember.member.username}</span>
                </div>
              </div>
              {(hoveredMember.member.owner || hoveredMember.member.admin) && (
                <div className="search-user-card-role">{hoveredMember.member.owner ? "Space owner" : "Admin"}</div>
              )}
              <div className="search-user-card-actions">
                {onOpenMemberProfile && (
                  <button
                    type="button"
                    className="search-user-card-primary"
                    onClick={() => {
                      const target = hoveredMember.member;
                      setHoveredMember(null);
                      onOpenMemberProfile(target);
                    }}
                  >
                    Message
                  </button>
                )}
                <button
                  type="button"
                  className="search-user-card-secondary"
                  onClick={() => {
                    const next = `from:@${hoveredMember.member.username} `;
                    setQuery(next);
                    setCursorPos(next.length);
                    setHoveredMember(null);
                    inputRef.current?.focus();
                  }}
                >
                  Filter messages
                </button>
              </div>
            </div>
          )}

          {suggestionGroup && suggestionGroup.items.length > 0 && (
            <div className="search-typeahead" role="listbox" aria-label={suggestionGroup.heading}>
              <div className="search-typeahead-head">{suggestionGroup.heading}</div>
              {suggestionGroup.items.map((item, idx) => (
                <button
                  key={item.key}
                  type="button"
                  role="option"
                  aria-selected={idx === activeSuggestionIdx}
                  className="search-typeahead-item"
                  onMouseMove={() => idx !== activeSuggestionIdx && setSuggestionIndex(idx)}
                  onMouseDown={(e) => {
                    e.preventDefault();
                    acceptSuggestion(item);
                  }}
                >
                  <span className="search-typeahead-label">{item.label}</span>
                  {item.detail && <span className="search-typeahead-detail">{item.detail}</span>}
                </button>
              ))}
            </div>
          )}
        </div>

        <button
          type="button"
          className="search-filter-toggle"
          aria-expanded={filtersOpen}
          data-active={activeFilterCount > 0 ? "true" : undefined}
          onClick={openFilters}
        >
          <SlidersHorizontal size={15} aria-hidden="true" />
          <span>Filters</span>
          {activeFilterCount > 0 && <span className="search-filter-count">{activeFilterCount}</span>}
        </button>
        <button type="button" className="search-close-btn" aria-label="Close search" onClick={onClose}>
          <X size={18} aria-hidden="true" />
        </button>
      </div>

      {didYouMean && (
        <div className="search-did-you-mean" role="status">
          <span>Did you mean</span>
          <button
            type="button"
            className="search-did-you-mean-btn"
            onClick={() => {
              setQuery(didYouMean.query);
              setCursorPos(didYouMean.query.length);
              setServerDidYouMean(null);
              inputRef.current?.focus();
            }}
          >
            {didYouMean.corrections.length === 1 ? didYouMean.corrections[0].to : didYouMean.query}
          </button>
          <span>?</span>
        </div>
      )}

      <div className="search-controls">
        <div className="search-controls-left">
          <div className="search-scope-dropdown" ref={scopeMenuRef}>
            <button
              type="button"
              className="search-scope-trigger"
              aria-haspopup="menu"
              aria-expanded={scopeMenuOpen}
              data-narrowed={isScopeNarrowed ? "true" : undefined}
              onClick={() => setScopeMenuOpen((open) => !open)}
            >
              {activeScopePreset === "channel" ? (
                <Hash size={13} aria-hidden="true" />
              ) : activeScopePreset === "direct" || activeScopePreset === "current_dm" ? (
                <MessageCircle size={13} aria-hidden="true" />
              ) : (
                <Globe size={13} aria-hidden="true" />
              )}
              <span>{scopeTriggerLabel}</span>
              <ChevronDown className="search-scope-chevron" size={13} aria-hidden="true" />
            </button>

            {scopeMenuOpen && (
              <div className="search-scope-menu" role="menu" aria-label="Search scope">
                <button
                  type="button"
                  role="menuitemradio"
                  aria-checked={activeScopePreset === "all"}
                  className="search-scope-option"
                  onClick={() => selectScopePreset("all")}
                >
                  <span className="search-scope-option-main">
                    <Globe size={14} aria-hidden="true" />
                    <span>
                      <strong>Everywhere</strong>
                      <small>
                        {currentSpace
                          ? `${currentSpace.name} ranked first`
                          : currentDirect
                            ? `${currentDirect.label} ranked first`
                            : "All spaces & DMs"}
                      </small>
                    </span>
                  </span>
                  {activeScopePreset === "all" && <Check size={14} aria-hidden="true" />}
                </button>

                {currentSpace && (
                  <button
                    type="button"
                    role="menuitemradio"
                    aria-checked={activeScopePreset === "space"}
                    className="search-scope-option"
                    onClick={() => selectScopePreset("space")}
                  >
                    <span className="search-scope-option-main">
                      <Search size={14} aria-hidden="true" />
                      <span>
                        <strong>{currentSpace.name}</strong>
                        <small>Only this space</small>
                      </span>
                    </span>
                    {activeScopePreset === "space" && <Check size={14} aria-hidden="true" />}
                  </button>
                )}

                {currentChannel && (
                  <button
                    type="button"
                    role="menuitemradio"
                    aria-checked={activeScopePreset === "channel"}
                    className="search-scope-option"
                    onClick={() => selectScopePreset("channel")}
                  >
                    <span className="search-scope-option-main">
                      <Hash size={14} aria-hidden="true" />
                      <span>
                        <strong>#{currentChannel.name}</strong>
                        <small>Only this channel</small>
                      </span>
                    </span>
                    {activeScopePreset === "channel" && <Check size={14} aria-hidden="true" />}
                  </button>
                )}

                {currentDirect && (
                  <button
                    type="button"
                    role="menuitemradio"
                    aria-checked={activeScopePreset === "current_dm"}
                    className="search-scope-option"
                    onClick={() => selectScopePreset("current_dm")}
                  >
                    <span className="search-scope-option-main">
                      <MessageCircle size={14} aria-hidden="true" />
                      <span>
                        <strong>{currentDirect.label}</strong>
                        <small>Only this DM</small>
                      </span>
                    </span>
                    {activeScopePreset === "current_dm" && <Check size={14} aria-hidden="true" />}
                  </button>
                )}

                <button
                  type="button"
                  role="menuitemradio"
                  aria-checked={activeScopePreset === "direct"}
                  className="search-scope-option"
                  onClick={() => selectScopePreset("direct")}
                >
                  <span className="search-scope-option-main">
                    <MessageCircle size={14} aria-hidden="true" />
                    <span>
                      <strong>Direct messages</strong>
                      <small>All 1:1 and group DMs</small>
                    </span>
                  </span>
                  {activeScopePreset === "direct" && <Check size={14} aria-hidden="true" />}
                </button>
              </div>
            )}
          </div>
        </div>

        <div className="search-segmented" role="group" aria-label="Sort results">
          {(["relevant", "newest", "oldest"] as SearchSort[]).map((mode) => (
            <button
              key={mode}
              type="button"
              aria-pressed={effectiveSort === mode}
              onClick={() => {
                setSort(mode);
                setSortTouched(true);
              }}
            >
              {mode === "relevant" ? "Relevant" : mode === "newest" ? "Newest" : "Oldest"}
            </button>
          ))}
        </div>
      </div>

      {activeFilterCount > 0 && !filtersOpen && (
        <div className="search-active-chips">
          {filters.from.map((u) => (
            <span key={`from-${u}`} className="search-chip">
              from:@{u}
              <button
                type="button"
                aria-label={`Remove from ${u}`}
                onClick={() => setFilters((f) => ({ ...f, from: f.from.filter((x) => x !== u) }))}
              >
                <X size={12} />
              </button>
            </span>
          ))}
          {filters.inChannels.map((ch) => (
            <span key={`in-${ch}`} className="search-chip">
              {formatInFilterToken(ch)}
              <button
                type="button"
                aria-label={`Remove ${ch}`}
                onClick={() => setFilters((f) => ({ ...f, inChannels: f.inChannels.filter((x) => x !== ch) }))}
              >
                <X size={12} />
              </button>
            </span>
          ))}
          {filters.has.map((tag) => (
            <span key={`has-${tag}`} className="search-chip">
              has:{tag}
              <button
                type="button"
                aria-label={`Remove has ${tag}`}
                onClick={() => setFilters((f) => ({ ...f, has: f.has.filter((x) => x !== tag) }))}
              >
                <X size={12} />
              </button>
            </span>
          ))}
          {filters.mentions.map((u) => (
            <span key={`mentions-${u}`} className="search-chip">
              mentions:@{u}
              <button
                type="button"
                aria-label={`Remove mentions ${u}`}
                onClick={() => setFilters((f) => ({ ...f, mentions: f.mentions.filter((x) => x !== u) }))}
              >
                <X size={12} />
              </button>
            </span>
          ))}
          {filters.after && (
            <span className="search-chip">
              after:{filters.after}
              <button
                type="button"
                aria-label="Remove after date"
                onClick={() => setFilters((f) => ({ ...f, after: "" }))}
              >
                <X size={12} />
              </button>
            </span>
          )}
          {filters.before && (
            <span className="search-chip">
              before:{filters.before}
              <button
                type="button"
                aria-label="Remove before date"
                onClick={() => setFilters((f) => ({ ...f, before: "" }))}
              >
                <X size={12} />
              </button>
            </span>
          )}
          {filters.authorType && (
            <span className="search-chip">
              author:{filters.authorType}
              <button
                type="button"
                aria-label="Remove author type"
                onClick={() => setFilters((f) => ({ ...f, authorType: "" }))}
              >
                <X size={12} />
              </button>
            </span>
          )}
          {filters.pinned && (
            <span className="search-chip">
              pinned:{filters.pinned}
              <button
                type="button"
                aria-label="Remove pinned filter"
                onClick={() => setFilters((f) => ({ ...f, pinned: "" }))}
              >
                <X size={12} />
              </button>
            </span>
          )}
          <button type="button" className="search-ghost-btn" onClick={clearAllFilters}>
            Clear all
          </button>
        </div>
      )}

      {filtersOpen && (
        <div className="search-filters-panel">
          <FilterMemberPicker
            id={`${listId}-from`}
            label="From"
            description="Sent by any of the selected users"
            placeholder="Search members or type @username"
            members={members}
            selected={draftFilters.from}
            value={fromInput}
            onValueChange={setFromInput}
            onAdd={(u) => addUnique("from", u)}
            onRemove={(u) => setDraftFilters((f) => ({ ...f, from: f.from.filter((x) => x !== u) }))}
          />

          {(channels.length > 0 || directs.length > 0) && (
            <FilterChannelPicker
              id={`${listId}-in`}
              channels={channels}
              directs={directs}
              currentChannel={currentChannel}
              currentDirect={currentDirect}
              selected={draftFilters.inChannels}
              onToggle={(ch) =>
                setDraftFilters((f) => ({
                  ...f,
                  inChannels: f.inChannels.includes(ch) ? f.inChannels.filter((x) => x !== ch) : [...f.inChannels, ch],
                }))
              }
              onAdd={(ch) => addUnique("inChannels", ch)}
              onRemove={(ch) => setDraftFilters((f) => ({ ...f, inChannels: f.inChannels.filter((x) => x !== ch) }))}
            />
          )}

          <div className="search-filter-group">
            <div className="search-filter-group-head">
              <strong>Has</strong>
              <span>Includes any of the selected types of data</span>
            </div>
            <div className="search-has-grid">
              {SEARCH_HAS_OPTIONS.map((opt) => (
                <button
                  key={opt.value}
                  type="button"
                  className="search-has-pill"
                  aria-pressed={draftFilters.has.includes(opt.value)}
                  onClick={() => toggleHas(opt.value)}
                >
                  {opt.label}
                </button>
              ))}
            </div>
          </div>

          <FilterMemberPicker
            id={`${listId}-mentions`}
            label="Mentions"
            description="Mentions any of the selected users"
            placeholder="Search members or type @username"
            members={members}
            selected={draftFilters.mentions}
            value={mentionInput}
            onValueChange={setMentionInput}
            onAdd={(u) => addUnique("mentions", u)}
            onRemove={(u) => setDraftFilters((f) => ({ ...f, mentions: f.mentions.filter((x) => x !== u) }))}
          />

          <div className="search-filter-group">
            <div className="search-filter-group-head">
              <strong>Date</strong>
              <span>When the message was sent</span>
            </div>
            <div className="search-filter-row">
              <input
                type="date"
                className="search-filter-input"
                aria-label="After date"
                value={draftFilters.after}
                onChange={(e) => setDraftFilters((f) => ({ ...f, after: e.target.value }))}
              />
              <input
                type="date"
                className="search-filter-input"
                aria-label="Before date"
                value={draftFilters.before}
                onChange={(e) => setDraftFilters((f) => ({ ...f, before: e.target.value }))}
              />
            </div>
            <div className="search-date-presets">
              <button
                type="button"
                onClick={() => setDraftFilters((f) => ({ ...f, after: isoDateDaysAgo(7), before: "" }))}
              >
                Last 7 days
              </button>
              <button
                type="button"
                onClick={() => setDraftFilters((f) => ({ ...f, after: isoDateDaysAgo(30), before: "" }))}
              >
                Last 30 days
              </button>
              {(draftFilters.after || draftFilters.before) && (
                <button type="button" onClick={() => setDraftFilters((f) => ({ ...f, after: "", before: "" }))}>
                  Clear dates
                </button>
              )}
            </div>
          </div>

          <div className="search-filter-row">
            <div className="search-filter-group" style={{ flex: 1 }}>
              <div className="search-filter-group-head">
                <strong>Author Type</strong>
                <span>Sent by a specific kind of author</span>
              </div>
              <div className="search-has-grid" role="group" aria-label="Author type">
                {(
                  [
                    { value: "", label: "Any" },
                    { value: "user", label: "Member" },
                    { value: "guest", label: "Guest" },
                    { value: "bot", label: "Bot" },
                  ] as { value: SearchAuthorType | ""; label: string }[]
                ).map((opt) => (
                  <button
                    key={opt.value || "any"}
                    type="button"
                    className="search-has-pill"
                    aria-pressed={draftFilters.authorType === opt.value}
                    onClick={() => setDraftFilters((f) => ({ ...f, authorType: opt.value }))}
                  >
                    {opt.label}
                  </button>
                ))}
              </div>
            </div>

            <div className="search-filter-group" style={{ flex: 1 }}>
              <div className="search-filter-group-head">
                <strong>Pinned</strong>
                <span>Whether the message is pinned</span>
              </div>
              <div className="search-has-grid" role="group" aria-label="Pinned filter">
                {(
                  [
                    { value: "", label: "Any" },
                    { value: "true", label: "Pinned" },
                    { value: "false", label: "Not pinned" },
                  ] as { value: "" | "true" | "false"; label: string }[]
                ).map((opt) => (
                  <button
                    key={opt.value || "any"}
                    type="button"
                    className="search-has-pill"
                    aria-pressed={draftFilters.pinned === opt.value}
                    onClick={() => setDraftFilters((f) => ({ ...f, pinned: opt.value }))}
                  >
                    {opt.label}
                  </button>
                ))}
              </div>
            </div>
          </div>

          <div className="search-filters-footer">
            <button type="button" className="search-ghost-btn" onClick={clearAllFilters}>
              Clear Filters
            </button>
            <div className="search-filters-actions">
              <button type="button" className="search-btn-secondary" onClick={() => setFiltersOpen(false)}>
                Cancel
              </button>
              <button type="button" className="search-btn-primary" onClick={applyDraftFilters}>
                Apply Filters
              </button>
            </div>
          </div>
        </div>
      )}

      <div className="search-body">
        {!hasSearchCriteria ? (
          <div className="search-empty">
            {history.length > 0 && (
              <section className="search-history" aria-label="Recent searches">
                <div className="search-history-head">
                  <strong>Recent searches</strong>
                  <button type="button" className="search-ghost-btn" onClick={clearAllHistory}>
                    Clear
                  </button>
                </div>
                <ul className="search-history-list">
                  {history.map((item) => {
                    const tokens = describeHistoryFilters(item.filters);
                    return (
                      <li key={item.id} className="search-history-row">
                        <button type="button" className="search-history-btn" onClick={() => applyHistoryItem(item)}>
                          <Clock size={14} aria-hidden="true" />
                          <span className="search-history-text">{item.query || tokens.join(" ")}</span>
                          {item.query && tokens.length > 0 && (
                            <span className="search-history-tokens">{tokens.join(" ")}</span>
                          )}
                          {item.scope === "all" && scope !== "all" && (
                            <span className="search-history-scope">All spaces</span>
                          )}
                          {item.scope === "direct" && scope !== "direct" && (
                            <span className="search-history-scope">DMs</span>
                          )}
                        </button>
                        <button
                          type="button"
                          className="search-history-remove"
                          aria-label={`Remove recent search ${item.query || tokens.join(" ")}`}
                          onClick={() => removeHistoryItem(item.id)}
                        >
                          <X size={13} aria-hidden="true" />
                        </button>
                      </li>
                    );
                  })}
                </ul>
              </section>
            )}

            <div className="search-state">
              <strong>Search messages, photos, videos, voice notes, and emoji</strong>
              Try a phrase, describe a photo or emoji (like &ldquo;red car&rdquo;), or type a filter:
              <div className="search-tips">
                <button type="button" onClick={() => insertQuickToken("from:")}>
                  from:
                </button>
                <button
                  type="button"
                  onClick={() => insertQuickToken(currentChannel ? `in:#${currentChannel.name} ` : "in:")}
                >
                  {currentChannel ? `in:#${currentChannel.name}` : "in:"}
                </button>
                <button type="button" onClick={() => insertQuickToken("in:dms ")}>
                  in:dms
                </button>
                <button type="button" onClick={() => insertQuickToken("has:image ")}>
                  has:image
                </button>
                <button type="button" onClick={() => insertQuickToken("has:emoji ")}>
                  has:emoji
                </button>
                <button type="button" onClick={() => insertQuickToken("has:voice ")}>
                  has:voice
                </button>
                <button type="button" onClick={() => insertQuickToken("is:pinned ")}>
                  is:pinned
                </button>
              </div>
            </div>
          </div>
        ) : isSearchPending && hits.length === 0 ? (
          <div className="search-state search-state--loading" role="status">
            <Loader2 size={16} className="search-spinner" aria-hidden="true" />
            <span>Searching…</span>
          </div>
        ) : error ? (
          <div className="search-state" role="alert">
            {error}
          </div>
        ) : hits.length === 0 ? (
          <div className="search-state" role="status">
            <strong>No matches</strong>
            {isScopeNarrowed
              ? "Try different words, switch the scope menu back to Everywhere, or clear a filter."
              : "Try different words or clear a filter."}
          </div>
        ) : (
          <>
            <ul id={listId} role="listbox" aria-label="Search results" className="search-results">
              {hits.map((hit, index) => (
                <SearchHitRow
                  key={`${hit.channelId}-${hit.message.id}`}
                  hit={hit}
                  index={index}
                  selected={index === currentIndex}
                  query={query}
                  currentSpaceId={scope === "space" ? currentSpace?.id : undefined}
                  onHover={setActiveIndex}
                  onChoose={chooseHit}
                />
              ))}
            </ul>
            {hasMore && (
              <div className="search-load-more">
                <button
                  type="button"
                  className="search-btn-secondary"
                  disabled={loadingMore}
                  onClick={() => void loadMore()}
                >
                  {loadingMore ? "Loading…" : "Load more"}
                </button>
              </div>
            )}
          </>
        )}
      </div>

      <div className="search-footer">
        <span aria-hidden="true">
          <kbd>↑</kbd> <kbd>↓</kbd> navigate · <kbd>{keyLabel(["enter"])[0]}</kbd> select · <kbd>Esc</kbd> close
        </span>
        <a className="search-footer-docs" href="/docs/search" target="_blank" rel="noreferrer">
          CaperQL guide
        </a>
      </div>
    </dialog>
  );
}

const SearchHitRow = memo(function SearchHitRow({
  hit,
  index,
  selected,
  query,
  currentSpaceId,
  onHover,
  onChoose,
}: {
  hit: SearchHit;
  index: number;
  selected: boolean;
  query: string;
  currentSpaceId?: string;
  onHover: (index: number) => void;
  onChoose: (hit: SearchHit) => void;
}) {
  const msg = hit.message;
  const attachments = msg.content.attachments ?? [];
  const visualAttachments = attachments.filter((a) => a.kind === "image" || a.kind === "video");
  const fileAttachments = attachments.filter((a) => a.kind === "file" || a.kind === "audio");
  const gif = gifThumbnail(msg.content);
  const embedThumb = visualAttachments.length === 0 && !gif ? embedThumbnail(msg.content.embeds) : null;
  const emojiThumb =
    hit.matchKind === "emoji" && hit.matchedAssetUrl
      ? { url: hit.matchedAssetUrl, title: hit.snippet || "Custom emoji" }
      : null;
  const matchLabel = formatMatchBadge(hit);
  const rawSnippet = (hit.snippet || msg.content.text || "").trim();
  const isAttachmentFilenameOnly =
    !msg.content.text.trim() && visualAttachments.some((a) => a.name.trim().toLowerCase() === rawSnippet.toLowerCase());
  const textToShow = isAttachmentFilenameOnly ? "" : rawSnippet;
  const subtleFilename = isAttachmentFilenameOnly ? rawSnippet : null;

  const showSpaceName = !!hit.spaceName && (!currentSpaceId || hit.spaceId !== currentSpaceId);
  const whereLabel = hit.spaceName
    ? showSpaceName
      ? `${hit.spaceName} / #${hit.channelName}`
      : `#${hit.channelName}`
    : `DM · ${hit.channelName}`;

  return (
    <li
      role="option"
      aria-selected={selected}
      className="search-hit"
      onMouseMove={() => !selected && onHover(index)}
      onClick={() => onChoose(hit)}
    >
      <div className="search-hit-meta">
        <span className="search-hit-where">
          <span className="search-hit-author">{msg.author.name}</span>
          <span>in</span>
          <span className="search-hit-channel">{whereLabel}</span>
          {matchLabel && <span className="search-hit-badge">{matchLabel}</span>}
        </span>
        <span className="search-hit-meta-right">
          <time dateTime={msg.createdAt}>{formatHitTime(msg.createdAt)}</time>
          <ArrowRight className="search-hit-open" size={14} aria-hidden="true" />
        </span>
      </div>

      {textToShow && <p className="search-hit-snippet">{renderHighlighted(textToShow, query)}</p>}

      {(visualAttachments.length > 0 || fileAttachments.length > 0 || gif || embedThumb || emojiThumb) && (
        <div className="search-hit-media">
          {emojiThumb && (
            <div className="search-hit-thumb search-hit-thumb--emoji" data-matched="true">
              <img src={emojiThumb.url} alt={emojiThumb.title} loading="lazy" decoding="async" />
            </div>
          )}
          {visualAttachments.slice(0, 4).map((att) => {
            const src = att.previewUrl ?? att.url;
            if (!src) return null;
            return (
              <div
                key={att.id}
                className="search-hit-thumb"
                data-matched={hit.matchedAssetId === att.id ? "true" : undefined}
              >
                <img src={src} alt={att.name} loading="lazy" decoding="async" />
              </div>
            );
          })}
          {gif && (
            <div className="search-hit-thumb">
              <img src={gif.url} alt={gif.title} loading="lazy" decoding="async" />
            </div>
          )}
          {embedThumb && (
            <div className="search-hit-thumb">
              <img src={embedThumb.url} alt={embedThumb.title} loading="lazy" decoding="async" />
            </div>
          )}
          {fileAttachments.slice(0, 3).map((att) => (
            <span
              key={att.id}
              className="search-hit-file"
              data-matched={hit.matchedAssetId === att.id ? "true" : undefined}
            >
              {att.voice ? <Mic size={13} aria-hidden="true" /> : <FileText size={13} aria-hidden="true" />}
              {att.voice ? "Voice message" : att.name}
            </span>
          ))}
        </div>
      )}

      {subtleFilename && <span className="search-hit-filename">{subtleFilename}</span>}
    </li>
  );
});
