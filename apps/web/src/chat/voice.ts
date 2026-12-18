import { acquireAudioContext, loadAudioWorkletModule, releaseAudioContext } from "../media/audio-context.ts";
import { callAudio, type CallAudio } from "../media/call-audio.ts";
import { captureMicrophone, type Microphone, type NoiseSuppression } from "../media/microphone.ts";
import type { ComposerInput } from "./MentionTextarea.tsx";
import type { ChatAttachment } from "./types.ts";

/** Voice messages: recording, the uploaded waveform, playback and transcripts.
 * The wire contract (64 normalised loudness bytes, base64; `transcript` states)
 * is shared with the API and every native client. */

/** Recording stops and sends itself at ten minutes, the server's limit. */
export const MAX_VOICE_MS = 600_000;
/** Shorter recordings are treated as a tap and never uploaded. */
export const MIN_VOICE_MS = 1_000;
/** On touch layouts a press held at least this long records a voice message
 * (release stops); a shorter tap dictates hands-free until Done. */
export const HOLD_TAP_MS = 300;
export const WAVEFORM_SLICES = 64;
/** How often the input level is sampled while recording (50 Hz). */
export const LEVEL_INTERVAL_MS = 20;
/** The live meter adds one bar this often and scrolls between them (80 px/s). */
export const LIVE_BAR_MS = 75;
/** A live bar may fall to this share of the one before, so gaps between words show. */
const LIVE_FALL = 0.35;
/** Waveform bars: width and gap in CSS pixels, shared by the player, chip and meter. */
export const BAR_WIDTH = 3;
export const BAR_GAP = 2;
/** Loudness below this is drawn as silence. */
const FLOOR_DB = -50;

/** Per-device preference: send as soon as recording stops, instead of staging
 * the voice message in the composer. Off by default. */
const SEND_ON_STOP = "caper:voice-send-on-stop";
let cachedSendOnStop: boolean | undefined;
let sendOnStopStorageFailed = false;
const sendOnStopListeners = new Set<() => void>();

function readSendOnStopFromStorage(): boolean {
  try {
    return localStorage.getItem(SEND_ON_STOP) === "on";
  } catch {
    return cachedSendOnStop ?? false;
  }
}

export function getVoiceSendOnStop(): boolean {
  if (typeof window === "undefined") return cachedSendOnStop ?? false;
  if (sendOnStopListeners.size > 0 || sendOnStopStorageFailed) {
    if (cachedSendOnStop === undefined) cachedSendOnStop = readSendOnStopFromStorage();
    return cachedSendOnStop;
  }
  return readSendOnStopFromStorage();
}

function notifySendOnStop() {
  for (const listener of sendOnStopListeners) listener();
}

function onSendOnStopEvent() {
  const next = sendOnStopStorageFailed ? (cachedSendOnStop ?? false) : readSendOnStopFromStorage();
  if (next === cachedSendOnStop) return;
  cachedSendOnStop = next;
  notifySendOnStop();
}

function onSendOnStopStorage(event: StorageEvent) {
  if (event.key != null && event.key !== SEND_ON_STOP) return;
  const next = readSendOnStopFromStorage();
  if (next === cachedSendOnStop) return;
  cachedSendOnStop = next;
  notifySendOnStop();
}

export function setVoiceSendOnStop(enabled: boolean) {
  let failed = false;
  try {
    localStorage.setItem(SEND_ON_STOP, enabled ? "on" : "off");
  } catch {
    /* The in-memory preference still works. */
    failed = true;
  }
  sendOnStopStorageFailed = failed;
  const prev = cachedSendOnStop;
  if (sendOnStopListeners.size > 0 || failed) cachedSendOnStop = enabled;
  if (typeof window !== "undefined") {
    if (sendOnStopListeners.size > 0 && prev !== enabled) notifySendOnStop();
    window.dispatchEvent(new Event(SEND_ON_STOP));
  }
}

export function subscribeVoiceSendOnStop(changed: () => void) {
  if (typeof window === "undefined") return () => {};
  if (sendOnStopListeners.size === 0) {
    if (!sendOnStopStorageFailed) cachedSendOnStop = readSendOnStopFromStorage();
    window.addEventListener(SEND_ON_STOP, onSendOnStopEvent);
    window.addEventListener("storage", onSendOnStopStorage);
  }
  sendOnStopListeners.add(changed);
  return () => {
    sendOnStopListeners.delete(changed);
    if (sendOnStopListeners.size === 0) {
      window.removeEventListener(SEND_ON_STOP, onSendOnStopEvent);
      window.removeEventListener("storage", onSendOnStopStorage);
      if (!sendOnStopStorageFailed) cachedSendOnStop = undefined;
    }
  };
}

/** MediaRecorder types in order of preference. */
export const VOICE_TYPES = ["audio/webm;codecs=opus", "audio/mp4", "audio/ogg;codecs=opus"] as const;

export const VOICE_LABEL = "Voice message";
export const MICROPHONE_DENIED = "Microphone access is needed to record voice messages";

export interface VoiceRecording {
  blob: Blob;
  /** The recorder's type without codec parameters, as uploaded. */
  contentType: string;
  durationMs: number;
  /** Base64 of the 64 normalised slice loudness bytes. */
  waveform: string;
}

export function voiceRecordingType(isSupported: (type: string) => boolean): string | undefined {
  return VOICE_TYPES.find((type) => {
    try {
      return isSupported(type);
    } catch {
      return false;
    }
  });
}

/** `audio/webm;codecs=opus` → `audio/webm`; the upload names the container only. */
export function voiceContentType(mimeType: string | undefined): string {
  const base = mimeType?.split(";")[0]?.trim().toLowerCase();
  return base && base.startsWith("audio/") ? base : "audio/webm";
}

export function voiceFilename(contentType: string): string {
  const extension =
    contentType === "audio/mp4"
      ? "m4a"
      : contentType === "audio/ogg"
        ? "ogg"
        : contentType === "audio/wav"
          ? "wav"
          : "webm";
  return `voice-message.${extension}`;
}

/** Encodes mono 16-bit PCM samples as a standard RIFF WAV blob. */
export function encodeWav(samples: Int16Array, sampleRate: number): Blob {
  const dataBytes = samples.length * 2;
  const buffer = new ArrayBuffer(44 + dataBytes);
  const view = new DataView(buffer);
  const writeAscii = (offset: number, text: string) => {
    for (let i = 0; i < text.length; i++) view.setUint8(offset + i, text.charCodeAt(i));
  };
  writeAscii(0, "RIFF");
  view.setUint32(4, 36 + dataBytes, true);
  writeAscii(8, "WAVE");
  writeAscii(12, "fmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true); // PCM
  view.setUint16(22, 1, true); // mono
  view.setUint32(24, sampleRate, true);
  view.setUint32(28, sampleRate * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  writeAscii(36, "data");
  view.setUint32(40, dataBytes, true);
  for (let i = 0; i < samples.length; i++) view.setInt16(44 + i * 2, samples[i], true);
  return new Blob([buffer], { type: "audio/wav" });
}

/** Mixes a decoded AudioBuffer down to mono 16-bit PCM, linearly resampled to `targetRate`. */
function audioBufferToMonoPcm(buffer: AudioBuffer, targetRate: number): Int16Array {
  const channels = buffer.numberOfChannels;
  const srcLen = buffer.length;
  const mono = new Float32Array(srcLen);
  for (let c = 0; c < channels; c++) {
    const data = buffer.getChannelData(c);
    for (let i = 0; i < srcLen; i++) mono[i] += data[i] / channels;
  }
  if (buffer.sampleRate === targetRate) {
    const out = new Int16Array(srcLen);
    for (let i = 0; i < srcLen; i++) {
      const clamped = Math.max(-1, Math.min(1, mono[i]));
      out[i] = clamped < 0 ? Math.round(clamped * 0x8000) : Math.round(clamped * 0x7fff);
    }
    return out;
  }
  const ratio = buffer.sampleRate / targetRate;
  const outLen = Math.max(1, Math.round(srcLen / ratio));
  const out = new Int16Array(outLen);
  for (let i = 0; i < outLen; i++) {
    const srcPos = i * ratio;
    const lo = Math.min(srcLen - 1, Math.floor(srcPos));
    const hi = Math.min(srcLen - 1, lo + 1);
    const frac = srcPos - lo;
    const sample = mono[lo] * (1 - frac) + mono[hi] * frac;
    const clamped = Math.max(-1, Math.min(1, sample));
    out[i] = clamped < 0 ? Math.round(clamped * 0x8000) : Math.round(clamped * 0x7fff);
  }
  return out;
}

/** Stitches a resumed voice-note take onto an earlier recording into one playable WAV. */
export async function mergeVoiceRecordings(first: VoiceRecording, second: VoiceRecording): Promise<VoiceRecording> {
  const context = acquireAudioContext();
  try {
    const [bufA, bufB] = await Promise.all([
      context.decodeAudioData(await first.blob.arrayBuffer()),
      context.decodeAudioData(await second.blob.arrayBuffer()),
    ]);
    // 24 kHz mono keeps appended clips crisp while staying well below upload limits.
    const rate = Math.min(24_000, Math.max(16_000, bufA.sampleRate));
    const pcmA = audioBufferToMonoPcm(bufA, rate);
    const pcmB = audioBufferToMonoPcm(bufB, rate);
    const combined = new Int16Array(pcmA.length + pcmB.length);
    combined.set(pcmA, 0);
    combined.set(pcmB, pcmA.length);
    const durationMs = Math.min(MAX_VOICE_MS, Math.round((combined.length / rate) * 1_000));
    return {
      blob: encodeWav(combined, rate),
      contentType: "audio/wav",
      durationMs,
      waveform: encodeWaveform(waveformFromLevels(frameLevels(combined, rate, 1 / 32_768))),
    };
  } finally {
    releaseAudioContext(context);
  }
}

/** The RMS of each 20 ms frame of `samples`, each multiplied by `scale` into −1…1. */
function frameLevels(samples: ArrayLike<number>, rate: number, scale = 1): number[] {
  const frame = Math.max(1, Math.floor(rate / 50));
  const levels: number[] = [];
  for (let offset = 0; offset < samples.length; offset += frame) {
    const end = Math.min(samples.length, offset + frame);
    let energy = 0;
    for (let i = offset; i < end; i++) {
      const s = samples[i] * scale;
      energy += s * s;
    }
    levels.push(Math.sqrt(energy / (end - offset)));
  }
  return levels;
}

/** Decoding rate for measuring a recording: plenty for loudness, and a quarter
 * of the memory of decoding a ten-minute recording at 48 kHz. */
const MEASURE_RATE = 16_000;

/** The length and waveform of a recorded file, measured from its decoded audio
 * so the waveform's shape and the playhead line up with what plays. Undefined
 * when this browser can't decode it. */
export async function measureVoiceAudio(blob: Blob): Promise<{ durationMs: number; waveform: string } | undefined> {
  if (typeof OfflineAudioContext === "undefined") return;
  try {
    const context = new OfflineAudioContext(1, 1, MEASURE_RATE);
    const buffer = await context.decodeAudioData(await blob.arrayBuffer());
    if (!buffer.length) return;
    return {
      durationMs: Math.max(1, Math.round(buffer.duration * 1_000)),
      waveform: encodeWaveform(waveformFromLevels(frameLevels(buffer.getChannelData(0), buffer.sampleRate))),
    };
  } catch {
    return;
  }
}

/** Perceptual loudness 0–1 of an RMS amplitude: −50 dB (and below) to 0 dB. */
export function loudness(rms: number): number {
  if (!(rms > 0)) return 0;
  return Math.max(0, Math.min(1, (20 * Math.log10(Math.min(1, rms)) - FLOOR_DB) / -FLOOR_DB));
}

/** The uploaded waveform: the RMS of each of `slices` equal time slices of the
 * RMS samples (taken at a steady rate), on the perceptual scale, smoothed with a
 * 3-tap moving average, then scaled so the loudest slice is 255. */
export function waveformFromLevels(levels: ArrayLike<number>, slices = WAVEFORM_SLICES): Uint8Array {
  const output = new Uint8Array(slices);
  const count = levels.length;
  if (!count || slices <= 0) return output;
  const scaled = Array.from({ length: slices }, (_, slice) => {
    const start = Math.floor((slice * count) / slices);
    const end = Math.max(start + 1, Math.floor(((slice + 1) * count) / slices));
    let energy = 0;
    let samples = 0;
    for (let index = start; index < end && index < count; index++) {
      const value = Number(levels[index]) || 0;
      energy += value * value;
      samples++;
    }
    return loudness(Math.sqrt(energy / Math.max(1, samples)));
  });
  const smoothed = scaled.map((_, index) => {
    const window = scaled.slice(Math.max(0, index - 1), index + 2);
    return window.reduce((sum, value) => sum + value, 0) / window.length;
  });
  const loudest = Math.max(...smoothed);
  if (loudest <= 0) return output;
  for (let slice = 0; slice < slices; slice++) output[slice] = Math.round((smoothed[slice] / loudest) * 255);
  return output;
}

export function encodeWaveform(bytes: Uint8Array): string {
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary);
}

/** The server accepts 1–256 bytes. Anything else is no waveform. */
export function decodeWaveform(value: unknown): Uint8Array | undefined {
  if (typeof value !== "string" || !value || value.length > 344) return;
  try {
    const binary = atob(value);
    if (binary.length < 1 || binary.length > 256) return;
    return Uint8Array.from(binary, (character) => character.charCodeAt(0));
  } catch {
    return;
  }
}

/** Heights 0–1 for `bars` evenly spaced bars from a waveform of any length,
 * linearly interpolated so stretched and squeezed waveforms stay smooth. */
export function resampleWaveform(bytes: Uint8Array | undefined, bars: number): number[] {
  if (bars <= 0) return [];
  if (!bytes?.length) return Array<number>(bars).fill(0);
  const last = bytes.length - 1;
  return Array.from({ length: bars }, (_, bar) => {
    const position = bars === 1 ? last / 2 : (bar * last) / (bars - 1);
    const below = Math.floor(position);
    const above = Math.min(last, below + 1);
    const mix = position - below;
    return (bytes[below] * (1 - mix) + bytes[above] * mix) / 255;
  });
}

/** How many bars of the shared width and gap fit `width` pixels. */
export function barsFor(width: number, minimum = 8): number {
  return Math.max(minimum, Math.floor((width + BAR_GAP) / (BAR_WIDTH + BAR_GAP)));
}

/** How much of bar `index` of `bars` is played at `progress` (0–1): the
 * boundary bar fills partially. */
export function barFill(index: number, bars: number, progress: number): number {
  return Math.max(0, Math.min(1, progress * bars - index));
}

/** `m:ss` (or `h:mm:ss`). Totals round, the elapsed timer floors and a countdown
 * ceils, so playback never shows 0:00 before it has finished. */
export function formatVoiceDuration(ms: number, rounding: "round" | "floor" | "ceil" = "round"): string {
  const seconds = Number.isFinite(ms) && ms > 0 ? Math[rounding](ms / 1_000) : 0;
  const hours = Math.floor(seconds / 3_600);
  const minutes = Math.floor((seconds % 3_600) / 60);
  const rest = String(seconds % 60).padStart(2, "0");
  return hours ? `${hours}:${String(minutes).padStart(2, "0")}:${rest}` : `${minutes}:${rest}`;
}

/** Screen-reader wording, e.g. "1 minute 5 seconds". */
export function spokenDuration(ms: number): string {
  const seconds = Number.isFinite(ms) && ms > 0 ? Math.round(ms / 1_000) : 0;
  const minutes = Math.floor(seconds / 60);
  const rest = seconds % 60;
  const parts = [];
  if (minutes) parts.push(`${minutes} ${minutes === 1 ? "minute" : "minutes"}`);
  if (rest || !minutes) parts.push(`${rest} ${rest === 1 ? "second" : "seconds"}`);
  return parts.join(" ");
}

export type TranscriptView = { state: "none" } | { state: "pending" } | { state: "ready"; text: string };

/** Failed, absent, unknown or empty transcripts show nothing. */
export function transcriptView(attachment: Pick<ChatAttachment, "transcript">): TranscriptView {
  const transcript = attachment.transcript as unknown;
  if (!transcript || typeof transcript !== "object") return { state: "none" };
  const { status, text } = transcript as { status?: unknown; text?: unknown };
  if (status === "pending") return { state: "pending" };
  if (status === "ready" && typeof text === "string" && text.trim()) return { state: "ready", text: text.trim() };
  return { state: "none" };
}

export function isVoiceAttachment(attachment: Partial<Pick<ChatAttachment, "voice" | "kind">>): boolean {
  return attachment.voice === true && attachment.kind === "audio";
}

/** What to call a file in excerpts: voice notes are "Voice message", not their filename. */
export function attachmentLabel(attachment: Pick<ChatAttachment, "voice" | "kind" | "name">): string {
  return isVoiceAttachment(attachment) ? VOICE_LABEL : attachment.name;
}

/** The fallback excerpt for a message without text. */
export function attachmentsExcerpt(attachments: readonly unknown[] | undefined) {
  for (const value of attachments ?? []) {
    if (!value || typeof value !== "object") continue;
    const attachment = value as Partial<ChatAttachment>;
    if (!isVoiceAttachment(attachment) || attachment.spoiler || attachment.unavailable) continue;
    const transcript = transcriptView(attachment);
    if (transcript.state === "ready") return transcript.text;
    if (transcript.state === "pending") return "Transcribing…";
  }
  return attachments?.length &&
    attachments.every(
      (attachment) =>
        !!attachment && typeof attachment === "object" && isVoiceAttachment(attachment as Partial<ChatAttachment>),
    )
    ? VOICE_LABEL
    : "Attachment";
}

/** The live meter's bars, newest last: the loudest level (0–1) in each
 * LIVE_BAR_MS, falling at most to LIVE_FALL of the bar before. */
export class LiveBars {
  readonly values: number[] = [];
  /** When the newest bar was added (ms); undefined before the first sample. */
  lastBarAt: number | undefined;
  private peak = 0;
  constructor(private readonly capacity = 240) {}

  /** Feeds one level at `now`; true when that added a bar. */
  sample(level: number, now: number): boolean {
    this.peak = Math.max(this.peak, Math.min(1, Math.max(0, level || 0)));
    const last = this.lastBarAt;
    if (last === undefined) {
      this.lastBarAt = now;
      return false;
    }
    if (now - last < LIVE_BAR_MS) return false;
    const value = Math.max(this.peak, (this.values.at(-1) ?? 0) * LIVE_FALL);
    this.values.push(value);
    if (this.values.length > this.capacity) this.values.shift();
    this.peak = 0;
    // Constant cadence; after a stall, restart from now instead of catching up.
    this.lastBarAt = now - last > LIVE_BAR_MS * 3 ? now : last + LIVE_BAR_MS;
    return true;
  }

  /** The bar still forming, drawn at the right edge so speech shows at once. */
  get pending(): number {
    return Math.max(this.peak, (this.values.at(-1) ?? 0) * LIVE_FALL);
  }
}

/** A live bar's drawn height (0–1): speech sits around -35 to -12 dB, so that
 * band is stretched to the meter's full height. */
export function liveBarLevel(value: number): number {
  return Math.min(1, Math.max(0, (value - 0.28) / 0.47)) ** 1.2;
}

const smoothstep = (from: number, to: number, value: number) => {
  const t = Math.min(1, Math.max(0, (value - from) / (to - from)));
  return t * t * (3 - 2 * t);
};

/** How a live bar centred `x` px into a `width` px meter is drawn: full size
 * from the moment it appears at the right, then pinched to 30% and faded out
 * near the left edge. */
export function liveBarShape(x: number, width: number): { scale: number; alpha: number } {
  const pinch = 1 - 0.7 * (1 - smoothstep(0, Math.min(40, width * 0.8), x));
  return { scale: pinch, alpha: smoothstep(0, width * 0.1, x) };
}

// One voice message plays at a time across the app; recording stops playback.
let playing: HTMLMediaElement | undefined;
export function claimVoicePlayback(element: HTMLMediaElement) {
  if (playing && playing !== element) playing.pause();
  playing = element;
}
export function releaseVoicePlayback(element: HTMLMediaElement) {
  if (playing === element) playing = undefined;
}
export function stopVoicePlayback() {
  playing?.pause();
  playing = undefined;
}

/** The words to insert between `before` and `after`, spaced from neighbouring words. */
export function dictationText(before: string, after: string, words: string): string {
  let text = words.trim();
  if (!text) return "";
  if (before && !/\s$/.test(before)) text = ` ${text}`;
  if (after && !/^[\s.,!?;:)]/.test(after)) text = `${text} `;
  return text;
}

/** Inserts dictated words over the draft's selection; false when the draft would be too long. */
export function dictationInsert(
  input: Pick<ComposerInput, "value" | "selectionStart" | "selectionEnd" | "replaceText">,
  words: string,
): boolean {
  const { value, selectionStart: start, selectionEnd: end } = input;
  return input.replaceText(start, end, dictationText(value.slice(0, start), value.slice(end), words));
}

/** Speech to text for the draft (`POST /api/dictation`); the API keeps neither the audio nor the text. */
export async function transcribeVoice(recording: VoiceRecording, signal?: AbortSignal): Promise<string> {
  const response = await fetch("/api/dictation", {
    method: "POST",
    credentials: "same-origin",
    headers: { "content-type": recording.contentType || "application/octet-stream" },
    body: recording.blob,
    signal,
  }).catch((cause: unknown) => {
    if (signal?.aborted) throw cause;
    throw new Error("Check your connection and try again.");
  });
  const body = (await response.json().catch(() => undefined)) as { text?: unknown } | undefined;
  if (!response.ok) throw new Error(dictationError(response.status));
  return typeof body?.text === "string" ? body.text.trim() : "";
}

/** Live dictation (`/api/dictation/live`): the microphone streams to the API,
 * which sends back the words so far while the person speaks. */
export interface LiveDictation {
  /** 16 kHz mono 16-bit samples. */
  send(pcm: Int16Array): void;
  /** Done: every word, or undefined when the recording has to be sent instead. */
  finish(): Promise<string | undefined>;
  /** Discards: nothing more is shown or kept. */
  close(): void;
}

/** After Done, the last phrase gets this long before the recording is sent instead. */
const LIVE_FINISH_MS = 15_000;
/** Audio held while the socket opens: 10 s of 100 ms frames. */
const LIVE_BACKLOG = 100;

export function openLiveDictation(
  onText: (text: string) => void,
  connect: (url: string) => WebSocket = (url) => new WebSocket(url),
): LiveDictation {
  let socket: WebSocket | undefined;
  try {
    socket = connect(`${location.protocol === "https:" ? "wss:" : "ws:"}//${location.host}/api/dictation/live`);
    socket.binaryType = "arraybuffer";
  } catch {
    socket = undefined;
  }
  let backlog: ArrayBuffer[] | undefined = [];
  let finishing = false;
  let settled = false;
  let finishTimer: ReturnType<typeof setTimeout> | undefined;
  let resolve: ((text: string | undefined) => void) | undefined;
  const result = new Promise<string | undefined>((done) => (resolve = done));
  const settle = (text: string | undefined) => {
    if (settled) return;
    settled = true;
    if (finishTimer !== undefined) {
      clearTimeout(finishTimer);
      finishTimer = undefined;
    }
    resolve?.(text);
    if (socket && socket.readyState <= WebSocket.OPEN) socket.close();
  };
  if (!socket) settle(undefined);
  else {
    const open = socket;
    open.onopen = () => {
      for (const frame of backlog ?? []) open.send(frame);
      backlog = undefined;
      if (finishing) open.send(JSON.stringify({ type: "done" }));
    };
    open.onmessage = ({ data }) => {
      if (typeof data !== "string") return;
      let message: { type?: unknown; text?: unknown };
      try {
        message = JSON.parse(data) as typeof message;
      } catch {
        return;
      }
      const text = typeof message.text === "string" ? message.text : "";
      if (message.type === "text" && !finishing && !settled) onText(text);
      else if (message.type === "done") settle(text.trim());
      else if (message.type === "failed") settle(undefined);
    };
    open.onclose = open.onerror = () => settle(undefined);
  }
  return {
    send(pcm) {
      if (settled || finishing || !socket) return;
      // Copied: the samples may be a view into a buffer that is reused.
      const frame = pcm.slice().buffer;
      if (socket.readyState === WebSocket.OPEN) socket.send(frame);
      else if (backlog && backlog.length < LIVE_BACKLOG) backlog.push(frame);
      // Too long to connect: the recording is sent at Done instead.
      else settle(undefined);
    },
    finish() {
      if (!finishing && !settled && socket) {
        finishing = true;
        if (socket.readyState === WebSocket.OPEN) socket.send(JSON.stringify({ type: "done" }));
        finishTimer = setTimeout(() => settle(undefined), LIVE_FINISH_MS);
      }
      return result;
    },
    close() {
      settle(undefined);
    },
  };
}

export function dictationError(status: number): string {
  if (status === 429) return "You've dictated a lot this hour. Try again later.";
  if (status === 413) return "Dictation is limited to 10 minutes.";
  if (status === 503) return "Dictation isn't available right now.";
  return "Transcription failed. Try again.";
}

export class VoiceRecordingError extends Error {
  readonly denied: boolean;
  constructor(message: string, denied = false) {
    super(message);
    this.denied = denied;
  }
}

export interface VoiceRecorder {
  readonly startedAt: number;
  /** How the microphone is processed: the call's status, or why the browser's own processing is used. */
  readonly processing: string;
  /** Stops and returns the recording, or undefined when it was shorter than a second. */
  stop(): Promise<VoiceRecording | undefined>;
  cancel(): void;
}

export type VoiceProcessingPlan =
  | { processed: true }
  /** `prepare`: start the model now so the next recording can use it. */
  | { processed: false; reason: string; prepare?: true };

/** Whether a voice message records through the call's processing. During a call
 * the call's own capture runs the model: a second one alongside it could push
 * the call's worker past its hop budget, so the recording keeps the browser's
 * processing. Without the model ready, the call path covers its compile with
 * the browser's suppression; where that is unavailable it would hold the
 * recording until the compile finishes, so this one uses the browser's
 * processing (and the model prepares for the next). */
export function voiceProcessingPlan({
  live,
  mode,
  modelReady,
  browserSuppression,
  audioWorklet,
}: {
  live: boolean;
  mode: NoiseSuppression;
  modelReady: boolean;
  browserSuppression: boolean;
  audioWorklet: boolean;
}): VoiceProcessingPlan {
  if (live) return { processed: false, reason: "a call is using the microphone" };
  if (mode === "off" || mode === "browser") return { processed: true };
  if (!audioWorklet) return { processed: false, reason: "this browser can’t run the noise model" };
  if (mode === "dpdfnet8" && !modelReady && !browserSuppression)
    return { processed: false, reason: "the noise model is still loading", prepare: true };
  return { processed: true };
}

/** The permission prompt's and device's own errors; any other failure of the
 * call's processing falls back to the browser's. */
export function microphoneError(error: unknown): VoiceRecordingError | undefined {
  const name = error instanceof DOMException ? error.name : "";
  if (name === "NotAllowedError" || name === "SecurityError") return new VoiceRecordingError(MICROPHONE_DENIED, true);
  if (name === "NotFoundError" || name === "OverconstrainedError")
    return new VoiceRecordingError("No microphone was found.");
  return undefined;
}

interface VoiceInput {
  stream: MediaStream;
  readonly processing: string;
  stop(): void;
}

/** The default microphone through the call's processing (its denoiser, voice
 * enhancement strength and echo/gain choice), so the recording, its meter and
 * its waveform are what listeners hear. Falls back to the browser's processing. */
async function openVoiceInput(audio: CallAudio, onLost: () => void): Promise<VoiceInput> {
  const plan = voiceProcessingPlan({
    live: audio.live,
    mode: audio.noiseSuppression,
    modelReady: audio.dpdfnet.isReady(),
    browserSuppression: navigator.mediaDevices.getSupportedConstraints?.().noiseSuppression === true,
    audioWorklet: typeof AudioContext !== "undefined" && typeof AudioWorkletNode !== "undefined",
  });
  let reason = plan.processed ? "" : plan.reason;
  if (plan.processed) {
    // A spare model the call prepared is taken for this recording, and
    // prepared again once the recording lets go of it (for the call the page
    // shows by then: a channel switch replaces the client).
    const spare = audio.dpdfnet.hasSpare();
    const restore = () => {
      if (spare) callAudio().prepare();
    };
    let microphone: Microphone | undefined;
    try {
      microphone = await captureMicrophone(
        undefined,
        audio.noiseSuppression,
        new AbortController().signal,
        // The processed track is stopped locally, so it never fires "ended".
        () => {
          if (microphone?.lost) onLost();
        },
        audio.audioSetup,
        audio.assets,
        audio.dpdfnet,
        100,
        audio.voiceProcessingStrength,
      );
    } catch (error) {
      restore();
      const known = microphoneError(error);
      if (known) throw known;
      reason = "the call’s processing couldn’t start";
    }
    if (microphone) {
      const processed = microphone;
      let stopped = false;
      return {
        stream: new MediaStream([processed.track]),
        get processing() {
          return processed.status;
        },
        stop() {
          if (stopped) return;
          stopped = true;
          processed.stop();
          restore();
        },
      };
    }
  } else if (plan.prepare) audio.prepare();
  let stream: MediaStream;
  try {
    stream = await navigator.mediaDevices.getUserMedia({
      audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true },
    });
  } catch (error) {
    throw microphoneError(error) ?? new VoiceRecordingError("The microphone couldn’t be started.");
  }
  stream.getAudioTracks()[0]?.addEventListener("ended", onLost, { once: true });
  return {
    stream,
    processing: `Browser processing · ${reason}`,
    stop() {
      for (const track of stream.getTracks()) track.stop();
    },
  };
}

/** Asks for the default microphone (the browser prompts on first use) and starts
 * recording. The capture is our own: a voice channel's tracks are never touched. */
export async function startVoiceRecording({
  onLevel,
  onPcm,
  onLimit,
  now = () => performance.now(),
}: {
  /** RMS level of each ~20 ms sample of the processed audio. */
  onLevel?: (rms: number) => void;
  /** The processed audio as 16 kHz mono 16-bit samples, every 100 ms, for live dictation. */
  onPcm?: (pcm: Int16Array) => void;
  /** Ten minutes passed or the microphone went away (`lost`); the caller stops and sends. */
  onLimit?: (lost: boolean) => void;
  now?: () => number;
} = {}): Promise<VoiceRecorder> {
  if (typeof MediaRecorder === "undefined" || !navigator.mediaDevices?.getUserMedia)
    throw new VoiceRecordingError("Voice messages can’t be recorded in this browser.");
  // An unplugged microphone would otherwise record silence up to the limit.
  let lost = false;
  const input = await openVoiceInput(callAudio(), () => {
    lost = true;
  });
  const { stream } = input;
  const mimeType = voiceRecordingType((type) => MediaRecorder.isTypeSupported(type));
  let recorder: MediaRecorder;
  try {
    recorder = new MediaRecorder(stream, { ...(mimeType ? { mimeType } : {}), audioBitsPerSecond: 32_000 });
  } catch {
    input.stop();
    throw new VoiceRecordingError("Voice messages can’t be recorded in this browser.");
  }
  const chunks: Blob[] = [];
  const levels: number[] = [];
  let context: AudioContext | undefined;
  let source: MediaStreamAudioSourceNode | undefined;
  let analyser: AnalyserNode | undefined;
  let ownContext = false;
  try {
    context = acquireAudioContext();
    void context.resume().catch(() => undefined);
    try {
      source = context.createMediaStreamSource(stream);
    } catch {
      // Firefox connects a stream only at its own rate, and the call's
      // processing runs at 48 kHz: meter it in a context of that rate.
      releaseAudioContext(context);
      context = undefined;
      context = new AudioContext({ sampleRate: stream.getAudioTracks()[0]?.getSettings().sampleRate });
      ownContext = true;
      void context.resume().catch(() => undefined);
      source = context.createMediaStreamSource(stream);
    }
    analyser = context.createAnalyser();
    analyser.fftSize = 1024;
    source.connect(analyser);
  } catch {
    // Without Web Audio the recording still works; it just has a flat waveform.
  }
  let pcm: AudioWorkletNode | undefined;
  if (onPcm && context && source && typeof AudioWorkletNode !== "undefined") {
    try {
      await loadAudioWorkletModule(context, "/audio/dictation-v1/pcm16k.js");
      pcm = new AudioWorkletNode(context, "caper-pcm16k", { numberOfInputs: 1, numberOfOutputs: 0 });
      pcm.port.onmessage = ({ data }) => {
        if (!finished && data instanceof ArrayBuffer) onPcm(new Int16Array(data));
      };
      source.connect(pcm);
    } catch {
      // Without it there are no live words; Done sends the recording instead.
      pcm = undefined;
    }
  }
  const samples = analyser ? new Float32Array(analyser.fftSize) : undefined;
  const startedAt = now();
  let finished = false;
  const sample = () => {
    if (finished) return;
    let rms = 0;
    if (analyser && samples) {
      analyser.getFloatTimeDomainData(samples);
      let energy = 0;
      for (const value of samples) energy += value * value;
      rms = Math.sqrt(energy / samples.length);
    }
    levels.push(rms);
    onLevel?.(rms);
    if (lost || now() - startedAt >= MAX_VOICE_MS) onLimit?.(lost);
  };
  const timer = setInterval(sample, LEVEL_INTERVAL_MS);
  const cleanup = () => {
    finished = true;
    clearInterval(timer);
    input.stop();
    try {
      source?.disconnect();
    } catch {
      /* Already disconnected. */
    }
    try {
      analyser?.disconnect();
    } catch {
      /* Already disconnected. */
    }
    if (pcm) {
      pcm.port.onmessage = null;
      try {
        pcm.port.postMessage("stop");
        pcm.port.close();
        pcm.disconnect();
      } catch {
        /* Already closed/disconnected. */
      }
    }
    if (ownContext) void context?.close().catch(() => undefined);
    else if (context) releaseAudioContext(context);
  };
  recorder.ondataavailable = ({ data }) => {
    if (data.size > 0) chunks.push(data);
  };
  try {
    recorder.start(250);
  } catch {
    cleanup();
    throw new VoiceRecordingError("The microphone couldn’t be started.");
  }
  let stopping: Promise<VoiceRecording | undefined> | undefined;
  return {
    startedAt,
    get processing() {
      return input.processing;
    },
    stop() {
      stopping ??= new Promise((resolve, reject) => {
        const durationMs = Math.min(MAX_VOICE_MS, Math.round(now() - startedAt));
        if (finished) return resolve(undefined);
        finished = true;
        const done = async () => {
          cleanup();
          if (durationMs < MIN_VOICE_MS) return resolve(undefined);
          if (!chunks.length) return reject(new VoiceRecordingError("No audio was recorded. Try again."));
          const contentType = voiceContentType(recorder.mimeType || mimeType || chunks[0]?.type);
          const blob = new Blob(chunks, { type: contentType });
          // The clock and the level timer only approximate the file; the
          // live levels are the fallback when it can't be decoded here.
          const measured = await measureVoiceAudio(blob);
          resolve({
            blob,
            contentType,
            durationMs: Math.min(MAX_VOICE_MS, measured?.durationMs ?? durationMs),
            waveform: measured?.waveform ?? encodeWaveform(waveformFromLevels(levels)),
          });
        };
        recorder.onstop = () => void done();
        recorder.onerror = () => {
          cleanup();
          reject(new VoiceRecordingError("Recording failed. Try again."));
        };
        if (recorder.state === "inactive") void done();
        else recorder.stop();
      });
      return stopping;
    },
    cancel() {
      if (stopping) return;
      stopping = Promise.resolve(undefined);
      recorder.ondataavailable = recorder.onstop = recorder.onerror = null;
      if (recorder.state !== "inactive") recorder.stop();
      cleanup();
    },
  };
}
