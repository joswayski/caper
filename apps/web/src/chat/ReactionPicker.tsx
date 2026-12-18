import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Flag, Hash, Lightbulb, PawPrint, Plane, Plus, Search, Smile, Trophy, Utensils, X } from "lucide-react";
import { VirtuosoGrid, type VirtuosoGridHandle } from "react-virtuoso";
import english from "emoji-picker-react/dist/data/emojis-en";
import { emojiAsset, emojiNames, preloadEmojiImages } from "./emoji.ts";
import emojiLabels from "./emoji-labels.json";
import SpaceIcon from "../components/SpaceIcon.tsx";
import ReactionEmoji from "./ReactionEmoji.tsx";
import {
  creatableEmojiSpaces,
  customKey,
  loadEmojiSpaces,
  requestAddEmoji,
  usableEmojiSpaces,
  useEmojiSpaces,
  type CustomEmoji,
} from "./custom-emoji.ts";
import { searchCustomEmojis } from "../spaces/search.ts";

const categories = [
  { category: "smileys_people", name: "Smileys & people", Icon: Smile },
  { category: "animals_nature", name: "Animals & nature", Icon: PawPrint },
  { category: "food_drink", name: "Food & drink", Icon: Utensils },
  { category: "travel_places", name: "Travel & places", Icon: Plane },
  { category: "activities", name: "Activities", Icon: Trophy },
  { category: "objects", name: "Objects", Icon: Lightbulb },
  { category: "symbols", name: "Symbols", Icon: Hash },
  { category: "flags", name: "Flags", Icon: Flag },
];
interface StandardChoice {
  category: string;
  categorySearch: string;
  code: string;
  emoji: string;
  name: string;
  keywords: string;
}

let cachedCatalog: { choices: StandardChoice[]; byCategory: Map<string, StandardChoice[]> } | undefined;

function getEmojiCatalog() {
  if (cachedCatalog) return cachedCatalog;
  const choices: StandardChoice[] = Object.entries(english.emojis).flatMap(([category, entries]) =>
    entries
      .filter((entry) => Number(entry.a) <= 15)
      .map((entry) => {
        const names = emojiNames(entry.n, (emojiLabels as Record<string, string>)[entry.u]);
        return {
          category,
          categorySearch: category.replaceAll("_", " "),
          code: entry.u,
          emoji: String.fromCodePoint(...entry.u.split("-").map((point) => Number.parseInt(point, 16))),
          name: names[names.length - 1],
          keywords: names.join(" ").toLowerCase(),
        };
      }),
  );
  const byCategory = new Map<string, StandardChoice[]>();
  for (const entry of choices) {
    let list = byCategory.get(entry.category);
    if (!list) {
      list = [];
      byCategory.set(entry.category, list);
    }
    list.push(entry);
  }
  cachedCatalog = { choices, byCategory };
  return cachedCatalog;
}

type Choice =
  | StandardChoice
  | { category: string; code?: undefined; emoji: string; name: string; keywords: string; custom: CustomEmoji };

export default function ReactionPicker({
  onSelect,
  onClose,
  autoFocus = true,
  custom = false,
  spaceId,
}: {
  onSelect: (emoji: string) => void;
  /** When set, shows the compact close button beside the search bar instead of a separate title bar. */
  onClose?: () => void;
  autoFocus?: boolean;
  /** Reactions: also offer your spaces' custom emoji, and Add emoji. Message text stays standard. */
  custom?: boolean;
  /** The message's space: Add emoji adds there when you may, else to the space whose emoji show. */
  spaceId?: string;
}) {
  const [category, setCategory] = useState(categories[0].category);
  const [query, setQuery] = useState("");
  const gridRef = useRef<VirtuosoGridHandle>(null);
  const spaces = useEmojiSpaces();
  // Show the last list at once and refresh it each time a picker opens.
  useEffect(() => {
    if (custom) void loadEmojiSpaces().catch(() => {});
  }, [custom]);
  const withEmoji = useMemo(() => (custom ? usableEmojiSpaces(spaces, spaceId) : []), [custom, spaces, spaceId]);
  const creatable = useMemo(() => (custom ? creatableEmojiSpaces(spaces, spaceId) : []), [custom, spaces, spaceId]);
  const canAdd = creatable.length > 0;
  const customChoices = useMemo<Choice[]>(
    () =>
      withEmoji.flatMap((space) =>
        space.emojis.map((emoji) => ({
          category: `space:${space.id}`,
          emoji: customKey(emoji.id),
          name: emoji.name,
          keywords: emoji.name.replaceAll("_", " ") + " " + emoji.name,
          custom: emoji,
        })),
      ),
    [withEmoji],
  );
  const term = query.trim().toLowerCase();
  const [semanticCustomIds, setSemanticCustomIds] = useState<string[]>([]);
  const customById = useMemo(() => {
    const map = new Map<string, Choice>();
    for (const entry of customChoices) {
      if ("custom" in entry) map.set(entry.custom.id, entry);
    }
    return map;
  }, [customChoices]);
  useEffect(() => {
    if (!custom || customChoices.length === 0 || term.length < 2) {
      setSemanticCustomIds([]);
      return;
    }
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      void searchCustomEmojis(term, spaceId, controller.signal)
        .then((hits) => {
          if (!controller.signal.aborted) {
            setSemanticCustomIds(hits.map((h) => h.id));
          }
        })
        .catch(() => {
          if (!controller.signal.aborted) setSemanticCustomIds([]);
        });
    }, 200);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [custom, customChoices.length, term, spaceId]);
  const space = withEmoji.find((item) => `space:${item.id}` === category);
  // A space whose emoji were all removed falls back to the first category.
  const current = space || categories.some((item) => item.category === category) ? category : categories[0].category;
  const shown = useMemo<readonly Choice[]>(() => {
    if (term) {
      const matched: Choice[] = [];
      const seenCustom = new Set<string>();
      for (const entry of customChoices) {
        if (entry.keywords.includes(term)) {
          matched.push(entry);
          if ("custom" in entry) seenCustom.add(entry.custom.id);
        }
      }
      for (const id of semanticCustomIds) {
        if (seenCustom.has(id)) continue;
        const entry = customById.get(id);
        if (entry) {
          matched.push(entry);
          seenCustom.add(id);
        }
      }
      const { choices } = getEmojiCatalog();
      for (const entry of choices) {
        if (entry.keywords.includes(term) || entry.categorySearch.includes(term)) matched.push(entry);
      }
      return matched;
    }
    if (current.startsWith("space:")) return customChoices.filter((entry) => entry.category === current);
    return getEmojiCatalog().byCategory.get(current) ?? [];
  }, [term, current, customChoices, semanticCustomIds, customById]);
  useEffect(() => {
    gridRef.current?.scrollToIndex(0);
  }, [current, term]);
  const renderChoice = useCallback(
    (_index: number, entry: Choice) =>
      "custom" in entry ? (
        <button
          type="button"
          data-custom={entry.custom.id}
          aria-label={`:${entry.name}:`}
          title={`:${entry.name}:`}
          onClick={() => onSelect(entry.emoji)}
        >
          <ReactionEmoji emoji={entry.emoji} custom={entry.custom} size={26} />
        </button>
      ) : (
        <button
          type="button"
          data-unified={entry.code}
          aria-label={entry.name}
          title={entry.name}
          onClick={() => onSelect(entry.emoji)}
        >
          <img src={emojiAsset(entry.code)} alt={entry.name} width={26} height={26} loading="eager" decoding="async" />
        </button>
      ),
    [onSelect],
  );
  const openAddEmoji = useCallback(() => {
    requestAddEmoji(
      creatable.find((item) => item.id === spaceId)?.id ??
        (space?.canCreate ? space.id : creatable.length === 1 ? creatable[0].id : undefined),
    );
  }, [creatable, spaceId, space]);
  const label = term ? "Search results" : (space?.name ?? categories.find((item) => item.category === current)!.name);
  // A single grid owns visibility. Category jumps must not depend on a second
  // IntersectionObserver deciding whether an otherwise visible section exists.
  return (
    <div className="chat-emoji-picker">
      <div className="chat-emoji-search-bar">
        <div className="chat-emoji-search">
          <Search size={16} aria-hidden="true" />
          <input
            aria-label="Search emoji"
            placeholder="Search emoji"
            autoFocus={autoFocus}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
          />
          {query && (
            <button
              type="button"
              className="chat-emoji-search-clear"
              aria-label="Clear search"
              title="Clear search"
              onClick={() => setQuery("")}
            >
              <X size={13} />
            </button>
          )}
        </div>
        {onClose && (
          <button
            type="button"
            className="chat-emoji-close"
            aria-label="Close emoji picker"
            title="Close"
            onClick={onClose}
          >
            <X size={15} />
          </button>
        )}
      </div>
      <div className="chat-emoji-canvas">
        <div className="chat-emoji-section-header">
          <strong className="chat-emoji-category-label">{label}</strong>
          {canAdd && !term && space && (
            <button type="button" className="chat-emoji-inline-add" onClick={openAddEmoji}>
              <Plus size={13} aria-hidden="true" />
              Add emoji
            </button>
          )}
        </div>
        <span className={shown.length ? "sr-only" : "chat-emoji-empty"} role="status">
          {shown.length ? `${shown.length} emoji` : "No results. Try another search."}
        </span>
        {!shown.length && canAdd && (
          <div className="chat-emoji-empty-actions">
            <button type="button" className="chat-emoji-inline-add" onClick={openAddEmoji}>
              <Plus size={13} aria-hidden="true" />
              Add emoji
            </button>
          </div>
        )}
        {!!shown.length && (
          <VirtuosoGrid
            ref={gridRef}
            className="chat-emoji-grid"
            data={shown}
            increaseViewportBy={80}
            listClassName="chat-emoji-grid-list"
            itemClassName="chat-emoji-grid-item"
            itemContent={renderChoice}
          />
        )}
      </div>
      <div className="chat-emoji-dock">
        <div className="chat-emoji-categories" role="group" aria-label="Emoji categories">
          {categories.map(({ category: id, name, Icon }) => (
            <button
              key={id}
              type="button"
              data-category={id}
              aria-label={name}
              aria-pressed={!term && current === id}
              title={name}
              onPointerEnter={() => void preloadEmojiImages(id)}
              onFocus={() => void preloadEmojiImages(id)}
              onClick={() => {
                setCategory(id);
                setQuery("");
                void preloadEmojiImages(id);
              }}
            >
              <Icon size={16} strokeWidth={1.8} aria-hidden="true" />
            </button>
          ))}
          {withEmoji.length > 0 && <span className="chat-emoji-rail-divider" aria-hidden="true" />}
          {withEmoji.map((item) => (
            <button
              key={item.id}
              type="button"
              data-space={item.id}
              aria-label={item.name}
              aria-pressed={!term && current === `space:${item.id}`}
              title={item.name}
              onClick={() => {
                setCategory(`space:${item.id}`);
                setQuery("");
              }}
            >
              <span className="chat-emoji-space-tile">
                <SpaceIcon space={item} />
              </span>
            </button>
          ))}
        </div>
        {canAdd && (
          <button
            type="button"
            className="chat-emoji-add-tab"
            aria-label="Add emoji"
            title="Add emoji"
            onClick={openAddEmoji}
          >
            <Plus size={16} aria-hidden="true" />
          </button>
        )}
      </div>
    </div>
  );
}
