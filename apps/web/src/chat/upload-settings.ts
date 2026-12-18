import type { ChatAttachmentKind } from "./types.ts";

/** Server-tunable (`ASSET_*` settings), delivered with `/api/assets/usage`. */
export interface CompressionSettings {
  /** Photo format. Clients that cannot encode AVIF use WebP (or JPEG). */
  imageFormat: "avif" | "webp";
  /** AVIF photo quality on libavif's `quality` scale (`avifenc -q`). */
  avifQuality: number;
  /** WebP/JPEG photo quality, and the AVIF fallback's. 100 disables lossy
   * photo re-encoding in either format. */
  imageQuality: number;
  imageMaxEdge: number;
  paletteColors: number;
  previewEdge: number;
  videoMaxHeight: number;
  /** Video target at 1080p30, scaled by pixel count and frame rate. */
  videoBitrateKbps: number;
  /** A re-encode never exceeds this percentage of a non-H.264 source's own
   * bitrate (H.264 sources: 100%). H.264 needs about twice HEVC's bitrate for
   * the same quality. 0 removes the cap. */
  videoSourceBitratePercent: number;
  /** Above 30 fps the target grows with the frame rate, up to this percentage. 100 turns it off. */
  videoHighFpsBoostPercent: number;
  audioBitrateKbps: number;
}

/** Mirrors `Compression::default()` in `apps/api/src/assets.rs`. */
export const DEFAULT_COMPRESSION: CompressionSettings = {
  imageFormat: "avif",
  avifQuality: 85,
  imageQuality: 92,
  imageMaxEdge: 4096,
  paletteColors: 256,
  previewEdge: 640,
  videoMaxHeight: 1440,
  videoBitrateKbps: 8000,
  videoSourceBitratePercent: 200,
  videoHighFpsBoostPercent: 150,
  audioBitrateKbps: 128,
};

/** Unknown or invalid fields fall back to defaults, so older servers work.
 * The exception is `imageFormat`: servers from before AVIF do not send it,
 * and keep getting WebP photos as they always have. */
export function compressionSettings(value: unknown): CompressionSettings {
  const input = (value && typeof value === "object" ? value : {}) as Record<string, unknown>;
  const pick = (key: Exclude<keyof CompressionSettings, "imageFormat">, min: number, max: number) => {
    const v = input[key];
    return typeof v === "number" && Number.isInteger(v) && v >= min && v <= max ? v : DEFAULT_COMPRESSION[key];
  };
  return {
    imageFormat: input.imageFormat === "avif" ? "avif" : "webp",
    avifQuality: pick("avifQuality", 1, 100),
    imageQuality: pick("imageQuality", 1, 100),
    imageMaxEdge: pick("imageMaxEdge", 0, 32_768),
    paletteColors: pick("paletteColors", 0, 256),
    previewEdge: pick("previewEdge", 64, 2048),
    videoMaxHeight: pick("videoMaxHeight", 0, 4320),
    videoBitrateKbps: pick("videoBitrateKbps", 250, 50_000),
    videoSourceBitratePercent: pick("videoSourceBitratePercent", 0, 1000),
    videoHighFpsBoostPercent: pick("videoHighFpsBoostPercent", 100, 400),
    audioBitrateKbps: pick("audioBitrateKbps", 32, 320),
  };
}

export interface PreparedFile {
  blob: Blob;
  name: string;
  contentType: string;
  kind: ChatAttachmentKind;
  sourceSize: number;
  width?: number;
  height?: number;
  durationMs?: number;
  preview?: Blob;
  /** A recorded voice message, uploaded as recorded (never prepared). */
  voice?: boolean;
  /** Base64 peaks sent with a voice message. */
  waveform?: string;
}

export type Refusal = "unsupported" | "malformed";

/** A file whose hidden details can't be removed, so it must not be uploaded. */
export class MetadataRefused extends Error {
  constructor(readonly reason: Refusal) {
    super(`metadata ${reason}`);
    this.name = "MetadataRefused";
  }
}

/** Edits that could not be applied. Uploads fail rather than send the unedited
 * original: people crop to hide things. */
export class EditFailed extends Error {
  constructor() {
    super("Couldn’t apply your edits.");
  }
}

export async function loadEditableKind(file: File): Promise<"image" | "video" | undefined> {
  const { editableKind } = await import("./prepare.ts");
  return editableKind(file);
}
