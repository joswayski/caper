/**
 * Tiny, subtle procedural sound effects for the interactive Squishy Caper loader.
 *
 * Design rules:
 * - Only triggered inside explicit user gestures (press/release/poke/fling) —
 *   never auto-plays during idle loading or fast loads.
 * - Soft volume (peak gain <= 0.09) with smooth attack/release envelopes to
 *   avoid clicks/pops.
 * - Gentle pentatonic pitch drift across repeated pokes keeps it playful rather
 *   than repetitive.
 */

export type SquishySoundKind = "squish" | "boing" | "blep" | "dizzy";

const PITCH_VARIATIONS = [1.0, 1.06, 1.12, 1.19, 0.94] as const;

let sharedCtx: AudioContext | null = null;
let lastPlayedMs = 0;
let suspendTimer: ReturnType<typeof setTimeout> | undefined;
const IDLE_SUSPEND_MS = 3_000;

function scheduleSuspend(): void {
  if (suspendTimer !== undefined) clearTimeout(suspendTimer);
  suspendTimer = setTimeout(() => {
    suspendTimer = undefined;
    if (sharedCtx && sharedCtx.state === "running") {
      void sharedCtx.suspend().catch(() => undefined);
    }
  }, IDLE_SUSPEND_MS);
}

function getAudioContext(): AudioContext | null {
  if (typeof window === "undefined") return null;
  const Ctor =
    window.AudioContext ?? (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
  if (!Ctor) return null;
  if (!sharedCtx || sharedCtx.state === "closed") {
    try {
      sharedCtx = new Ctor();
    } catch {
      return null;
    }
  }
  if (sharedCtx.state === "suspended") {
    void sharedCtx.resume().catch(() => undefined);
  }
  return sharedCtx;
}

export function pitchMultiplierForPoke(pokeIndex: number): number {
  const idx = ((pokeIndex % PITCH_VARIATIONS.length) + PITCH_VARIATIONS.length) % PITCH_VARIATIONS.length;
  return PITCH_VARIATIONS[idx] ?? 1.0;
}

/** Plays a tiny soft synthesized sound effect for a Squishy Caper interaction. */
export function playSquishySound(kind: SquishySoundKind, pokeIndex = 0, muted = false): void {
  if (muted) return;
  const nowMs = typeof performance !== "undefined" ? performance.now() : Date.now();
  // Cooldown prevents audio stacking during frantic multi-taps
  if (nowMs - lastPlayedMs < 42) return;
  lastPlayedMs = nowMs;

  const ctx = getAudioContext();
  if (!ctx) return;

  const t0 = ctx.currentTime + 0.002;
  const pitch = pitchMultiplierForPoke(pokeIndex);

  try {
    switch (kind) {
      case "squish":
        playSquish(ctx, t0, pitch);
        break;
      case "boing":
        playBoing(ctx, t0, pitch);
        break;
      case "blep":
        playBlep(ctx, t0, pitch);
        break;
      case "dizzy":
        playDizzy(ctx, t0, pitch);
        break;
    }
    scheduleSuspend();
  } catch {
    // Ignore audio context edge failures (e.g., locked autoplay or headless browsers)
  }
}

function playSquish(ctx: AudioContext, t0: number, pitch: number): void {
  const osc = ctx.createOscillator();
  const gain = ctx.createGain();
  osc.type = "sine";
  osc.frequency.setValueAtTime(275 * pitch, t0);
  osc.frequency.exponentialRampToValueAtTime(148 * pitch, t0 + 0.068);

  gain.gain.setValueAtTime(0.0001, t0);
  gain.gain.linearRampToValueAtTime(0.072, t0 + 0.008);
  gain.gain.exponentialRampToValueAtTime(0.0001, t0 + 0.075);

  osc.connect(gain);
  gain.connect(ctx.destination);
  osc.start(t0);
  osc.stop(t0 + 0.08);
}

function playBoing(ctx: AudioContext, t0: number, pitch: number): void {
  const osc = ctx.createOscillator();
  const lfo = ctx.createOscillator();
  const lfoGain = ctx.createGain();
  const gain = ctx.createGain();

  osc.type = "sine";
  osc.frequency.setValueAtTime(210 * pitch, t0);
  osc.frequency.exponentialRampToValueAtTime(415 * pitch, t0 + 0.085);
  osc.frequency.exponentialRampToValueAtTime(340 * pitch, t0 + 0.145);

  // Subtle jelly spring wobble
  lfo.type = "sine";
  lfo.frequency.setValueAtTime(24, t0);
  lfoGain.gain.setValueAtTime(16 * pitch, t0);
  lfoGain.gain.exponentialRampToValueAtTime(0.5, t0 + 0.14);

  gain.gain.setValueAtTime(0.0001, t0);
  gain.gain.linearRampToValueAtTime(0.082, t0 + 0.01);
  gain.gain.exponentialRampToValueAtTime(0.0001, t0 + 0.15);

  lfo.connect(lfoGain);
  lfoGain.connect(osc.frequency);
  osc.connect(gain);
  gain.connect(ctx.destination);

  osc.start(t0);
  lfo.start(t0);
  osc.stop(t0 + 0.155);
  lfo.stop(t0 + 0.155);
}

function playBlep(ctx: AudioContext, t0: number, pitch: number): void {
  // Two cute ascending soft bubble pips
  const notes: [number, number, number, number][] = [
    [0, 0.055, 345 * pitch, 0.068],
    [0.048, 0.085, 520 * pitch, 0.08],
  ];
  for (const [offset, dur, freq, peak] of notes) {
    const start = t0 + offset;
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = "sine";
    osc.frequency.setValueAtTime(freq, start);
    osc.frequency.exponentialRampToValueAtTime(freq * 1.12, start + dur * 0.7);

    gain.gain.setValueAtTime(0.0001, start);
    gain.gain.linearRampToValueAtTime(peak, start + 0.007);
    gain.gain.exponentialRampToValueAtTime(0.0001, start + dur);

    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start(start);
    osc.stop(start + dur + 0.008);
  }
}

function playDizzy(ctx: AudioContext, t0: number, pitch: number): void {
  const osc = ctx.createOscillator();
  const shimmer = ctx.createOscillator();
  const lfo = ctx.createOscillator();
  const lfoGain = ctx.createGain();
  const gain = ctx.createGain();
  const shimmerGain = ctx.createGain();

  osc.type = "sine";
  osc.frequency.setValueAtTime(260 * pitch, t0);
  osc.frequency.exponentialRampToValueAtTime(585 * pitch, t0 + 0.16);
  osc.frequency.exponentialRampToValueAtTime(470 * pitch, t0 + 0.21);

  lfo.type = "sine";
  lfo.frequency.setValueAtTime(30, t0);
  lfoGain.gain.setValueAtTime(28 * pitch, t0);
  lfoGain.gain.exponentialRampToValueAtTime(1, t0 + 0.2);

  shimmer.type = "triangle";
  shimmer.frequency.setValueAtTime(520 * pitch, t0);
  shimmer.frequency.exponentialRampToValueAtTime(1160 * pitch, t0 + 0.16);

  gain.gain.setValueAtTime(0.0001, t0);
  gain.gain.linearRampToValueAtTime(0.085, t0 + 0.012);
  gain.gain.exponentialRampToValueAtTime(0.0001, t0 + 0.215);

  shimmerGain.gain.setValueAtTime(0.0001, t0);
  shimmerGain.gain.linearRampToValueAtTime(0.022, t0 + 0.015);
  shimmerGain.gain.exponentialRampToValueAtTime(0.0001, t0 + 0.175);

  lfo.connect(lfoGain);
  lfoGain.connect(osc.frequency);
  osc.connect(gain);
  shimmer.connect(shimmerGain);
  gain.connect(ctx.destination);
  shimmerGain.connect(ctx.destination);

  osc.start(t0);
  shimmer.start(t0);
  lfo.start(t0);
  osc.stop(t0 + 0.22);
  shimmer.stop(t0 + 0.185);
  lfo.stop(t0 + 0.22);
}
