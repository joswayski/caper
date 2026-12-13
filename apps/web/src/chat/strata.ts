/**
 * Multi-strata Signal Drift waveform renderer used by inline dictation (prismatic
 * palette, randomized per session) and voice note recording (botanical palette).
 * Four decay-staggered amplitude rings drive smooth quadratic Bezier contours
 * with organic turbulence and a wide, soft left-edge fade.
 */

export type Rgb = readonly [number, number, number];

/** The update shine's five prismatic colours (`UpdateButtonShine` / `SHINE_COLORS`). */
export const PRISMATIC_PALETTE: readonly Rgb[] = [
  [167, 128, 242], // #A780F2 violet
  [104, 175, 236], // #68AFEC cerulean
  [99, 210, 193], // #63D2C1 seafoam
  [215, 205, 130], // #D7CD82 champagne gold
  [229, 139, 183], // #E58BB7 rose
];

/** Caper botanical greens for the voice-note recording pill. */
export const BOTANICAL_PALETTE: readonly Rgb[] = [
  [76, 201, 112], // #4CC970 live emerald
  [119, 166, 89], // #77A659 bright botanical
  [185, 217, 163], // #B9D9A3 soft sage
  [99, 142, 70], // #638E46 caper green
  [216, 236, 203], // #D8ECCB chalk sage
];

export type StrataTheme = "prismatic" | "botanical";

export interface StrataSeed {
  /** Shuffled/rotated colours for this recording session (4 strata + highlight). */
  colors: readonly Rgb[];
  /** Per-stratum harmonic spatial frequencies. */
  freqA: readonly [number, number, number, number];
  freqB: readonly [number, number, number, number];
  /** Per-stratum phase offsets. */
  phaseA: readonly [number, number, number, number];
  phaseB: readonly [number, number, number, number];
  /** Per-stratum drift speeds and turbulence depth. */
  speed: readonly [number, number, number, number];
  turbulence: readonly [number, number, number, number];
}

const SLOTS = 96;
const SHIFT_MS = 28;
const ATTACKS = [0.36, 0.25, 0.17, 0.11] as const;
const DECAYS = [0.15, 0.095, 0.06, 0.036] as const;
const SCALES = [0.42, 0.68, 0.9, 1.08] as const;

const rgba = ([r, g, b]: Rgb, alpha: number) => `rgba(${r}, ${g}, ${b}, ${Math.max(0, Math.min(1, alpha))})`;

/** Creates a fresh per-session seed with shuffled palette colours and organic turbulence. */
export function createStrataSeed(theme: StrataTheme, random: () => number = Math.random): StrataSeed {
  const source = theme === "prismatic" ? [...PRISMATIC_PALETTE] : [...BOTANICAL_PALETTE];
  // Fisher-Yates shuffle on prismatic sessions so every dictation feels alive;
  // botanical sessions rotate gently while keeping green/sage legible.
  if (theme === "prismatic") {
    for (let i = source.length - 1; i > 0; i--) {
      const j = Math.floor(random() * (i + 1));
      [source[i], source[j]] = [source[j], source[i]];
    }
  } else {
    const offset = Math.floor(random() * source.length);
    source.push(...source.splice(0, offset));
  }
  const range = (min: number, max: number) => min + random() * (max - min);
  return {
    colors: source,
    freqA: [range(10, 15), range(13, 19), range(15, 22), range(18, 26)],
    freqB: [range(21, 29), range(25, 34), range(28, 38), range(32, 44)],
    phaseA: [range(0, Math.PI * 2), range(0, Math.PI * 2), range(0, Math.PI * 2), range(0, Math.PI * 2)],
    phaseB: [range(0, Math.PI * 2), range(0, Math.PI * 2), range(0, Math.PI * 2), range(0, Math.PI * 2)],
    speed: [range(2.6, 3.8), range(3.2, 4.6), range(3.8, 5.2), range(4.2, 5.8)],
    turbulence: [range(0.05, 0.1), range(0.08, 0.14), range(0.1, 0.17), range(0.12, 0.2)],
  };
}

/** Wide smooth left fade (left 38%) and soft right entry (right 6%). */
export function strataEnvelope(u: number): number {
  const left = Math.sin(Math.min(1, Math.max(0, u) / 0.38) * (Math.PI / 2));
  const right = Math.sin(Math.min(1, Math.max(0, 1 - u) / 0.06) * (Math.PI / 2));
  return left ** 1.65 * right ** 1.15;
}

/** Stretches speech loudness (-35 to -12 dB) into a responsive 0–1 visual energy. */
export function strataLevel(loudness: number): number {
  const shaped = Math.min(1, Math.max(0, (loudness - 0.22) / 0.56)) ** 1.05;
  return shaped;
}

/** Holds four staggered rolling rings and renders smooth Multi-strata Signal Drift. */
export class StrataWave {
  readonly theme: StrataTheme;
  readonly seed: StrataSeed;
  private readonly rings: readonly [Float32Array, Float32Array, Float32Array, Float32Array];
  private readonly amps: [number, number, number, number] = [0.02, 0.02, 0.02, 0.02];
  private latest = 0;
  private lastShift: number | undefined;

  constructor(theme: StrataTheme = "prismatic", seed: StrataSeed = createStrataSeed(theme)) {
    this.theme = theme;
    this.seed = seed;
    this.rings = [new Float32Array(SLOTS), new Float32Array(SLOTS), new Float32Array(SLOTS), new Float32Array(SLOTS)];
  }

  /** Feeds one perceptual loudness reading (0–1) from the microphone. */
  sample(loudness: number) {
    this.latest = Math.max(this.latest * 0.72, strataLevel(loudness));
  }

  /** Advances the four staggered rings at display refresh and returns the sub-pixel shift fraction. */
  step(now: number, reducedMotion: boolean): number {
    const target = this.latest;
    // Gently relax between 20 ms microphone samples so spikes stay lively without holding flat.
    this.latest *= 0.9;
    for (let k = 0; k < 4; k++) {
      const rate = target > this.amps[k] ? ATTACKS[k] : DECAYS[k];
      this.amps[k] += (target - this.amps[k]) * rate;
    }
    const interval = reducedMotion ? 110 : SHIFT_MS;
    if (this.lastShift === undefined) {
      this.lastShift = now;
      return 0;
    }
    const elapsed = now - this.lastShift;
    if (elapsed >= interval) {
      // Shift at most 3 slots after a background stall rather than snapping.
      const shifts = Math.min(3, Math.floor(elapsed / interval));
      this.lastShift = elapsed > interval * 3 ? now : this.lastShift + shifts * interval;
      for (let s = 0; s < shifts; s++) {
        for (let k = 0; k < 4; k++) {
          const ring = this.rings[k];
          ring.copyWithin(0, 1);
          ring[SLOTS - 1] = this.amps[k];
        }
      }
    }
    return reducedMotion ? 0 : Math.min(1, Math.max(0, (now - this.lastShift) / interval));
  }

  /** Draws all four multi-strata contours onto `ctx` (logical CSS pixel dimensions). */
  draw(ctx: CanvasRenderingContext2D, width: number, height: number, now: number, reducedMotion: boolean) {
    if (width <= 0 || height <= 0) return;
    const frac = this.step(now, reducedMotion);
    const t = reducedMotion ? 0 : now / 1000;
    const mid = height / 2;
    const pts = Math.max(48, Math.min(96, Math.round(width / 4)));
    const xs = new Float32Array(pts);
    for (let i = 0; i < pts; i++) xs[i] = (i / (pts - 1)) * width;

    const profiles = ([3, 2, 1, 0] as const).map((k) => {
      const topY = new Float32Array(pts);
      const botY = new Float32Array(pts);
      const ring = this.rings[k];
      const scale = SCALES[k];
      const maxAmp = height * 0.45 * scale;
      const fa = this.seed.freqA[k];
      const fb = this.seed.freqB[k];
      const pa = this.seed.phaseA[k];
      const pb = this.seed.phaseB[k];
      const sp = this.seed.speed[k];
      const turb = this.seed.turbulence[k];

      for (let i = 0; i < pts; i++) {
        const u = i / (pts - 1);
        const env = strataEnvelope(u);
        const v = sampleCosine(ring, u, frac);
        // Organic non-uniform turbulence that scales down cleanly in silence.
        const activeMix = Math.min(1, v * 3.5);
        const ripple =
          1 + activeMix * turb * (Math.sin(u * fa - t * sp + pa) * 0.65 + Math.sin(u * fb + t * sp * 0.62 + pb) * 0.35);
        const amp = Math.max(0.55 * env, v ** 0.88 * ripple * maxAmp * env);
        topY[i] = mid - amp;
        botY[i] = mid + amp;
      }
      return { k, topY, botY };
    });

    const [c0, c1, c2, c3, c4] = this.seed.colors;
    const strataColors: readonly [Rgb, Rgb, Rgb, Rgb] = [c4, c2, c1, c0];
    const prismHighlight = c3;

    // 1. Soft prismatic/botanical fill on the outer two strata.
    const fillSpecs: readonly { profileIndex: number; alphaL: number; alphaR: number }[] = [
      { profileIndex: 0, alphaL: 0.11, alphaR: 0.17 },
      { profileIndex: 1, alphaL: 0.14, alphaR: 0.24 },
    ];
    for (const spec of fillSpecs) {
      const p = profiles[spec.profileIndex];
      const grad = ctx.createLinearGradient(0, 0, width, 0);
      grad.addColorStop(0, rgba(c0, 0));
      grad.addColorStop(0.28, rgba(c1, spec.alphaL));
      grad.addColorStop(0.62, rgba(c2, (spec.alphaL + spec.alphaR) * 0.55));
      grad.addColorStop(0.88, rgba(c3, spec.alphaR));
      grad.addColorStop(1, rgba(c4, 0.02));
      buildMirroredPath(ctx, xs, p.topY, p.botY);
      ctx.fillStyle = grad;
      ctx.fill();
    }

    // 2. Four crisp layered contour ridges (outer wake -> bright main crest -> inner strata).
    const lineSpecs = [
      { lwTop: 1.0, lwBot: 0.9, alphaMid: 0.34, alphaPeak: 0.52, botRatio: 0.55 },
      { lwTop: 1.5, lwBot: 1.15, alphaMid: 0.78, alphaPeak: 0.96, botRatio: 0.54 },
      { lwTop: 1.15, lwBot: 1.0, alphaMid: 0.55, alphaPeak: 0.78, botRatio: 0.55 },
      { lwTop: 1.0, lwBot: 0.9, alphaMid: 0.48, alphaPeak: 0.76, botRatio: 0.6 },
    ] as const;

    for (let i = 0; i < profiles.length; i++) {
      const p = profiles[i];
      const spec = lineSpecs[i];
      const primary = strataColors[p.k];
      const secondary = this.seed.colors[(p.k + 2) % this.seed.colors.length];
      const grad = ctx.createLinearGradient(0, 0, width, 0);
      grad.addColorStop(0, rgba(primary, 0));
      grad.addColorStop(0.22, rgba(primary, spec.alphaMid * 0.55));
      grad.addColorStop(0.55, rgba(secondary, spec.alphaMid));
      grad.addColorStop(0.84, rgba(i === 1 ? [238, 240, 246] : prismHighlight, spec.alphaPeak));
      grad.addColorStop(0.96, rgba(c4, spec.alphaPeak * 0.78));
      grad.addColorStop(1, rgba(c4, 0.05));

      ctx.strokeStyle = grad;
      ctx.lineWidth = spec.lwTop;
      ctx.beginPath();
      traceSmoothCurve(ctx, xs, p.topY);
      ctx.stroke();

      ctx.globalAlpha = spec.botRatio;
      ctx.lineWidth = spec.lwBot;
      ctx.beginPath();
      traceSmoothCurve(ctx, xs, p.botY);
      ctx.stroke();
      ctx.globalAlpha = 1;
    }

    // 3. Calm horizon filament so silence reads as live and listening.
    const spine = ctx.createLinearGradient(0, 0, width, 0);
    spine.addColorStop(0, rgba(c1, 0));
    spine.addColorStop(0.26, rgba(c1, 0.18));
    spine.addColorStop(0.74, rgba(c2, 0.28));
    spine.addColorStop(0.95, rgba(c3, 0.26));
    spine.addColorStop(1, rgba(c3, 0));
    ctx.strokeStyle = spine;
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(0, mid);
    ctx.lineTo(width, mid);
    ctx.stroke();
  }
}

function sampleCosine(ring: Float32Array, u: number, frac: number): number {
  const pos = u * (SLOTS - 2) + frac;
  const lo = Math.max(0, Math.min(SLOTS - 2, Math.floor(pos)));
  const hi = lo + 1;
  const m = pos - lo;
  const cm = (1 - Math.cos(m * Math.PI)) * 0.5;
  return ring[lo] * (1 - cm) + ring[hi] * cm;
}

function traceSmoothCurve(ctx: CanvasRenderingContext2D, xs: Float32Array, ys: Float32Array) {
  const n = xs.length;
  ctx.moveTo(xs[0], ys[0]);
  for (let i = 1; i < n - 1; i++) {
    const mx = (xs[i] + xs[i + 1]) * 0.5;
    const my = (ys[i] + ys[i + 1]) * 0.5;
    ctx.quadraticCurveTo(xs[i], ys[i], mx, my);
  }
  ctx.lineTo(xs[n - 1], ys[n - 1]);
}

function buildMirroredPath(ctx: CanvasRenderingContext2D, xs: Float32Array, topY: Float32Array, botY: Float32Array) {
  const n = xs.length;
  ctx.beginPath();
  traceSmoothCurve(ctx, xs, topY);
  ctx.lineTo(xs[n - 1], botY[n - 1]);
  for (let i = n - 2; i >= 1; i--) {
    const mx = (xs[i] + xs[i - 1]) * 0.5;
    const my = (botY[i] + botY[i - 1]) * 0.5;
    ctx.quadraticCurveTo(xs[i], botY[i], mx, my);
  }
  ctx.lineTo(xs[0], botY[0]);
  ctx.closePath();
}

/** Draws a static scrubbable bar waveform for the inline voice-note preview pill. */
export function drawPreviewWaveform(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  peaks: readonly number[],
  progress: number,
  colors: { played: string; unplayed: string },
) {
  if (width <= 0 || height <= 0) return;
  const barW = 2.4;
  const step = 4.8;
  const count = Math.max(12, Math.floor(width / step));
  const mid = height / 2;
  for (let i = 0; i < count; i++) {
    const u = count > 1 ? i / (count - 1) : 0;
    const value = peaks.length ? peaks[Math.min(peaks.length - 1, Math.floor(u * peaks.length))] : 0.15;
    const barH = Math.max(3, Math.max(0.12, value) * height * 0.88);
    ctx.fillStyle = u <= progress ? colors.played : colors.unplayed;
    const x = i * step + 1;
    const y = mid - barH / 2;
    ctx.beginPath();
    if (ctx.roundRect) ctx.roundRect(x, y, barW, barH, 1.2);
    else ctx.rect(x, y, barW, barH);
    ctx.fill();
  }
}
