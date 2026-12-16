// Preparing and adding a custom emoji: the picture upload (purpose `emoji`),
// then naming it. Anything too big is fitted on the device first, so people
// never see a size error for an ordinary picture or GIF.
import { encode, surface, type Context2D } from "./prepare.ts";
import {
  animatedPicture,
  decode,
  PictureError,
  shrinkGifOffPage,
  uploadPicture,
  type PreparedPicture,
} from "../account/picture-upload.ts";
import { gifSize, pictureMessages } from "../account/pictures.ts";
import { apiError } from "./client.ts";
import {
  addToCatalog,
  EMOJI_EDGE,
  EMOJI_MAX_BYTES,
  EMOJI_MAX_EDGE,
  isCustomEmoji,
  setCatalogEmojiSharing,
  type CustomEmoji,
} from "./custom-emoji.ts";

/** Whether an animation can upload byte for byte as an emoji. */
export function emojiFitsUnchanged(byteSize: number, size: { width: number; height: number }) {
  return (
    byteSize <= EMOJI_MAX_BYTES &&
    size.width >= 1 &&
    size.height >= 1 &&
    size.width <= EMOJI_MAX_EDGE &&
    size.height <= EMOJI_MAX_EDGE
  );
}

/** Where a `width` × `height` image sits, whole, in a square of `edge` px. */
export function emojiFit(width: number, height: number, edge = EMOJI_EDGE) {
  const scale = Math.min(1, edge / Math.max(width, height));
  const w = Math.max(1, Math.round(width * scale));
  const h = Math.max(1, Math.round(height * scale));
  const side = Math.max(w, h);
  return { side, x: Math.floor((side - w) / 2), y: Math.floor((side - h) / 2), width: w, height: h };
}

/**
 * GIFs keep every frame: unchanged when already small enough, else
 * center-cropped and shrunk to 128 px (then fewer frames) to fit 256 KB.
 * Animated WebP/APNG upload unchanged only within the limits. Stills fit
 * whole within 128 px on a transparent square, re-encoded as WebP (PNG where
 * the browser can't), stepping the size down until the file fits.
 */
export async function prepareEmoji(file: Blob): Promise<PreparedPicture> {
  const head = new Uint8Array(await file.slice(0, 65536).arrayBuffer());
  const animation = animatedPicture(head);
  if (animation) {
    if (emojiFitsUnchanged(file.size, animation)) return { blob: file, ...animation };
    throw new PictureError(pictureMessages.emojiAnimationLimit);
  }
  const gif = gifSize(head);
  if (gif) {
    if (emojiFitsUnchanged(file.size, gif)) return { blob: file, contentType: "image/gif", ...gif };
    const shrunk = await shrinkGifOffPage(new Uint8Array(await file.arrayBuffer()), EMOJI_MAX_BYTES, EMOJI_EDGE);
    if (!shrunk) throw new PictureError(pictureMessages.emojiGifTooLarge);
    return {
      blob: new Blob([shrunk.bytes as BlobPart], { type: "image/gif" }),
      contentType: "image/gif",
      width: shrunk.edge,
      height: shrunk.edge,
    };
  }
  const image = await decode(file);
  try {
    for (const edge of [EMOJI_EDGE, 96, 64]) {
      const fit = emojiFit(image.width, image.height, edge);
      const canvas = surface(fit.side, fit.side);
      const context = canvas.getContext("2d") as Context2D | null;
      if (!context) throw new PictureError(pictureMessages.undecodable);
      context.imageSmoothingQuality = "high";
      context.drawImage(image.source, fit.x, fit.y, fit.width, fit.height);
      const blob = (await encode(canvas, "image/webp", 0.9)) ?? (await encode(canvas, "image/png"));
      if (!blob) throw new PictureError(pictureMessages.undecodable);
      if (blob.size <= EMOJI_MAX_BYTES) return { blob, contentType: blob.type, width: fit.side, height: fit.side };
    }
    throw new PictureError(pictureMessages.tooLarge);
  } finally {
    image.close();
  }
}

/** Uploads a prepared emoji to `spaceId`; returns the upload's asset ID. */
export async function uploadEmojiImage(
  spaceId: string,
  picture: PreparedPicture,
  progress: (fraction: number) => void = () => {},
) {
  const body = await uploadPicture(picture, { purpose: "emoji", spaceId }, progress);
  if (typeof body.id !== "string") throw new PictureError(pictureMessages.failed);
  return body.id;
}

/** Names an uploaded image, adding it to the space and the picker. */
export async function nameEmoji(spaceId: string, asset: string, name: string): Promise<CustomEmoji> {
  const response = await fetch(`/api/spaces/${encodeURIComponent(spaceId)}/emojis`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    credentials: "same-origin",
    body: JSON.stringify({ asset, name }),
  });
  if (!response.ok) throw await emojiError(response);
  const emoji: unknown = await response.json();
  if (!isCustomEmoji(emoji)) throw new Error("Your emoji couldn’t be added. Try again.");
  addToCatalog(spaceId, emoji);
  return emoji;
}

async function emojiError(response: Response) {
  const clone = response.clone();
  const body = (await clone.json().catch(() => undefined)) as { code?: unknown } | undefined;
  if (body?.code === "emoji_name_taken") return new Error("This space already has an emoji with that name.");
  if (body?.code === "emoji_name_invalid") return new Error("Use 2–32 letters, numbers or underscores.");
  if (response.status === 404) return new Error(pictureMessages.emojiNotAllowed);
  return apiError(response, "Your emoji couldn’t be saved. Try again.");
}

export interface SpaceEmoji extends CustomEmoji {
  createdAt: string;
  creator: { id: string; username: string | null; displayName: string | null };
}

export interface SpaceEmojiList {
  emojis: SpaceEmoji[];
  canCreate: boolean;
  canManage: boolean;
  emojiSharing: boolean;
}

export async function loadSpaceEmojis(spaceId: string): Promise<SpaceEmojiList> {
  const response = await fetch(`/api/spaces/${encodeURIComponent(spaceId)}/emojis`, {
    credentials: "same-origin",
    cache: "no-store",
  });
  if (!response.ok) throw await apiError(response, "Emoji are unavailable.");
  const body = (await response.json()) as Partial<SpaceEmojiList>;
  if (!Array.isArray(body.emojis)) throw new Error("Emoji are unavailable.");
  return {
    emojis: body.emojis.filter(isCustomEmoji) as SpaceEmoji[],
    canCreate: body.canCreate === true,
    canManage: body.canManage === true,
    emojiSharing: body.emojiSharing === true,
  };
}

export async function setEmojiSharing(spaceId: string, emojiSharing: boolean): Promise<boolean> {
  const response = await fetch(`/api/spaces/${encodeURIComponent(spaceId)}/emoji-sharing`, {
    method: "PUT",
    headers: { "content-type": "application/json" },
    credentials: "same-origin",
    body: JSON.stringify({ emojiSharing }),
  });
  if (!response.ok) throw await emojiError(response);
  const body = (await response.json().catch(() => undefined)) as { emojiSharing?: unknown } | undefined;
  const saved = typeof body?.emojiSharing === "boolean" ? body.emojiSharing : emojiSharing;
  setCatalogEmojiSharing(spaceId, saved);
  return saved;
}

export async function renameEmoji(spaceId: string, id: string, name: string): Promise<CustomEmoji> {
  const response = await fetch(`/api/spaces/${encodeURIComponent(spaceId)}/emojis/${encodeURIComponent(id)}`, {
    method: "PATCH",
    headers: { "content-type": "application/json" },
    credentials: "same-origin",
    body: JSON.stringify({ name }),
  });
  if (!response.ok) throw await emojiError(response);
  const emoji: unknown = await response.json();
  if (!isCustomEmoji(emoji)) throw new Error("Your emoji couldn’t be renamed. Try again.");
  return emoji;
}

export async function removeEmoji(spaceId: string, id: string) {
  const response = await fetch(`/api/spaces/${encodeURIComponent(spaceId)}/emojis/${encodeURIComponent(id)}`, {
    method: "DELETE",
    credentials: "same-origin",
  });
  if (!response.ok && response.status !== 404) throw await emojiError(response);
}
