import { Fragment, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { FileText, Mic, Search, SlidersHorizontal, X } from "lucide-react";
import { useBackdropDismiss } from "../components/dialogBackdrop";
import { dialogKeyDown } from "../components/dialogKeyboard";
import type { Channel, Member } from "./client";
import {
  countActiveFilters,
  EMPTY_SEARCH_FILTERS,
  searchMessages,
  type SearchAuthorType,
  type SearchFilters,
  type SearchHasFilter,
  type SearchHit,
  type SearchScope,
  type SearchSort,
} from "./search";
import { keyLabel } from "./shortcuts";
import "./search.css";

interface SearchDialogProps {
  currentSpace?: { id: string; name: string };
  inDirect?: boolean;
  channels: Channel[];
  members: Member[];
  onClose: () => void;
  onOpenHit: (hit: SearchHit) => void;
}

const HAS_OPTIONS: { value: SearchHasFilter; label: string }[] = [
  { value: "image", label: "Image" },
  { value: "video", label: "Video" },
  { value: "voice", label: "Voice note" },
  { value: "audio", label: "Audio" },
  { value: "file", label: "File / PDF" },
  { value: "gif", label: "GIF" },
  { value: "link", label: "Link" },
  { value: "embed", label: "Embed" },
  { value: "reaction", label: "Reaction" },
  { value: "pin", label: "Pinned" },
];

const MATCH_KIND_LABELS: Record<string, string> = {
  image: "Photo match",
  video: "Video match",
  transcript: "Voice transcript",
  document: "Document match",
  embed_image: "Link image",
};

function gifPreview(gif: unknown): { url: string; title: string } | null {
  if (!gif || typeof gif !== "object") return null;
  const g = gif as Record<string, unknown>;
  const url =
    typeof g.previewUrl === "string" && g.previewUrl ? g.previewUrl : typeof g.url === "string" && g.url ? g.url : null;
  if (!url) return null;
  return { url, title: typeof g.title === "string" && g.title ? g.title : "GIF" };
}

function isoDateDaysAgo(days: number): string {
  const date = new Date(Date.now() - days * 86_400_000);
  return date.toISOString().slice(0, 10);
}

function formatHitTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  const now = new Date();
  const sameYear = date.getFullYear() === now.getFullYear();
  return date.toLocaleDateString(undefined, {
    month: "short",
    day: "numeric",
    ...(sameYear ? {} : { year: "numeric" }),
  });
}

function renderHighlighted(text: string, query: string) {
  const terms = query
    .split(/\s+/)
    .map((t) => t.replace(/^"|"$/g, "").trim())
    .filter((t) => t.length >= 2 && !t.includes(":"));
  if (!terms.length) return text;
  const escaped = terms.map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  const regex = new RegExp(`(${escaped.join("|")})`, "gi");
  const parts = text.split(regex);
  return parts.map((part, index) =>
    index % 2 === 1 ? <mark key={index}>{part}</mark> : <Fragment key={index}>{part}</Fragment>,
  );
}

export function SearchDialog({ currentSpace, inDirect, channels, members, onClose, onOpenHit }: SearchDialogProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const listId = useId();
  const backdrop = useBackdropDismiss(onClose);

  const initialScope: SearchScope = inDirect ? "direct" : currentSpace ? "space" : "all";
  const [scope, setScope] = useState<SearchScope>(initialScope);
  const [sort, setSort] = useState<SearchSort>("relevant");
  const [sortTouched, setSortTouched] = useState(false);
  const [query, setQuery] = useState("");
  const [filters, setFilters] = useState<SearchFilters>(EMPTY_SEARCH_FILTERS);
  const [draftFilters, setDraftFilters] = useState<SearchFilters>(EMPTY_SEARCH_FILTERS);
  const [filtersOpen, setFiltersOpen] = useState(false);
  const [fromInput, setFromInput] = useState("");
  const [mentionInput, setMentionInput] = useState("");

  const [hits, setHits] = useState<SearchHit[]>([]);
  const [hasMore, setHasMore] = useState(false);
  const [nextOffset, setNextOffset] = useState<number | null>(null);
  const [loading, setLoading] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [activeIndex, setActiveIndex] = useState(0);

  const activeFilterCount = useMemo(() => countActiveFilters(filters), [filters]);
  const hasSearchCriteria = query.trim().length > 0 || activeFilterCount > 0;
  const effectiveSort: SearchSort = sortTouched ? sort : query.trim() ? "relevant" : "newest";

  useLayoutEffect(() => {
    const dialog = dialogRef.current!;
    const opener = document.activeElement as HTMLElement | null;
    dialog.showModal();
    inputRef.current?.focus();
    return () => {
      dialog.close();
      if (opener?.isConnected) opener.focus({ preventScroll: true });
    };
  }, []);

  useEffect(() => {
    if (!hasSearchCriteria) {
      setHits([]);
      setHasMore(false);
      setNextOffset(null);
      setError(null);
      setLoading(false);
      return;
    }

    const controller = new AbortController();
    const timer = window.setTimeout(async () => {
      setLoading(true);
      setError(null);
      try {
        const res = await searchMessages(
          {
            q: query,
            scope,
            spaceId: scope === "space" ? currentSpace?.id : undefined,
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
        setActiveIndex(0);
      } catch (err) {
        if (controller.signal.aborted) return;
        setError(err instanceof Error ? err.message : "Couldn’t run search. Try again.");
      } finally {
        if (!controller.signal.aborted) setLoading(false);
      }
    }, 220);

    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [query, scope, currentSpace?.id, filters, effectiveSort, hasSearchCriteria]);

  const loadMore = async () => {
    if (!hasMore || nextOffset === null || loadingMore) return;
    setLoadingMore(true);
    try {
      const res = await searchMessages({
        q: query,
        scope,
        spaceId: scope === "space" ? currentSpace?.id : undefined,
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
    const cleaned = value.trim().replace(/^[@#]/, "");
    if (!cleaned) return;
    setDraftFilters((prev) => ({
      ...prev,
      [field]: prev[field].includes(cleaned) ? prev[field] : [...prev[field], cleaned],
    }));
  };

  const chooseHit = (hit: SearchHit | undefined) => {
    if (!hit) return;
    onClose();
    onOpenHit(hit);
  };

  const currentIndex = Math.min(activeIndex, Math.max(0, hits.length - 1));

  return (
    <dialog
      ref={dialogRef}
      className="search-dialog"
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
        <div className="search-input-wrap">
          <Search aria-hidden="true" />
          <label className="sr-only" htmlFor={`${listId}-input`}>
            Search messages, photos, transcripts, and files
          </label>
          <input
            id={`${listId}-input`}
            ref={inputRef}
            type="text"
            autoComplete="off"
            spellCheck={false}
            placeholder={
              scope === "space" && currentSpace
                ? `Search ${currentSpace.name} — words, photos, voice notes, files`
                : scope === "direct"
                  ? "Search direct messages — words, photos, voice notes, files"
                  : "Search all spaces & DMs — words, photos, voice notes, files"
            }
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing) return;
              if (event.key === "ArrowDown" && hits.length > 0) {
                event.preventDefault();
                setActiveIndex((i) => (i + 1) % hits.length);
              } else if (event.key === "ArrowUp" && hits.length > 0) {
                event.preventDefault();
                setActiveIndex((i) => (i - 1 + hits.length) % hits.length);
              } else if (event.key === "Enter" && !filtersOpen && hits.length > 0) {
                event.preventDefault();
                chooseHit(hits[currentIndex]);
              }
            }}
          />
          {query && (
            <button
              type="button"
              className="search-clear-btn"
              aria-label="Clear search"
              onClick={() => {
                setQuery("");
                inputRef.current?.focus();
              }}
            >
              <X size={15} aria-hidden="true" />
            </button>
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
          Filters
          {activeFilterCount > 0 && <span className="search-filter-count">{activeFilterCount}</span>}
        </button>
        <button type="button" className="search-close-btn" aria-label="Close search" onClick={onClose}>
          <X size={18} aria-hidden="true" />
        </button>
      </div>

      <div className="search-controls">
        <div className="search-segmented" role="group" aria-label="Search scope">
          {currentSpace && (
            <button type="button" aria-pressed={scope === "space"} onClick={() => setScope("space")}>
              {currentSpace.name}
            </button>
          )}
          <button type="button" aria-pressed={scope === "all"} onClick={() => setScope("all")}>
            All spaces &amp; DMs
          </button>
          <button type="button" aria-pressed={scope === "direct"} onClick={() => setScope("direct")}>
            Direct messages
          </button>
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
              from:{u}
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
              in:#{ch}
              <button
                type="button"
                aria-label={`Remove channel ${ch}`}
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
              mentions:{u}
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
          <button type="button" className="search-link-btn" onClick={clearAllFilters}>
            Clear all
          </button>
        </div>
      )}

      {filtersOpen && (
        <div className="search-filters-panel">
          <div className="search-filter-group">
            <div className="search-filter-group-head">
              <label htmlFor={`${listId}-from`}>From</label>
              <span>Sent by any of the selected users (@username or name)</span>
            </div>
            <div className="search-filter-row">
              <input
                id={`${listId}-from`}
                className="search-filter-input"
                type="text"
                placeholder="ex. joswayski"
                value={fromInput}
                onChange={(e) => setFromInput(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    addUnique("from", fromInput);
                    setFromInput("");
                  }
                }}
              />
              {members.length > 0 && (
                <select
                  className="search-filter-select"
                  aria-label="Pick a member for From"
                  value=""
                  onChange={(e) => {
                    if (e.target.value) addUnique("from", e.target.value);
                  }}
                >
                  <option value="">Pick a member…</option>
                  {members.map((m) => (
                    <option key={m.id} value={m.username}>
                      {m.displayName} (@{m.username})
                    </option>
                  ))}
                </select>
              )}
            </div>
            {draftFilters.from.length > 0 && (
              <div className="search-has-grid">
                {draftFilters.from.map((u) => (
                  <span key={u} className="search-chip">
                    @{u}
                    <button
                      type="button"
                      aria-label={`Remove ${u}`}
                      onClick={() => setDraftFilters((f) => ({ ...f, from: f.from.filter((x) => x !== u) }))}
                    >
                      <X size={12} />
                    </button>
                  </span>
                ))}
              </div>
            )}
          </div>

          {channels.length > 0 && scope !== "direct" && (
            <div className="search-filter-group">
              <div className="search-filter-group-head">
                <label htmlFor={`${listId}-in`}>In</label>
                <span>Sent in any of the selected channels</span>
              </div>
              <select
                id={`${listId}-in`}
                className="search-filter-select"
                value=""
                onChange={(e) => {
                  if (e.target.value) addUnique("inChannels", e.target.value);
                }}
              >
                <option value="">Pick a channel…</option>
                {channels.map((ch) => (
                  <option key={ch.id} value={ch.name}>
                    #{ch.name}
                  </option>
                ))}
              </select>
              {draftFilters.inChannels.length > 0 && (
                <div className="search-has-grid">
                  {draftFilters.inChannels.map((ch) => (
                    <span key={ch} className="search-chip">
                      #{ch}
                      <button
                        type="button"
                        aria-label={`Remove channel ${ch}`}
                        onClick={() =>
                          setDraftFilters((f) => ({ ...f, inChannels: f.inChannels.filter((x) => x !== ch) }))
                        }
                      >
                        <X size={12} />
                      </button>
                    </span>
                  ))}
                </div>
              )}
            </div>
          )}

          <div className="search-filter-group">
            <div className="search-filter-group-head">
              <strong>Has</strong>
              <span>Includes any of the selected types of data</span>
            </div>
            <div className="search-has-grid">
              {HAS_OPTIONS.map((opt) => (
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

          <div className="search-filter-group">
            <div className="search-filter-group-head">
              <label htmlFor={`${listId}-mentions`}>Mentions</label>
              <span>Mentions any of the selected users</span>
            </div>
            <div className="search-filter-row">
              <input
                id={`${listId}-mentions`}
                className="search-filter-input"
                type="text"
                placeholder="ex. joswayski"
                value={mentionInput}
                onChange={(e) => setMentionInput(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    addUnique("mentions", mentionInput);
                    setMentionInput("");
                  }
                }}
              />
              {members.length > 0 && (
                <select
                  className="search-filter-select"
                  aria-label="Pick a member for Mentions"
                  value=""
                  onChange={(e) => {
                    if (e.target.value) addUnique("mentions", e.target.value);
                  }}
                >
                  <option value="">Pick a member…</option>
                  {members.map((m) => (
                    <option key={m.id} value={m.username}>
                      {m.displayName} (@{m.username})
                    </option>
                  ))}
                </select>
              )}
            </div>
            {draftFilters.mentions.length > 0 && (
              <div className="search-has-grid">
                {draftFilters.mentions.map((u) => (
                  <span key={u} className="search-chip">
                    @{u}
                    <button
                      type="button"
                      aria-label={`Remove mention ${u}`}
                      onClick={() => setDraftFilters((f) => ({ ...f, mentions: f.mentions.filter((x) => x !== u) }))}
                    >
                      <X size={12} />
                    </button>
                  </span>
                ))}
              </div>
            )}
          </div>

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
                <label htmlFor={`${listId}-author-type`}>Author Type</label>
                <span>Sent by a specific kind of author</span>
              </div>
              <select
                id={`${listId}-author-type`}
                className="search-filter-select"
                value={draftFilters.authorType}
                onChange={(e) =>
                  setDraftFilters((f) => ({ ...f, authorType: e.target.value as SearchAuthorType | "" }))
                }
              >
                <option value="">Any author</option>
                <option value="user">Member</option>
                <option value="guest">Guest</option>
                <option value="bot">Bot</option>
              </select>
            </div>

            <div className="search-filter-group" style={{ flex: 1 }}>
              <div className="search-filter-group-head">
                <label htmlFor={`${listId}-pinned`}>Pinned</label>
                <span>Whether the message is pinned</span>
              </div>
              <select
                id={`${listId}-pinned`}
                className="search-filter-select"
                value={draftFilters.pinned}
                onChange={(e) => setDraftFilters((f) => ({ ...f, pinned: e.target.value as "" | "true" | "false" }))}
              >
                <option value="">Any</option>
                <option value="true">Pinned only</option>
                <option value="false">Not pinned</option>
              </select>
            </div>
          </div>

          <div className="search-filters-footer">
            <button type="button" className="search-link-btn" onClick={clearAllFilters}>
              Clear Filters
            </button>
            <div className="search-filters-actions">
              <button type="button" className="secondary" onClick={() => setFiltersOpen(false)}>
                Cancel
              </button>
              <button type="button" className="primary" onClick={applyDraftFilters}>
                Apply Filters
              </button>
            </div>
          </div>
        </div>
      )}

      <div className="search-body">
        {!hasSearchCriteria ? (
          <div className="search-state">
            <strong>Search messages, photos, voice notes, and files</strong>
            Try a phrase, describe a photo (like &ldquo;red car&rdquo;), or filter by person, channel, or type.
            <div className="search-tips">
              {["has:image", "has:voice", "has:file", "is:pinned"].map((example) => (
                <button key={example} type="button" onClick={() => setQuery(example)}>
                  {example}
                </button>
              ))}
            </div>
          </div>
        ) : loading && hits.length === 0 ? (
          <div className="search-state" role="status">
            Searching…
          </div>
        ) : error ? (
          <div className="search-state" role="alert">
            {error}
          </div>
        ) : hits.length === 0 ? (
          <div className="search-state" role="status">
            <strong>No matches</strong>
            Try different words, broaden the scope to All spaces &amp; DMs, or clear a filter.
          </div>
        ) : (
          <>
            <ul id={listId} role="listbox" aria-label="Search results" className="search-results">
              {hits.map((hit, index) => {
                const msg = hit.message;
                const attachments = msg.content.attachments ?? [];
                const visualAttachments = attachments.filter((a) => a.kind === "image" || a.kind === "video");
                const fileAttachments = attachments.filter((a) => a.kind === "file" || a.kind === "audio");
                const gif = gifPreview(msg.content.gif);
                const matchLabel = MATCH_KIND_LABELS[hit.matchKind];
                const textToShow = hit.snippet || msg.content.text;

                return (
                  <li
                    key={`${hit.channelId}-${msg.id}`}
                    role="option"
                    aria-selected={index === currentIndex}
                    className="search-hit"
                    onMouseMove={() => index !== currentIndex && setActiveIndex(index)}
                    onClick={() => chooseHit(hit)}
                  >
                    <div className="search-hit-meta">
                      <span className="search-hit-where">
                        <span className="search-hit-author">{msg.author.name}</span>
                        <span>in</span>
                        <span>{hit.spaceName ? `${hit.spaceName} / #${hit.channelName}` : hit.channelName}</span>
                        {matchLabel && <span className="search-hit-badge">{matchLabel}</span>}
                      </span>
                      <time dateTime={msg.createdAt}>{formatHitTime(msg.createdAt)}</time>
                    </div>

                    {textToShow && <p className="search-hit-snippet">{renderHighlighted(textToShow, query)}</p>}

                    {(visualAttachments.length > 0 || fileAttachments.length > 0 || gif) && (
                      <div className="search-hit-media">
                        {visualAttachments.slice(0, 4).map((att) => {
                          const src = att.previewUrl ?? att.url;
                          if (!src) return null;
                          return (
                            <div
                              key={att.id}
                              className="search-hit-thumb"
                              data-matched={hit.matchedAssetId === att.id ? "true" : undefined}
                            >
                              <img src={src} alt={att.name} loading="lazy" />
                            </div>
                          );
                        })}
                        {gif && (
                          <div className="search-hit-thumb">
                            <img src={gif.url} alt={gif.title} loading="lazy" />
                          </div>
                        )}
                        {fileAttachments.slice(0, 3).map((att) => (
                          <span
                            key={att.id}
                            className="search-hit-file"
                            data-matched={hit.matchedAssetId === att.id ? "true" : undefined}
                          >
                            {att.voice ? (
                              <Mic size={13} aria-hidden="true" />
                            ) : (
                              <FileText size={13} aria-hidden="true" />
                            )}
                            {att.voice ? "Voice message" : att.name}
                          </span>
                        ))}
                      </div>
                    )}
                  </li>
                );
              })}
            </ul>
            {hasMore && (
              <div className="search-load-more">
                <button type="button" className="secondary" disabled={loadingMore} onClick={() => void loadMore()}>
                  {loadingMore ? "Loading…" : "Load more"}
                </button>
              </div>
            )}
          </>
        )}
      </div>

      <div className="search-footer" aria-hidden="true">
        <span>
          <kbd>↑</kbd> <kbd>↓</kbd> navigate · <kbd>{keyLabel(["enter"])[0]}</kbd> jump to message · <kbd>Esc</kbd>{" "}
          close
        </span>
        <span>Supports from:@user, in:#channel, has:image, has:voice</span>
      </div>
    </dialog>
  );
}
