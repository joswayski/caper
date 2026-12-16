// Custom emoji: images a space's members uploaded and named, used as
// reactions. A reaction stores `custom:{id}`; snapshots carry
// `custom: {id, name, emojiAsset, emojiUrl}` so any reader can draw it.
// The picker's catalog (`GET /api/emojis`) is kept here, shared by every
// picker and by optimistic reactions that start a new group.
import { useSyncExternalStore } from "react";
import { pictureUrl } from "../account/pictures.ts";

export interface CustomEmoji {
  id: string;
  name: string;
  /** Stable image ID: the display cache key. */
  emojiAsset: string;
  /** Signed CDN URL for `emojiAsset`, re-signed daily. */
  emojiUrl?: string;
}

/** One of your spaces in the picker: its emoji, sharing setting, and whether you may add more. */
export interface EmojiSpace {
  id: string;
  name: string;
  iconAsset?: string;
  iconUrl?: string;
  canCreate: boolean;
  emojiSharing: boolean;
  emojis: CustomEmoji[];
}

export const CUSTOM_PREFIX = "custom:";
export const customKey = (id: string) => `${CUSTOM_PREFIX}${id}`;
export const isCustomKey = (emoji: string) => emoji.startsWith(CUSTOM_PREFIX);
/** Uploads are prepared to fit these (see emoji-upload.ts); the API refuses more. */
export const EMOJI_MAX_BYTES = 256 * 1024;
export const EMOJI_MAX_EDGE = 256;
export const EMOJI_EDGE = 128;

export function isCustomEmoji(value: unknown): value is CustomEmoji {
  if (!value || typeof value !== "object") return false;
  const emoji = value as Partial<CustomEmoji>;
  return (
    typeof emoji.id === "string" &&
    !!emoji.id &&
    typeof emoji.name === "string" &&
    typeof emoji.emojiAsset === "string" &&
    !!emoji.emojiAsset &&
    (emoji.emojiUrl === undefined || typeof emoji.emojiUrl === "string")
  );
}

function parseEmojiSpace(value: unknown): EmojiSpace | undefined {
  if (!value || typeof value !== "object") return undefined;
  const space = value as Partial<EmojiSpace>;
  if (
    typeof space.id !== "string" ||
    typeof space.name !== "string" ||
    typeof space.canCreate !== "boolean" ||
    !Array.isArray(space.emojis) ||
    !space.emojis.every(isCustomEmoji)
  ) {
    return undefined;
  }
  return {
    id: space.id,
    name: space.name,
    iconAsset: typeof space.iconAsset === "string" ? space.iconAsset : undefined,
    iconUrl: typeof space.iconUrl === "string" ? space.iconUrl : undefined,
    canCreate: space.canCreate,
    emojiSharing: space.emojiSharing === true,
    emojis: space.emojis,
  };
}

/** Spaces whose emoji can be used to start a new reaction in `spaceId` (or a DM when undefined). */
export function usableEmojiSpaces(catalog: EmojiSpace[] | undefined, spaceId?: string): EmojiSpace[] {
  return (catalog ?? []).filter(
    (space) => space.emojis.length > 0 && (space.emojiSharing || (spaceId !== undefined && space.id === spaceId)),
  );
}

/** Spaces you can add an emoji to from a reaction picker in `spaceId` (or a DM when undefined). */
export function creatableEmojiSpaces(catalog: EmojiSpace[] | undefined, spaceId?: string): EmojiSpace[] {
  return (catalog ?? []).filter(
    (space) => space.canCreate && (space.emojiSharing || (spaceId !== undefined && space.id === spaceId)),
  );
}

/** What a picker, label or screen reader calls a reaction: `:name:` for a custom emoji. */
export function reactionLabel(emoji: string, custom?: CustomEmoji) {
  if (!isCustomKey(emoji)) return emoji;
  return `:${(custom ?? knownCustomEmoji(emoji))?.name ?? "custom emoji"}:`;
}

/** `party_parrot` from `Party Parrot!.gif`; empty when nothing usable is left. */
export function suggestedEmojiName(filename: string) {
  return filename
    .replace(/\.[^.]*$/, "")
    .toLowerCase()
    .replace(/[^a-z0-9_]+/g, "_")
    .replace(/^_+|_+$/g, "")
    .slice(0, 32);
}

/**
 * A name as typed, like `normalizeChannelName`: lowercased, each run of white
 * space or dashes one underscore, then only letters, digits and single
 * underscores, without a leading underscore (a trailing one stays while
 * typing), at most 32.
 */
export function typedEmojiName(value: string) {
  return value
    .toLowerCase()
    .replace(/[\s-]+/g, "_")
    .replace(/[^a-z0-9_]/g, "")
    .replace(/_+/g, "_")
    .replace(/^_/, "")
    .slice(0, 32);
}

/** An emoji name field's `typedEmojiName`, keeping the caret after the same typed text. */
export function typedEmojiNameInput(input: HTMLInputElement) {
  const caret = typedEmojiName(input.value.slice(0, input.selectionStart ?? input.value.length)).length;
  requestAnimationFrame(() => input.setSelectionRange(caret, caret));
  return typedEmojiName(input.value);
}

/** The name to send: trimmed, without the colons or underscores around it, lowercased. */
export function normalizedEmojiName(value: string) {
  return value
    .trim()
    .replace(/^[:_]+|[:_]+$/g, "")
    .toLowerCase();
}
export const validEmojiName = (name: string) => /^[a-z0-9_]{2,32}$/.test(name);

// ---- Catalog ---------------------------------------------------------------

let spaces: EmojiSpace[] | undefined;
let loading: Promise<EmojiSpace[]> | undefined;
const listeners = new Set<() => void>();
const MAX_KNOWN_CUSTOM_EMOJI = 1_000;
/** `custom:{id}` -> the emoji, from the catalog and from snapshots seen. */
const known = new Map<string, CustomEmoji>();

function emit() {
  for (const listener of listeners) listener();
}

/** Keeps an emoji's details so an optimistic reaction can draw it before the server answers. */
export function rememberCustomEmoji(emoji: CustomEmoji) {
  const key = customKey(emoji.id);
  const previous = known.get(key);
  if (previous) known.delete(key);
  else if (known.size >= MAX_KNOWN_CUSTOM_EMOJI) {
    const oldest = known.keys().next().value;
    if (oldest !== undefined) known.delete(oldest);
  }
  // A snapshot's name may be older than the catalog's; keep a URL we have.
  known.set(key, {
    ...previous,
    ...emoji,
    emojiUrl: pictureUrl(emoji.emojiUrl) ?? previous?.emojiUrl,
  });
}

export function knownCustomEmoji(key: string) {
  return known.get(key);
}

/** The details to draw a reaction with: the snapshot's, or the catalog's for an optimistic one. */
export function customOf(reaction: { emoji: string; custom?: CustomEmoji }) {
  if (!isCustomKey(reaction.emoji)) return undefined;
  return isCustomEmoji(reaction.custom) ? reaction.custom : known.get(reaction.emoji);
}

/** Loads (or refreshes) your spaces' emoji. Concurrent callers share one request. */
export function loadEmojiSpaces(): Promise<EmojiSpace[]> {
  loading ??= (async () => {
    const response = await fetch("/api/emojis", {
      credentials: "same-origin",
      cache: "no-store",
      signal: AbortSignal.timeout(10_000),
    });
    if (!response.ok) throw new Error("Custom emoji are unavailable.");
    const body = (await response.json().catch(() => undefined)) as { spaces?: unknown } | undefined;
    if (!Array.isArray(body?.spaces)) throw new Error("Custom emoji are unavailable.");
    const loaded = body.spaces.map(parseEmojiSpace).filter((space): space is EmojiSpace => space !== undefined);
    for (const space of loaded) for (const emoji of space.emojis) rememberCustomEmoji(emoji);
    spaces = loaded;
    emit();
    return loaded;
  })().finally(() => (loading = undefined));
  return loading;
}

/** Puts a just-added emoji into the catalog at once, ahead of the next load. */
export function addToCatalog(spaceId: string, emoji: CustomEmoji) {
  rememberCustomEmoji(emoji);
  if (!spaces) return;
  spaces = spaces.map((space) =>
    space.id === spaceId && !space.emojis.some((item) => item.id === emoji.id)
      ? { ...space, emojis: [...space.emojis, emoji] }
      : space,
  );
  emit();
}

/** Updates a space's emoji sharing flag in the local catalog at once. */
export function setCatalogEmojiSharing(spaceId: string, emojiSharing: boolean) {
  if (!spaces) return;
  spaces = spaces.map((space) => (space.id === spaceId ? { ...space, emojiSharing } : space));
  emit();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Your spaces' emoji as last loaded; undefined before the first load. */
export function useEmojiSpaces() {
  return useSyncExternalStore(
    subscribe,
    () => spaces,
    () => undefined,
  );
}

/** For tests: forget the catalog. */
export function resetCustomEmojiForTests() {
  spaces = undefined;
  loading = undefined;
  known.clear();
  emit();
}

// ---- Add emoji dialog --------------------------------------------------------
// One dialog for the whole app (AddEmojiDialog.tsx, mounted once), so a picker
// that closes on the outside press doesn't take the dialog with it.

let addRequest: { spaceId?: string } | undefined;
const addListeners = new Set<() => void>();

/** Opens the Add emoji dialog, optionally with a space chosen. */
export function requestAddEmoji(spaceId?: string) {
  addRequest = { spaceId };
  for (const listener of addListeners) listener();
}

export function closeAddEmoji() {
  addRequest = undefined;
  for (const listener of addListeners) listener();
}

export function useAddEmojiRequest() {
  return useSyncExternalStore(
    (listener) => {
      addListeners.add(listener);
      return () => addListeners.delete(listener);
    },
    () => addRequest,
    () => undefined,
  );
}
