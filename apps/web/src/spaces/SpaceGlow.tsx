import { memo, useEffect, useLayoutEffect, useRef } from "react";
import { pictureSource } from "../account/pictures";
import type { Space } from "./client";

/*
 * Unified liquid navigation glow across the space rail, channels, and direct messages:
 * a single continuous SDF contour connecting the active space tile to its active channel
 * via a balanced seam conduit (wide organic bridge when aligned, tapering over 1–3 channels,
 * tightening into a crisp gutter conduit further apart), and smoothly pouring off the rail
 * into an avatar-coloured liquid pill when viewing a DM. A port of the native clients'
 * reference, apps/native/client/src/space_glow.rs; keep them in step.
 */

type Rgb = [number, number, number];
type Glow = [Rgb, Rgb];

const hex = (value: string): Rgb => [1, 3, 5].map((i) => parseInt(value.slice(i, i + 2), 16) / 255) as Rgb;
/** Monogram tiles and icons without a clear colour glow in Caper green. */
const DEFAULT_COLORS: Glow = [hex("#77a659"), hex("#4cc970")];
/** Balanced half-width of the vertical seam conduit between space and channel, in CSS pixels. */
const VEIN_THICK = 2.2;
/** Outer haze cutoff around any unified navigation glow shape, in CSS pixels. */
const NAV_MARGIN = 26;
/** How far the cell's ends may part beyond its resting length, and how far they may squash together. */
const STRETCH = 40;
const SQUASH = 9;
/** How far a stretched cell swells out at its middle on a long jump, and the glide spans over which it turns round. */
const ROUND = [60, 110] as const;
/** Momentum lean spring constants. */
const LEAN = [16, 0.5] as const;
const LEAN_SPEED = 300;
/** How the cell's ends chase its centre: [angular frequency, damping ratio, seconds ahead]. */
const LEAD = [34, 0.35, 0.06] as const;
const REACH_AHEAD = 20;
const TRAIL = [14, 0.42, 0] as const;
/** Tiles near the space lobe that cast soft shadows on the light. */
const MAX_TILES = 16;
const TILE_HALF = 20;
const TILE_RADIUS = 13;

const fract = (x: number) => x - Math.floor(x);
const smooth = (e0: number, e1: number, x: number) => {
  const t = Math.min(1, Math.max(0, (x - e0) / (e1 - e0)));
  return t * t * (3 - 2 * t);
};

/** Bounded organic per-hop variation derived from a 0..1 seed (neutral when omitted). */
function hopVariation(seed: number) {
  const f = (x: number) => fract(Math.sin(x) * 43758.547);
  const a = f(seed * 127.1 + 1.3);
  const b = f(seed * 269.5 + 4.7);
  const c = f(seed * 419.2 + 9.1);
  const d = f(seed * 613.7 + 2.5);
  return {
    leadW: 0.93 + a * 0.14,
    trailW: 0.92 + b * 0.16,
    damp: 0.94 + c * 0.14,
    leanBias: (d - 0.5) * 0.14,
  };
}

/**
 * The liquid's vertical glide toward a target tile or row. Eased out without overshoot,
 * with lead/trail spring ends, momentum lean, 1:1 scroll shifting, and optional per-hop
 * seeded organic variation.
 */
export class Glide {
  velocity = 0;
  upper: number;
  lower: number;
  round = 0;
  lean = 0;
  private upperVelocity = 0;
  private lowerVelocity = 0;
  private leanVelocity = 0;
  private from: number;
  private to: number;
  private startVelocity = 0;
  private elapsed = 0;
  private duration = 0;
  private leadWScale = 1;
  private trailWScale = 1;
  private dampScale = 1;
  private leanBias = 0;

  constructor(public y: number) {
    this.from = this.to = this.upper = this.lower = y;
  }

  /** Shifts the spring by `delta` CSS pixels so scrolling tracks 1:1 without rubber-band lag. */
  shift(delta: number) {
    this.y += delta;
    this.upper += delta;
    this.lower += delta;
    this.from += delta;
    this.to += delta;
  }

  /** Advances `dt` seconds toward `target`. Pass `seed` (0..1) for subtle per-hop variation. */
  step(target: number, dt: number, seed?: number): boolean {
    if (target !== this.to) {
      const span = target - this.y;
      if (seed !== undefined) {
        const j = hopVariation(seed);
        this.leadWScale = j.leadW;
        this.trailWScale = j.trailW;
        this.dampScale = j.damp;
        this.leanBias = j.leanBias;
      } else {
        this.leadWScale = 1;
        this.trailWScale = 1;
        this.dampScale = 1;
        this.leanBias = 0;
      }
      const durScale = seed !== undefined ? 0.95 + (this.trailWScale - 0.92) * 0.6 : 1;
      this.duration = Math.min(0.24 + Math.abs(span) * 0.0008, 0.42) * durScale;
      const average = Math.abs(span / Math.max(this.duration, 0.001));
      const toward = this.velocity * Math.sign(span || 1);
      this.startVelocity = span === 0 ? 0 : Math.sign(span) * Math.min(Math.max(toward, 2 * average), 3 * average);
      this.from = this.y;
      this.to = target;
      this.round = Math.max(smooth(ROUND[0], ROUND[1], Math.abs(span)), this.round);
      this.elapsed = 0;
    }
    dt = Math.min(Math.max(dt, 0), 1 / 30);
    if (this.elapsed < this.duration) {
      this.elapsed = Math.min(this.elapsed + dt, this.duration);
      const t = this.elapsed / this.duration;
      const span = this.to - this.from;
      this.y =
        this.from + span * (3 * t * t - 2 * t ** 3) + this.startVelocity * this.duration * (t ** 3 - 2 * t * t + t);
      this.velocity = (span * (6 * t - 6 * t * t)) / this.duration + this.startVelocity * (3 * t * t - 4 * t + 1);
    }
    const down = this.to >= this.from;
    const lead: readonly [number, number, number] = [LEAD[0] * this.leadWScale, LEAD[1] * this.dampScale, LEAD[2]];
    const trail: readonly [number, number, number] = [TRAIL[0] * this.trailWScale, TRAIL[1] * this.dampScale, TRAIL[2]];
    const [upper, lower] = down ? [trail, lead] : [lead, trail];
    const steps = Math.max(1, Math.ceil(dt * 240));
    const h = dt / steps;
    for (let i = 0; i < steps; i++) {
      const [uw, uz, ua] = upper;
      this.upperVelocity +=
        (uw * uw * (this.y + Math.min(Math.max(this.velocity * ua, -REACH_AHEAD), REACH_AHEAD) - this.upper) -
          2 * uz * uw * this.upperVelocity) *
        h;
      this.upper += this.upperVelocity * h;
      const [lw, lz, la] = lower;
      this.lowerVelocity +=
        (lw * lw * (this.y + Math.min(Math.max(this.velocity * la, -REACH_AHEAD), REACH_AHEAD) - this.lower) -
          2 * lz * lw * this.lowerVelocity) *
        h;
      this.lower += this.lowerVelocity * h;
      const [nw, nz] = LEAN;
      const speedFactor = this.velocity / (Math.abs(this.velocity) + LEAN_SPEED);
      const toward = speedFactor + this.leanBias * Math.abs(speedFactor);
      this.leanVelocity += (nw * nw * (toward - this.lean) - 2 * nz * nw * this.leanVelocity) * h;
      this.lean += this.leanVelocity * h;
      const length = Math.min(Math.max(this.lower - this.upper, -SQUASH), STRETCH);
      if (length !== this.lower - this.upper) {
        if (down) {
          this.upper = this.lower - length;
          this.upperVelocity = this.lowerVelocity;
        } else {
          this.lower = this.upper + length;
          this.lowerVelocity = this.upperVelocity;
        }
      }
    }
    const still = (p: number, v: number) => Math.abs(p - this.y) < 0.15 && Math.abs(v) < 4;
    if (
      this.elapsed >= this.duration &&
      still(this.upper, this.upperVelocity) &&
      still(this.lower, this.lowerVelocity) &&
      Math.abs(this.lean) < 0.04 &&
      Math.abs(this.leanVelocity) < 0.6
    ) {
      Object.assign(this, new Glide(target));
      return false;
    }
    return true;
  }
}

/** Critically-damped 1D follower for x, size, presence, and RGB colour transitions. */
class Follow {
  velocity = 0;
  to: number;
  constructor(
    public value: number,
    private omega = 16,
    private zeta = 0.78,
  ) {
    this.to = value;
  }
  snap(v: number) {
    this.value = this.to = v;
    this.velocity = 0;
  }
  step(target: number, dt: number): boolean {
    this.to = target;
    dt = Math.min(Math.max(dt, 0), 1 / 30);
    const steps = Math.max(1, Math.ceil(dt * 240));
    const h = dt / steps;
    for (let i = 0; i < steps; i++) {
      this.velocity +=
        (this.omega * this.omega * (target - this.value) - 2 * this.zeta * this.omega * this.velocity) * h;
      this.value += this.velocity * h;
    }
    if (Math.abs(target - this.value) < 0.002 && Math.abs(this.velocity) < 0.02) {
      this.snap(target);
      return false;
    }
    return true;
  }
}

/** The glow colours at position `y`, blending between the two nearest items. */
export function colorsAt(tiles: number[], colors: Glow[], y: number): Glow {
  const count = Math.min(tiles.length, colors.length);
  if (count === 0) return DEFAULT_COLORS;
  if (y <= tiles[0]) return colors[0];
  for (let i = 1; i < count; i++) {
    if (y <= tiles[i]) {
      const m = smooth(0, 1, (y - tiles[i - 1]) / Math.max(1, tiles[i] - tiles[i - 1]));
      const mix = (a: Rgb, b: Rgb) => a.map((v, j) => v + (b[j] - v) * m) as Rgb;
      return [mix(colors[i - 1][0], colors[i][0]), mix(colors[i - 1][1], colors[i][1])];
    }
  }
  return colors[count - 1];
}

function hsv([r, g, b]: Rgb): Rgb {
  const max = Math.max(r, g, b);
  const delta = max - Math.min(r, g, b);
  const mod = (a: number, n: number) => ((a % n) + n) % n;
  const h =
    delta === 0
      ? 0
      : max === r
        ? mod((g - b) / delta, 6) / 6
        : max === g
          ? ((b - r) / delta + 2) / 6
          : ((r - g) / delta + 4) / 6;
  return [h, max === 0 ? 0 : delta / max, max];
}

function rgbFromHsv(h: number, s: number, v: number): Rgb {
  const k = (n: number) => {
    const x = (((n + h * 6) % 6) + 6) % 6;
    return v - v * s * Math.min(1, Math.max(0, Math.min(x, 4 - x)));
  };
  return [k(5), k(3), k(1)];
}

/** The two strongest hues in an icon's straight-alpha RGBA pixels, brightened to glow. */
export function iconColors(rgba: Uint8ClampedArray): Glow | undefined {
  const BINS = 12;
  const weight = Array.from({ length: BINS }, () => 0);
  const sum = Array.from({ length: BINS }, () => [0, 0, 0]);
  for (let i = 0; i + 3 < rgba.length; i += 4) {
    if (rgba[i + 3] < 128) continue;
    const rgb: Rgb = [rgba[i] / 255, rgba[i + 1] / 255, rgba[i + 2] / 255];
    const [h, s, v] = hsv(rgb);
    if (s < 0.25 || v < 0.2) continue;
    const bin = Math.min(BINS - 1, Math.floor(h * BINS));
    const w = s * v;
    weight[bin] += w;
    for (let c = 0; c < 3; c++) sum[bin][c] += rgb[c] * w;
  }
  let top = 0;
  for (let b = 1; b < BINS; b++) if (weight[b] > weight[top]) top = b;
  if (weight[top] < 0.01 * (rgba.length / 4)) return;
  let second: number | undefined;
  for (let b = 0; b < BINS; b++) {
    const apart = Math.abs(b - top);
    if (Math.min(apart, BINS - apart) < 2 || weight[b] < 0.15 * weight[top]) continue;
    if (second === undefined || weight[b] > weight[second]) second = b;
  }
  const glow = (bin: number, lift: number) => {
    const w = weight[bin];
    const [h, s, v] = hsv([sum[bin][0] / w, sum[bin][1] / w, sum[bin][2] / w]);
    return rgbFromHsv(h, Math.min(0.9, Math.max(0.5, s)), Math.min(1, Math.max(v, 0.85) + lift));
  };
  return [glow(top, 0), second === undefined ? glow(top, 0.15) : glow(second, 0)];
}

const MAX_ICON_CACHE = 192;
const iconCache = new Map<string, Glow | null>();

function rememberIcon(url: string, colors: Glow | null) {
  if (iconCache.has(url)) iconCache.delete(url);
  else if (iconCache.size >= MAX_ICON_CACHE) {
    const oldest = iconCache.keys().next().value;
    if (oldest !== undefined) iconCache.delete(oldest);
  }
  iconCache.set(url, colors);
}

let iconSampleContext: CanvasRenderingContext2D | null | undefined;
function getIconSampleContext() {
  if (iconSampleContext !== undefined) return iconSampleContext;
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 24;
  iconSampleContext = canvas.getContext("2d", { willReadFrequently: true });
  return iconSampleContext;
}

function sampleIcon(url: string, done: () => void) {
  if (iconCache.has(url)) return;
  rememberIcon(url, null);
  const image = new Image();
  image.crossOrigin = "anonymous";
  image.decoding = "async";
  image.onload = () => {
    try {
      const context = getIconSampleContext();
      if (!context) return;
      context.clearRect(0, 0, 24, 24);
      context.drawImage(image, 0, 0, 24, 24);
      const colors = iconColors(context.getImageData(0, 0, 24, 24).data);
      if (colors) {
        rememberIcon(url, colors);
        done();
      }
    } catch {
      // Tainted or undecodable pictures keep the default Caper green glow.
      iconSampleContext = undefined;
    }
  };
  image.src = url;
}

const VERTEX = "attribute vec2 a; void main() { gl_Position = vec4(a, 0., 1.); }";
const FRAGMENT = `precision highp float;
uniform float uBuffer, uScale, uTop, uLeft, uRailW, uTotalW, uHeaderH, uRowBot, uStageH, uRailTop, uRailBot, uHalf, uRadius;
uniform vec2 uSpacePos, uRowPos, uRowHalf;
uniform float uSpaceUpper, uSpaceLower, uSpaceRound, uSpaceLean, uSpacePres;
uniform float uRowUpper, uRowLower, uRowRound, uRowLean, uRowPres, uRowRadius;
uniform float uSince, uSeed, uTime;
uniform vec3 uA, uB, uSidebar, uPillFill;
uniform float uTiles[${MAX_TILES}];
uniform int uCount;
const float VEIN_THICK = ${VEIN_THICK.toFixed(1)};
const float NAV_MARGIN = ${NAV_MARGIN.toFixed(1)};

float soft(float x) { float p = 1. / uScale; return sqrt(x * x + p * p) - p; }
float ss(float e0, float e1, float x) { float t = clamp((x - e0) / (e1 - e0), 0., 1.); return t * t * (3. - 2. * t); }
float sdBox(vec2 p, vec2 b, float r) { vec2 q = abs(p) - b + r; return length(max(q, 0.)) + min(max(q.x, q.y), 0.) - r; }
float smin(float a, float b, float k) { float h = clamp(.5 + .5 * (b - a) / k, 0., 1.); return mix(b, a, h) - k * h * (1. - h); }
float sdSeg(vec2 p, vec2 a, vec2 b) {
  vec2 pa = p - a, ba = b - a;
  float h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-5), 0., 1.);
  return length(pa - ba * h);
}
float sdQuadCurve(vec2 p, vec2 a, vec2 c, vec2 b) {
  vec2 prev = a;
  float d = 1e5;
  for (int i = 1; i <= 4; i++) {
    float t = float(i) * 0.25;
    float it = 1.0 - t;
    vec2 cur = it * it * a + 2.0 * it * t * c + t * t * b;
    d = min(d, sdSeg(p, prev, cur));
    prev = cur;
  }
  return d;
}
float hash(vec2 p) { return fract(sin(p.x * 127.1 + p.y * 311.7) * 43758.547); }
float noise(vec2 p) {
  vec2 i = floor(p), f = p - i, u = f * f * (3. - 2. * f);
  return mix(mix(hash(i), hash(i + vec2(1., 0.)), u.x), mix(hash(i + vec2(0., 1.)), hash(i + vec2(1., 1.)), u.x), u.y);
}
float fbm(vec2 p) {
  float v = 0., a = .5;
  for (int i = 0; i < 3; i++) { v += a * noise(p); p = p * 2.03 + vec2(1.7, 9.2); a *= .5; }
  return v;
}
float deformedBox(vec2 p, vec2 pos, vec2 halfSz, float upper, float lower, float roundness, float leanIn, float rad, float waistAmt) {
  float len = lower - upper;
  float by = (upper + lower) * .5;
  float dy = p.y - by;
  float bodyY = max(halfSz.y + len * .5, halfSz.y * .85);
  float across = dy / max(bodyY, 1.);
  float lean = clamp(leanIn, -1., 1.);
  float peak = 0.45 * lean;
  float u = (across - peak) / (across > peak ? 1. - peak : 1. + peak);
  float waistAt = dy + .3 * lean * max(bodyY - halfSz.y, 0.);
  float bulge = 0.75 * max(-len, 0.) + min(4.8 * ss(5., 34., len) * roundness + 2.6 * abs(lean), 4.8);
  return sdBox(vec2(p.x - pos.x, dy), vec2(halfSz.x, bodyY), rad)
    + waistAmt * ss(5., 34., len) * (1. - roundness) * exp(-(waistAt / 14.) * (waistAt / 14.))
    - bulge * max(1. - u * u, 0.)
    + 4.5 * abs(lean) * ss(0., 1., -across * sign(lean));
}

void main() {
  vec2 p = vec2(gl_FragCoord.x, uBuffer - gl_FragCoord.y) / uScale + vec2(uLeft, uTop);
  float sidebarMask = 1.0;

  float railBot = uRailBot > 0.0 ? min(uRailBot, uStageH) : uStageH;
  bool hasFooter = railBot < uStageH - 1.0;
  float spPres = clamp(uSpacePres, 0., 1.);
  float rowPres = clamp(uRowPres, 0., 1.);

  float yS = uSpacePos.y;
  float yC = uRowPos.y;

  // Off-screen progression relative to each element's actual scroll viewport:
  // space tiles live in [uRailTop, railBot]; channel/DM rows live in their list, [uHeaderH, uRowBot].
  float offTop = max(0.0, (uRailTop + uHalf * 0.25) - yS);
  float offBot = max(0.0, yS - (railBot - uHalf * 0.25));
  float spOff = max(offTop, offBot);
  bool spOffBot = offBot > offTop;
  float spOffFrac = ss(0.0, uHalf * 2.0, spOff);
  float spExtra = max(0.0, spOff - uHalf * 1.5);
  float spFar = spExtra / (spExtra + 180.0);
  float spBodyVis = 1.0 - ss(uHalf * 1.35, uHalf * 2.45, spOff);
  float spGone = 1.0 - spBodyVis;
  float spVanish = (NAV_MARGIN + 8.0) * spGone * spGone * spGone;

  // Soft viewport clip masks (alpha only, never pushed into SDF so no glowing scar along clip edge).
  float railBotMask = hasFooter
    ? (1.0 - ss(railBot - mix(8.0, 16.0, spOffFrac), railBot, p.y))
    : mix(1.0, 1.0 - ss(uStageH - 14.0, uStageH, p.y), ss(0.0, 12.0, offBot));
  float railTopMask = mix(1.0, ss(uRailTop, uRailTop + 14.0, p.y), ss(0.0, 12.0, offTop));
  float railViewMask = railTopMask * railBotMask;

  float rOffTop = max(0.0, (uHeaderH + 8.0) - yC);
  float rOffBot = max(0.0, yC - (uRowBot - 8.0));
  float rowOff = max(rOffTop, rOffBot);
  bool rowOffBot = rOffBot > rOffTop;
  float rowOffFrac = ss(0.0, 44.0, rowOff);
  float rowExtra = max(0.0, rowOff - 36.0);
  float rowFar = rowExtra / (rowExtra + 180.0);
  float rowBodyVis = 1.0 - ss(22.0, 52.0, rowOff);
  float activeOffFrac = max(spOffFrac, rowOffFrac);
  float rowBelowFoot = hasFooter ? ss(railBot - 14.0, railBot + 4.0, yC) * (1.0 - spOffFrac) : 0.0;

  float dRow = 1e5;
  if (rowPres > 0.005) {
    vec2 rHalf = mix(vec2(8., 8.), uRowHalf, rowPres);
    float rRad = mix(5., uRowRadius, rowPres);
    // A retracting pill keeps sinking inward until its haze is gone, rather than popping off.
    float rowGone = 1. - rowPres * rowBodyVis;
    dRow = deformedBox(p, uRowPos, rHalf, uRowUpper, uRowLower, uRowRound, uRowLean, rRad, 6.5 * rowPres)
      + (NAV_MARGIN + 8.) * rowGone * rowGone * rowGone;
  }

  float dSpace = 1e5;
  float d = dRow;
  float dPath = 1e5;
  bool hasBridgeHere = false;
  float spAlong = 0.0;
  float rowAlong = 0.0;
  float alongMax = 0.0;
  float farMax = 0.0;
  float tailFade = 1.0;
  float gooSoftVal = 0.0;
  vec2 spHalf = mix(vec2(6., 6.), vec2(uHalf + 2.5), spPres);
  float xLeftRaw = uSpacePos.x + spHalf.x - 4.;
  float xRightRaw = uRowPos.x - mix(8., uRowHalf.x, rowPres) + 5.;
  float seamX = clamp(uRailW - 0.5, min(xLeftRaw, xRightRaw), max(xLeftRaw, xRightRaw));

  if (spPres > 0.005) {
    float spRad = mix(5., uRadius + 2.0, spPres);
    dSpace = deformedBox(p, uSpacePos, spHalf, uSpaceUpper, uSpaceLower, uSpaceRound, uSpaceLean, spRad, 9.0 * spPres) + spVanish;
    d = dSpace;

    float pairVis = spPres * rowPres;
    if (pairVis > 0.005) {
      float vDist = abs(yS - yC);
      float dir = yC >= yS ? 1.0 : -1.0;

      // Progressive thickness taper from aligned liquid merge down to a crisp seam fiber
      // over ~200px so adjacent levels thin gradually instead of jumping between levels 2 and 3.
      float gooU = clamp((vDist - 4.0) / 200.0, 0.0, 1.0);
      float goo = 1.0 - gooU;
      float gooSoft = goo * goo;
      float farTight = ss(60., 230., vDist);
      float bridgeVis = ss(0.15, 0.62, pairVis);

      if (bridgeVis > 0.005 && (spBodyVis > 0.005 || rowBodyVis > 0.005)) {
        hasBridgeHere = true;
        gooSoftVal = gooSoft;
        float baseTurn = min(vDist * 0.45, mix(14.0, 5.5, farTight));
        float turn = mix(baseTurn, min(max(vDist * 0.45, 10.0), 15.0), activeOffFrac);
        float yMidS = yS + dir * turn;
        float yMidC = yC - dir * turn;

        // Space end: strictly bounded inside [uRailTop + 2, railBot - 2] (never crosses rail footer)
        // and tapers smoothly all the way into the rail viewport edge.
        float spEdgeY = spOffBot ? (railBot - 2.0) : (uRailTop + 2.0);
        float spTailDir = spOffBot ? 1.0 : -1.0;
        float spAvail = max(0.0, (spEdgeY - yMidC) * spTailDir);
        float yClampedMidS = spOffBot ? min(yMidS, spEdgeY) : max(yMidS, spEdgeY);
        float yVeinA = spOffFrac > 0.001 ? mix(yClampedMidS, yMidC + spTailDir * spAvail, spOffFrac) : yMidS;
        float spRoom = spOffFrac > 0.001 ? mix(1.0, ss(4.0, 28.0, spAvail), spOffFrac) : 1.0;

        // Channel end: strictly bounded inside [uHeaderH + 2, uRowBot - 2].
        float rowEdgeY = rowOffBot ? (uRowBot - 2.0) : (uHeaderH + 2.0);
        float rowTailDir = rowOffBot ? 1.0 : -1.0;
        float rowAvail = max(0.0, (rowEdgeY - yMidS) * rowTailDir);
        float yClampedMidC = rowOffBot ? min(yMidC, rowEdgeY) : max(yMidC, rowEdgeY);
        float yVeinB = rowOffFrac > 0.001 ? mix(yClampedMidC, yMidS + rowTailDir * rowAvail, rowOffFrac) : yMidC;
        float rowRoom = rowOffFrac > 0.001 ? mix(1.0, ss(4.0, 28.0, rowAvail), rowOffFrac) : 1.0;

        if (spOffFrac > 0.001 && rowBodyVis > 0.01) {
          float span = max(abs(yVeinA - yC), 1.0);
          spAlong = clamp((p.y - yC) * spTailDir / span, 0.0, 1.0);
        }
        if (rowOffFrac > 0.001 && spBodyVis > 0.01) {
          float span = max(abs(yVeinB - yS), 1.0);
          rowAlong = clamp((p.y - yS) * rowTailDir / span, 0.0, 1.0);
        }
        alongMax = max(spAlong * spOffFrac, rowAlong * rowOffFrac);
        farMax = max(spFar * spOffFrac, rowFar * rowOffFrac);

        float spWStart = mix(0.50, 0.12, spFar);
        float spW = mix(1.0, mix(0.92, 0.58, spFar) * pow(max(0.0, 1.0 - ss(spWStart, 1.0, spAlong)), mix(0.85, 1.45, spFar)), spOffFrac);
        float rowWStart = mix(0.50, 0.12, rowFar);
        float rowW = mix(1.0, mix(0.92, 0.58, rowFar) * pow(max(0.0, 1.0 - ss(rowWStart, 1.0, rowAlong)), mix(0.85, 1.45, rowFar)), rowOffFrac);
        float conduitThick = mix(VEIN_THICK, 9.2, gooSoft) * bridgeVis * spW * rowW * spRoom * rowRoom;

        float elbowTuck = ss(0.05, 0.65, spOffFrac);
        float xLeft = mix(xLeftRaw, seamX, elbowTuck);
        float yElbowS = spOffBot ? min(yS, railBot - 3.0) : max(yS, uRailTop + 3.0);
        float yElbowMidS = spOffBot ? min(yMidS, railBot - 3.0) : max(yMidS, uRailTop + 3.0);

        float rowElbowTuck = ss(0.05, 0.65, rowOffFrac);
        float xRight = mix(xRightRaw, seamX, rowElbowTuck);
        float yElbowC = rowOffBot ? min(yC, uRowBot - 3.0) : max(yC, uHeaderH + 3.0);
        float yElbowMidC = rowOffBot ? min(yMidC, uRowBot - 3.0) : max(yMidC, uHeaderH + 3.0);

        if (spBodyVis > 0.01 && elbowTuck < 0.99 && rowRoom > 0.01) {
          dPath = min(dPath, sdQuadCurve(p, vec2(xLeft, yElbowS), vec2(seamX, yElbowS), vec2(seamX, yElbowMidS)));
        }
        if (rowBodyVis > 0.01 && rowElbowTuck < 0.99 && spRoom > 0.01) {
          dPath = min(dPath, sdQuadCurve(p, vec2(seamX, yElbowMidC), vec2(seamX, yElbowC), vec2(xRight, yElbowC)));
        }
        if ((vDist > turn * 1.98 || activeOffFrac > 0.01) && spRoom > 0.01 && rowRoom > 0.01 && abs(yVeinA - yVeinB) > 0.5) {
          dPath = min(dPath, sdSeg(p, vec2(seamX, yVeinA), vec2(seamX, yVeinB)));
        }
        float dBridge = dPath - conduitThick;
        float kJoin = mix(mix(7.5, 4.2, farTight), 12.5, gooSoft) * pairVis * spRoom * rowRoom + 0.01;
        float dWithSpace = spBodyVis > 0.005 ? smin(dSpace, dBridge, kJoin) : dBridge;
        d = smin(dRow, dWithSpace, kJoin);

        float spFade = 1.0;
        if (spOffFrac > 0.001) {
          float fadeStart = mix(0.62, 0.10, spFar);
          float tCurve = 1.0 - ss(fadeStart, 1.0, spAlong);
          float featherSpan = mix(18.0, 52.0, spFar);
          float edgeFeather = spOffBot
            ? (1.0 - ss(railBot - featherSpan, railBot - 1.0, p.y))
            : ss(uRailTop + 1.0, uRailTop + featherSpan, p.y);
          float distGain = mix(1.0, mix(1.0, 0.58, spFar), ss(0.0, 0.35, spAlong));
          spFade = mix(1.0, pow(max(0.0, tCurve), mix(0.82, 1.65, spFar)) * distGain, spOffFrac) * edgeFeather * spRoom;
        }
        float rowFade = 1.0;
        if (rowOffFrac > 0.001) {
          float fadeStart = mix(0.62, 0.10, rowFar);
          float tCurve = 1.0 - ss(fadeStart, 1.0, rowAlong);
          float featherSpan = mix(18.0, 52.0, rowFar);
          float edgeFeather = rowOffBot
            ? (1.0 - ss(uRowBot - featherSpan, uRowBot - 1.0, p.y))
            : ss(uHeaderH + 1.0, uHeaderH + featherSpan, p.y);
          float distGain = mix(1.0, mix(1.0, 0.58, rowFar), ss(0.0, 0.35, rowAlong));
          rowFade = mix(1.0, pow(max(0.0, tCurve), mix(0.82, 1.65, rowFar)) * distGain, rowOffFrac) * edgeFeather * rowRoom;
        }
        tailFade = spFade * rowFade;
      } else {
        d = smin(dRow, dSpace, 6.0 * pairVis + 0.01);
      }
    } else if (rowPres > 0.005) {
      d = min(dRow, dSpace);
    }
  }

  if (d > NAV_MARGIN) { gl_FragColor = vec4(0.); return; }

  float fill = 1. - ss(-.5, .5, d);
  float n = fbm(vec2(p.x * .042 + uTime * .14, p.y * .042 - uTime * .1));

  // Unified centerline core: solid luminous filament everywhere along the thin bridge.
  float nearRow = 1. - ss(0.5, 10.0, dRow);
  float nearSpace = 1. - ss(0.5, 10.0, dSpace);
  float outsideBodies = 1. - max(nearRow * rowBodyVis, nearSpace * spBodyVis);
  float onPath = 1. - ss(2.5, 11.0, dPath);
  float veinCore = hasBridgeHere ? onPath * outsideBodies * (1.0 - gooSoftVal) : 0.0;

  float bridgeMask = 1.0;
  if (hasBridgeHere && activeOffFrac > 0.001 && tailFade < 0.999) {
    float onBridge = 1. - ss(4., 24., dPath);
    float nearRowBody = 1. - ss(3., 16., dRow);
    float nearSpaceBody = 1. - ss(3., 16., dSpace);
    float protectBodies = max(
      nearRowBody * rowBodyVis * (1.0 - rowOffFrac),
      nearSpaceBody * spBodyVis * railViewMask * (1.0 - spOffFrac)
    );
    bridgeMask = mix(1.0, tailFade, onBridge * (1.0 - protectBodies));
  }

  vec2 centerRef = mix(uRowPos, (uSpacePos + uRowPos) * 0.5, spPres * rowPres * 0.5);
  vec2 q = p - centerRef;
  float angle = atan(q.y * 0.9, q.x * 0.55);
  float m = clamp(.5 + .5 * sin(angle + uTime * .52) + (n - .5) * 0.58, 0., 1.);
  vec3 c = mix(uA, uB, m);
  float breathe = .86 + .14 * sin(uTime * 1.3);

  float sbLum = dot(uSidebar, vec3(0.299, 0.587, 0.114));
  float isLight = sbLum > 0.55 ? 1.0 : 0.0;
  float cLum = dot(c, vec3(0.299, 0.587, 0.114));
  vec3 deepC = clamp((c - cLum) * 1.25 + cLum * 0.58, 0., 1.);
  vec3 rimColor = mix(c, deepC, isLight);

  float shadow = 1.;
  if (p.x < uRailW + 12. && spPres > 0.05) {
    float rcx = uRailW * .5;
    float spBy = (uSpaceUpper + uSpaceLower) * .5;
    float spExtra = max((uSpaceLower - uSpaceUpper) * .5, 0.);
    for (int i = 0; i < ${MAX_TILES}; i++) {
      if (i >= uCount) break;
      float ty = uTiles[i];
      float away = max(abs(ty - spBy) - spExtra, 0.) / 22.;
      float other = (1. - exp(-away * away)) * spPres;
      float s = sdBox(vec2(p.x - rcx - 1., p.y - ty - 3.), vec2(uHalf), uRadius);
      shadow = min(shadow, 1. - .55 * other * exp(-max(s, 0.) / 5.));
    }
  }

  float inRail = 1. - ss(uRailW - 6., uRailW + 8., p.x);
  vec3 baseFill = mix(uSidebar, uPillFill, ss(uRailW - 4., uRailW + 10., p.x));
  float leftGlow = exp(-max(p.x - (uRowPos.x - uRowHalf.x), 0.) / 100.);
  float wash = fill * mix(.122 + .045 * n + .10 * leftGlow, .215 + .11 * n, inRail) * breathe * mix(1.0, 0.85, isLight) * shadow;

  float dRim = mix(d, max(d, 0.), veinCore * 0.92);
  float rim = exp(-soft(dRim) / mix(1.2, 1.35, isLight)) * mix(.94, 1.0, isLight) * breathe * mix(1., shadow, .5);
  float nSoft = ss(0.18, 0.82, n);
  float hazeTaper = mix(1.0, 1.0 - mix(0.58, 0.80, farMax) * ss(mix(0.10, 0.0, farMax), 0.9, alongMax), onPath * outsideBodies);
  float hazeReach = mix(15.5, 22.0, nSoft) * hazeTaper;
  float hazeWindow = 1.0 - ss(hazeReach * 0.22, hazeReach, d);
  float hazeEdge = ss(0.0, 8.0, p.x) * (1.0 - ss(uTotalW - 8.0, uTotalW, p.x));
  float haze = d >= 0.
    ? exp(-d / (mix(6.5, 8.5, nSoft) * hazeTaper)) * hazeWindow * hazeWindow * mix(0.65, 1.0, nSoft) * mix(.36, .30, isLight) * breathe * shadow * hazeEdge
    : 0.;

  float glintAt = uSeed * 6.2831855 + (uSeed < .5 ? -1. : 1.) * (2.6 + 2. * fract(uSeed * 7.31)) * uSince;
  float off = atan(sin(angle - glintAt), cos(angle - glintAt));
  float g = p.y * .08 + p.x * .04 + uSeed * 37. + uSince * .8, gi = floor(g), gt = g - gi;
  float grain = mix(hash(vec2(gi, 7.)), hash(vec2(gi + 1., 7.)), gt * gt * (3. - 2. * gt));
  float glint = exp(-off * off * 1.6) * (.35 + .65 * ss(.2, .75, grain)) * ss(0., .13, uSince) * (1. - ss(.3, .95, uSince));

  float light = wash + rim + haze + glint * (rim * .55 + haze * .4);
  float white = glint * rim * mix(.36, .16, isLight);
  float alpha = clamp(fill * mix(0.95, 1.0, inRail) + light + white, 0., 1.);
  float cover = 1. - min(light, 1.);
  float railMask = 1.0;
  if (railViewMask < 0.999) {
    float onSidebar = ss(uRailW - 2.0, uRailW + 2.0, p.x);
    float keepRow = rowPres > 0.005 ? (1. - ss(4.0, NAV_MARGIN, dRow)) * onSidebar : 0.0;
    float onSeam = 1. - ss(4.0, 15.0, abs(p.x - seamX));
    float aboveRowFoot = rowBelowFoot > 0.0 ? (1. - ss(yC - 2.0, yC + 12.0, p.y)) : 0.0;
    float keepDownConduit = hasBridgeHere
      ? onSeam * rowBelowFoot * aboveRowFoot * onSidebar * spPres * rowPres
      : 0.0;
    railMask = mix(railViewMask, 1.0, max(keepRow, keepDownConduit));
  }
  // Rows stay inside their own list: nothing glows over the header or a neighbouring list.
  // Beside the rail, a space keeps its seam to the row; a DM, with no seam, clips there too.
  if (p.y < uHeaderH + 4.0 || p.y > uRowBot - 4.0) {
    float dSeam = min(dSpace, dPath);
    float rowDominates = 1.0 - ss(dSeam - 6.0, dSeam + 6.0, dRow);
    float inSidebar = ss(uRailW + 2.5, uRailW + 7.0, p.x);
    float inList = ss(uHeaderH - 1.0, uHeaderH + 4.0, p.y) * (1.0 - ss(uRowBot - 4.0, uRowBot + 1.0, p.y));
    sidebarMask = mix(1.0, inList, mix(1.0, inSidebar, spPres) * rowDominates);
  }
  float mask = sidebarMask * bridgeMask * railMask;
  if (mask < 0.002) { gl_FragColor = vec4(0.); return; }
  vec3 rgb = min(baseFill * fill * cover + rimColor * light + white, vec3(alpha));
  gl_FragColor = vec4(rgb, alpha) * mask;
}`;

const UNIFORMS = [
  "uBuffer",
  "uScale",
  "uTop",
  "uLeft",
  "uRailW",
  "uTotalW",
  "uHeaderH",
  "uRowBot",
  "uStageH",
  "uRailTop",
  "uRailBot",
  "uHalf",
  "uRadius",
  "uSpacePos",
  "uSpaceUpper",
  "uSpaceLower",
  "uSpaceRound",
  "uSpaceLean",
  "uSpacePres",
  "uRowPos",
  "uRowHalf",
  "uRowUpper",
  "uRowLower",
  "uRowRound",
  "uRowLean",
  "uRowPres",
  "uRowRadius",
  "uSince",
  "uSeed",
  "uTime",
  "uA",
  "uB",
  "uSidebar",
  "uPillFill",
  "uTiles",
  "uCount",
] as const;

function setUp(canvas: HTMLCanvasElement) {
  const gl = canvas.getContext("webgl", { premultipliedAlpha: true, antialias: false });
  if (!gl) return;
  const compile = (type: number, source: string) => {
    const shader = gl.createShader(type);
    if (!shader) return;
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    return gl.getShaderParameter(shader, gl.COMPILE_STATUS) ? shader : undefined;
  };
  const vertex = compile(gl.VERTEX_SHADER, VERTEX);
  const fragment = compile(gl.FRAGMENT_SHADER, FRAGMENT);
  const program = gl.createProgram();
  if (!vertex || !fragment || !program) return;
  gl.attachShader(program, vertex);
  gl.attachShader(program, fragment);
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) return;
  gl.useProgram(program);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
  const u = Object.fromEntries(UNIFORMS.map((name) => [name, gl.getUniformLocation(program, name)])) as Record<
    (typeof UNIFORMS)[number],
    WebGLUniformLocation | null
  >;
  return { gl, u };
}

function cssColor(value: string, probe: CanvasRenderingContext2D | null, fallback: Rgb): Rgb {
  if (!probe || !value) return fallback;
  probe.fillStyle = "#0d0e11";
  probe.fillStyle = value;
  probe.clearRect(0, 0, 1, 1);
  probe.fillRect(0, 0, 1, 1);
  const [r, g, b] = probe.getImageData(0, 0, 1, 1).data;
  return [r / 255, g / 255, b / 255];
}

const SpaceGlow = memo(function SpaceGlow({
  spaces,
  activeSpaceId,
  activeRowKey = "",
  inDirect = false,
  navigationOpen = false,
}: {
  spaces: Space[];
  activeSpaceId: string;
  activeRowKey?: string;
  inDirect?: boolean;
  /** Phones: Browse shows, or is sliding in. */
  navigationOpen?: boolean;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const propsRef = useRef({ activeSpaceId, activeRowKey, inDirect, navigationOpen });
  propsRef.current = { activeSpaceId, activeRowKey, inDirect, navigationOpen };
  const kick = useRef<(prime?: boolean) => void>(() => {});

  useEffect(() => {
    const railCanvas = canvas.current;
    const rail = railCanvas?.parentElement;
    const railList = rail?.querySelector<HTMLElement>(":scope > .space-rail-list") ?? rail;
    const room = rail?.closest<HTMLElement>(".call-room.spaces-room");
    const panel = room?.querySelector<HTMLElement>(":scope > .people-panel") ?? null;
    const channelsBox = panel?.querySelector<HTMLElement>(":scope > .sidebar-channels") ?? null;
    // On narrow viewports `.people-panel` uses `display: contents`, so mount and measure
    // the sidebar canvas inside `.sidebar-channels` (its rounded card) instead of a 0x0 box.
    const resolveSideHost = () => (panel && panel.clientWidth > 0 ? panel : (channelsBox ?? panel));
    let sideHost = resolveSideHost();
    if (!railCanvas || !rail || !railList) return;

    let railSetup = setUp(railCanvas);
    if (!railSetup) {
      rail.dataset.glow = "off";
      if (room) room.dataset.navGlow = "off";
      return;
    }
    let sideCanvas: HTMLCanvasElement | null = null;
    let sideSetup: ReturnType<typeof setUp>;
    if (sideHost) {
      sideCanvas = document.createElement("canvas");
      sideCanvas.className = "nav-glow-sidebar";
      sideCanvas.setAttribute("aria-hidden", "true");
      sideHost.prepend(sideCanvas);
      sideSetup = setUp(sideCanvas);
      if (!sideSetup) {
        sideCanvas.remove();
        sideCanvas = null;
      }
    }
    if (room) room.dataset.navGlow = sideSetup ? "on" : "off";
    let railLost = false;
    let sideLost = false;
    const probeCanvas = document.createElement("canvas");
    probeCanvas.width = 1;
    probeCanvas.height = 1;
    const probe = probeCanvas.getContext("2d", { willReadFrequently: true });
    const reduced = matchMedia("(prefers-reduced-motion: reduce)");
    const narrow = matchMedia("(max-width: 760px)");
    const colorScheme = matchMedia("(prefers-color-scheme: dark)");

    // Unified physics state
    let spaceY: Glide | undefined;
    const spaceX = new Follow(30, 16, 0.74);
    const spacePres = new Follow(0, 13, 0.78);
    let rowY: Glide | undefined;
    const rowX = new Follow(180, 18, 0.78);
    const rowHW = new Follow(108, 18, 0.78);
    const rowHH = new Follow(16, 18, 0.78);
    const rowPres = new Follow(0, 15, 0.8);
    const colA = [
      new Follow(DEFAULT_COLORS[0][0], 11, 0.9),
      new Follow(DEFAULT_COLORS[0][1], 11, 0.9),
      new Follow(DEFAULT_COLORS[0][2], 11, 0.9),
    ];
    const colB = [
      new Follow(DEFAULT_COLORS[1][0], 11, 0.9),
      new Follow(DEFAULT_COLORS[1][1], 11, 0.9),
      new Follow(DEFAULT_COLORS[1][2], 11, 0.9),
    ];

    let prevSpaceId: string | undefined;
    let prevRowKey: string | undefined;
    let prevInDirect: boolean | undefined;
    let prevSpaceTargetY: number | undefined;
    let prevRowTargetY: number | undefined;
    let since = 99;
    let seed = 0.4;
    let fast = false;
    let primed = false;
    let frame = 0;
    let last = 0;
    // The drift and breathing clock, in seconds: advances only while frames run (transitions).
    let clock = 0;
    let sidebarColor: Rgb = [13 / 255, 14 / 255, 17 / 255];
    let pillFillColor: Rgb = [21 / 255, 23 / 255, 30 / 255];
    let themeDirty = true;
    let layoutDirty = true;

    // Cached geometry in stage coordinates (origin at rail's viewport top-left)
    let railW = 60;
    let panelW = 220;
    let stageH = 600;
    let railTop = 0;
    let railBottom = 600;
    let sideLeft = 60;
    let sideTopOffset = 0;
    let sideH = 600;
    // The active row's list: rows clip to it so none glows over the header or the other list.
    let headerH = 54;
    let rowBottom = 600;
    let railTilesY: number[] = [];
    let railColors: Glow[] = [];
    let dmRowsY: number[] = [];
    let dmColors: Glow[] = [];
    let activeSpaceRect: { cx: number; cy: number; colors: Glow } | undefined;
    let activeRowRect: { cx: number; cy: number; hw: number; hh: number; colors?: Glow } | undefined;
    let lastRailHeight = "";
    let lastRailTransform = "";
    let lastSideHeight = "";
    let lastSideTransform = "";
    let lastHidden: boolean | undefined;
    const tileBuffer = new Float32Array(MAX_TILES);
    let inView = true;
    const active = () => inView && !document.hidden && document.hasFocus();

    const cancelScheduled = () => {
      if (frame) {
        cancelAnimationFrame(frame);
        frame = 0;
      }
    };

    const snapColors = ([a, b]: Glow) => {
      for (let i = 0; i < 3; i++) {
        colA[i].snap(a[i]);
        colB[i].snap(b[i]);
      }
    };

    let lastRailScrollTop = railList.scrollTop;
    let trackedSideScroller: HTMLElement | null = null;
    let lastSideScrollTop = 0;

    const readLayout = () => {
      lastRailScrollTop = railList.scrollTop;
      if (trackedSideScroller) lastSideScrollTop = trackedSideScroller.scrollTop;
      const railBox = rail.getBoundingClientRect();
      railW = rail.clientWidth || railBox.width || 60;
      stageH = rail.clientHeight || railBox.height || 600;
      const originX = railBox.left + rail.clientLeft;
      const originY = railBox.top + rail.clientTop;
      const railFooter = rail.querySelector<HTMLElement>(":scope > .space-rail-footer");
      railTop = 0;
      railBottom = railFooter
        ? Math.max(0, Math.min(stageH, railFooter.getBoundingClientRect().top - originY))
        : stageH;

      const items = [...railList.querySelectorAll<HTMLElement>(".space-rail-item")];
      railTilesY = [];
      railColors = [];
      activeSpaceRect = undefined;
      for (const item of items) {
        const box = item.getBoundingClientRect();
        const cy = box.top + box.height / 2 - originY;
        const url = item.dataset.icon;
        const cols = (url && iconCache.get(url)) || DEFAULT_COLORS;
        railTilesY.push(cy);
        railColors.push(cols);
        if (item.dataset.active === "true") {
          activeSpaceRect = { cx: railW * 0.5, cy, colors: cols };
        }
      }

      sideHost = resolveSideHost();
      if (sideCanvas && sideHost && sideCanvas.parentElement !== sideHost) {
        sideHost.prepend(sideCanvas);
        lastSideHeight = "";
        lastSideTransform = "";
      }

      if (sideHost && sideSetup) {
        const sideBox = sideHost.getBoundingClientRect();
        panelW = sideHost.clientWidth || sideBox.width || 220;
        sideLeft = sideBox.width > 0 ? sideBox.left - originX : railW;
        sideTopOffset = sideBox.height > 0 ? sideBox.top - originY : 0;
        sideH = sideHost.clientHeight || sideBox.height || stageH;
        stageH = Math.max(stageH, sideTopOffset + sideH);
        const navHeader = sideHost.querySelector<HTMLElement>(".channel-navigation > header");
        if (navHeader) {
          const hb = navHeader.getBoundingClientRect();
          headerH = Math.max(0, hb.bottom - originY);
        } else {
          headerH = 0;
        }

        const currentBtn = sideHost.querySelector<HTMLElement>(
          ".channel-navigation .channel-select[aria-current='page'], .channel-navigation .direct-select[aria-current='page']",
        );
        const isCurrentDm = currentBtn?.classList.contains("direct-select") ?? false;
        // Sample DM avatars & track DM row positions for vertical passing-color blends
        // only when a DM row is active; otherwise skip measuring every DM button.
        dmRowsY = [];
        dmColors = [];
        if (isCurrentDm) {
          const dmButtons = [...sideHost.querySelectorAll<HTMLElement>(".direct-select")];
          for (const btn of dmButtons) {
            const url = btn.dataset.icon;
            if (url && !iconCache.has(url)) sampleIcon(url, () => kick.current());
            const bb = btn.getBoundingClientRect();
            if (bb.height <= 0) continue;
            dmRowsY.push(bb.top + bb.height / 2 - originY);
            dmColors.push((url && iconCache.get(url)) || DEFAULT_COLORS);
          }
        }
        const list = currentBtn?.closest<HTMLElement>(".sidebar-section-scroll")?.getBoundingClientRect();
        rowBottom = list && list.height > 0 ? list.bottom - originY : stageH;
        if (list && list.height > 0) headerH = Math.max(headerH, list.top - originY);
        if (currentBtn) {
          const host = currentBtn.closest<HTMLElement>(".channel-line, .direct-line") ?? currentBtn;
          const rb = host.getBoundingClientRect();
          if (rb.width > 0 && rb.height > 0) {
            const url = currentBtn.dataset.icon;
            if (url && !iconCache.has(url)) sampleIcon(url, () => kick.current());
            const dmCols = isCurrentDm ? (url && iconCache.get(url)) || DEFAULT_COLORS : undefined;
            activeRowRect = {
              cx: rb.left - originX + rb.width / 2,
              cy: rb.top - originY + rb.height / 2,
              hw: rb.width / 2,
              hh: rb.height / 2,
              colors: dmCols,
            };
          } else {
            activeRowRect = undefined;
          }
        } else {
          activeRowRect = undefined;
        }
      } else {
        activeRowRect = undefined;
      }
      layoutDirty = false;
    };

    const draw = (now: number) => {
      frame = 0;
      if (railLost || !railSetup || railSetup.gl.isContextLost()) return;
      const dt = last ? Math.min(0.1, Math.max(0, (now - last) / 1000)) : 0;
      last = now;
      if (layoutDirty) readLayout();

      const { activeSpaceId: curSpace, activeRowKey: curRow, inDirect: curDm, navigationOpen: open } = propsRef.current;
      // Phones slide the conversation over Browse as it closes, faster than a glide lands, so a
      // covered glow lands at once and rests instead of being cut off mid-flight (Apple's `covered`).
      const covered = !open && narrow.matches;

      const hasAny = !!activeSpaceRect || (!!sideSetup && !sideLost && !!activeRowRect);
      if (!hasAny || !railW) {
        if (lastHidden !== true) {
          railCanvas.style.visibility = "hidden";
          if (sideCanvas) sideCanvas.style.visibility = "hidden";
          lastHidden = true;
        }
        spaceY = undefined;
        rowY = undefined;
        prevSpaceId = undefined;
        prevRowKey = undefined;
        prevInDirect = undefined;
        prevSpaceTargetY = undefined;
        prevRowTargetY = undefined;
        return;
      }
      if (lastHidden !== false) {
        railCanvas.style.visibility = "";
        if (sideCanvas) sideCanvas.style.visibility = sideSetup && !sideLost ? "" : "hidden";
        lastHidden = false;
      }

      const selectionChanged = curSpace !== prevSpaceId || curRow !== prevRowKey || curDm !== prevInDirect;
      const firstFrame = prevSpaceId === undefined;

      if (selectionChanged) {
        if (!firstFrame && !reduced.matches && !covered) {
          since = 0;
          seed = Math.random();
        }
        // Returning from a DM into a space: sprout space lobe from the DM pill's left edge.
        if (prevInDirect && !curDm && spacePres.value < 0.08 && rowY && !reduced.matches) {
          spaceY = new Glide(rowY.y);
          spaceX.snap(rowX.value - rowHW.value + 12);
        }
        prevSpaceId = curSpace;
        prevRowKey = curRow;
        prevInDirect = curDm;
      }

      const stepDt = fast ? Math.max(dt, primed || selectionChanged ? 1 / 120 : 0) : selectionChanged ? 1 / 120 : 0;
      primed = false;

      let moving = false;

      // Target space lobe
      const targetSpPres = !curDm && activeSpaceRect ? 1 : 0;
      const targetSpX =
        targetSpPres > 0.5 && activeSpaceRect
          ? activeSpaceRect.cx
          : activeRowRect
            ? activeRowRect.cx - activeRowRect.hw + 14
            : railW * 0.5;
      const targetSpY =
        targetSpPres > 0.5 && activeSpaceRect ? activeSpaceRect.cy : activeRowRect ? activeRowRect.cy : 34;

      // Target row pill (Channel or DM). Hold the existing row y if the row disappears
      // so the pill never flies toward the space tile.
      const targetRowPres = sideSetup && activeRowRect ? 1 : 0;
      const targetRowX = targetRowPres > 0.5 && activeRowRect ? activeRowRect.cx : railW + 8;
      const targetRowHW = targetRowPres > 0.5 && activeRowRect ? activeRowRect.hw : 10;
      const targetRowHH = targetRowPres > 0.5 && activeRowRect ? activeRowRect.hh : 14;
      const targetRowY = activeRowRect ? activeRowRect.cy : rowY ? rowY.y : targetSpY;

      // 1:1 scroll lock when the active space or channel/DM moves without a selection change.
      if (!firstFrame && !selectionChanged && !reduced.matches && !covered) {
        if (spaceY && prevSpaceTargetY !== undefined && targetSpY !== prevSpaceTargetY) {
          if (!fast && Math.abs(spaceY.y - prevSpaceTargetY) < 0.5) spaceY = new Glide(targetSpY);
          else spaceY.shift(targetSpY - prevSpaceTargetY);
        }
        if (rowY && activeRowRect && prevRowTargetY !== undefined && targetRowY !== prevRowTargetY) {
          if (!fast && Math.abs(rowY.y - prevRowTargetY) < 0.5) rowY = new Glide(targetRowY);
          else rowY.shift(targetRowY - prevRowTargetY);
        }
      }
      prevSpaceTargetY = targetSpY;
      prevRowTargetY = activeRowRect ? targetRowY : undefined;

      if (firstFrame || reduced.matches || covered || !spaceY || !rowY) {
        if (covered) since = 99;
        spaceY = new Glide(targetSpY);
        spaceX.snap(targetSpX);
        spacePres.snap(targetSpPres);
        rowY = new Glide(targetRowY);
        rowX.snap(targetRowX);
        rowHW.snap(targetRowHW);
        rowHH.snap(targetRowHH);
        rowPres.snap(targetRowPres);
        const initCols = curDm ? activeRowRect?.colors || DEFAULT_COLORS : activeSpaceRect?.colors || DEFAULT_COLORS;
        snapColors(initCols);
      } else {
        // Blooming out of a space switch: start at the new channel's y at the seam edge
        // Seed once: below the 0.05 seed only, or a 120 Hz frame never grows past the bar.
        if (targetRowPres > 0.5 && rowPres.value < 0.05 && !curDm && activeRowRect) {
          rowY = new Glide(activeRowRect.cy);
          rowX.snap(railW + 12);
          rowHW.snap(14);
          rowHH.snap(activeRowRect.hh * 0.85);
          rowPres.snap(0.05);
        }
        moving = spaceY.step(targetSpY, stepDt, seed) || moving;
        moving = spaceX.step(targetSpX, stepDt) || moving;
        moving = spacePres.step(targetSpPres, stepDt) || moving;

        moving = rowY.step(targetRowY, stepDt, seed + 0.37) || moving;
        moving = rowX.step(targetRowX, stepDt) || moving;
        moving = rowHW.step(targetRowHW, stepDt) || moving;
        moving = rowHH.step(targetRowHH, stepDt) || moving;
        moving = rowPres.step(targetRowPres, stepDt) || moving;

        let targetCols: Glow;
        if (curDm && spacePres.value < 0.08 && Math.abs(rowY.velocity) > 10 && dmRowsY.length > 0) {
          targetCols = colorsAt(dmRowsY, dmColors, rowY.y);
        } else if (!curDm && Math.abs(spaceY.velocity) > 10 && railTilesY.length > 0) {
          targetCols = colorsAt(railTilesY, railColors, spaceY.y);
        } else if (curDm) {
          targetCols = activeRowRect?.colors || DEFAULT_COLORS;
        } else {
          targetCols = activeSpaceRect?.colors || DEFAULT_COLORS;
        }
        for (let i = 0; i < 3; i++) {
          moving = colA[i].step(targetCols[0][i], stepDt) || moving;
          moving = colB[i].step(targetCols[1][i], stepDt) || moving;
        }
        since += stepDt;
        const clockDt = fast ? stepDt : active() ? dt : 0;
        clock = (clock + clockDt) % 3600;
      }

      fast = moving || since < 1.2;

      if (themeDirty) {
        const cs = getComputedStyle(rail);
        sidebarColor = cssColor(cs.getPropertyValue("--surface-sidebar").trim(), probe, [13 / 255, 14 / 255, 17 / 255]);
        const sbLum = 0.299 * sidebarColor[0] + 0.587 * sidebarColor[1] + 0.114 * sidebarColor[2];
        pillFillColor = sbLum > 0.55 ? [1, 1, 1] : [21 / 255, 23 / 255, 30 / 255];
        themeDirty = false;
      }

      const scale = Math.min(devicePixelRatio || 1, 2);
      let nearCount = 0;
      for (let i = 0; i < railTilesY.length && nearCount < MAX_TILES; i++) {
        if (Math.abs(railTilesY[i] - spaceY.y) < 130) tileBuffer[nearCount++] = railTilesY[i];
      }

      // Compute tight vertical band around active lobes (quantized to 64px to avoid canvas resize churn).
      let minY = stageH;
      let maxY = 0;
      if (spacePres.value > 0.005) {
        minY = Math.min(minY, Math.min(spaceY.y, spaceY.upper) - TILE_HALF - NAV_MARGIN - 12);
        maxY = Math.max(maxY, Math.max(spaceY.y, spaceY.lower) + TILE_HALF + NAV_MARGIN + 12);
      }
      if (rowPres.value > 0.005) {
        minY = Math.min(minY, Math.min(rowY.y, rowY.upper) - rowHH.value - NAV_MARGIN - 12);
        maxY = Math.max(maxY, Math.max(rowY.y, rowY.lower) + rowHH.value + NAV_MARGIN + 12);
      }
      if (spacePres.value > 0.005 && rowPres.value > 0.005) {
        const botAnchor = railBottom > 0 && railBottom < stageH - 1 ? railBottom : stageH;
        if (spaceY.y > botAnchor) maxY = Math.max(maxY, botAnchor);
        else if (spaceY.y < railTop) minY = Math.min(minY, railTop);
        if (rowY.y > rowBottom) maxY = Math.max(maxY, rowBottom);
        else if (rowY.y < headerH) minY = Math.min(minY, headerH);
      }
      const clampedMin = Math.max(0, Math.floor(minY / 64) * 64);
      const clampedMax = Math.min(stageH, Math.ceil(maxY / 64) * 64);

      const paintSlice = (
        targetCanvas: HTMLCanvasElement,
        { gl, u }: NonNullable<typeof railSetup>,
        left: number,
        spanW: number,
        top: number,
        height: number,
        isSidebar: boolean,
      ) => {
        if (height <= 0 || spanW <= 0) {
          targetCanvas.style.visibility = "hidden";
          return;
        }
        targetCanvas.style.visibility = "";
        const bw = Math.round(spanW * scale);
        const bh = Math.round(height * scale);
        if (targetCanvas.width !== bw || targetCanvas.height !== bh) {
          targetCanvas.width = bw;
          targetCanvas.height = bh;
        }
        const hCss = `${height}px`;
        if (isSidebar) {
          if (hCss !== lastSideHeight) {
            targetCanvas.style.height = hCss;
            lastSideHeight = hCss;
          }
        } else if (hCss !== lastRailHeight) {
          targetCanvas.style.height = hCss;
          lastRailHeight = hCss;
        }
        gl.viewport(0, 0, bw, bh);
        gl.uniform1f(u.uBuffer, bh);
        gl.uniform1f(u.uScale, scale);
        gl.uniform1f(u.uTop, top);
        gl.uniform1f(u.uLeft, left);
        gl.uniform1f(u.uRailW, railW);
        gl.uniform1f(u.uTotalW, sideLeft + panelW);
        gl.uniform1f(u.uHeaderH, headerH);
        gl.uniform1f(u.uRowBot, rowBottom);
        gl.uniform1f(u.uStageH, stageH);
        gl.uniform1f(u.uRailTop, railTop);
        gl.uniform1f(u.uRailBot, railBottom);
        gl.uniform1f(u.uHalf, TILE_HALF);
        gl.uniform1f(u.uRadius, TILE_RADIUS);
        gl.uniform2f(u.uSpacePos, spaceX.value, spaceY!.y);
        gl.uniform1f(u.uSpaceUpper, spaceY!.upper);
        gl.uniform1f(u.uSpaceLower, spaceY!.lower);
        gl.uniform1f(u.uSpaceRound, spaceY!.round);
        gl.uniform1f(u.uSpaceLean, spaceY!.lean);
        gl.uniform1f(u.uSpacePres, spacePres.value);
        gl.uniform2f(u.uRowPos, rowX.value, rowY!.y);
        gl.uniform2f(u.uRowHalf, rowHW.value, rowHH.value);
        gl.uniform1f(u.uRowUpper, rowY!.upper);
        gl.uniform1f(u.uRowLower, rowY!.lower);
        gl.uniform1f(u.uRowRound, rowY!.round);
        gl.uniform1f(u.uRowLean, rowY!.lean);
        gl.uniform1f(u.uRowPres, rowPres.value);
        gl.uniform1f(u.uRowRadius, 9.5);
        gl.uniform1f(u.uSince, since);
        gl.uniform1f(u.uSeed, seed);
        gl.uniform1f(u.uTime, reduced.matches ? 2 : clock);
        gl.uniform3f(u.uA, colA[0].value, colA[1].value, colA[2].value);
        gl.uniform3f(u.uB, colB[0].value, colB[1].value, colB[2].value);
        gl.uniform3fv(u.uSidebar, sidebarColor);
        gl.uniform3fv(u.uPillFill, pillFillColor);
        gl.uniform1fv(u.uTiles, tileBuffer);
        gl.uniform1i(u.uCount, nearCount);
        gl.clearColor(0, 0, 0, 0);
        gl.clear(gl.COLOR_BUFFER_BIT);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
      };

      // Both canvases are stationary viewport-aligned slices, so rail & sidebar stay locked at the seam during scroll.
      const railMax = clampedMax;
      const railDrawH = Math.max(0, railMax - clampedMin);
      const railTransform = `translateY(${clampedMin}px)`;
      if (railTransform !== lastRailTransform) {
        railCanvas.style.transform = railTransform;
        lastRailTransform = railTransform;
      }
      if (
        railDrawH > 0 &&
        (spacePres.value > 0.005 || (rowPres.value > 0.005 && rowX.value - rowHW.value < railW + NAV_MARGIN))
      ) {
        paintSlice(railCanvas, railSetup, 0, railW, clampedMin, railDrawH, false);
      } else {
        railCanvas.style.visibility = "hidden";
      }

      if (sideCanvas && sideSetup && !sideLost && !sideSetup.gl.isContextLost()) {
        const sideMin = Math.max(sideTopOffset, clampedMin);
        const sideMax = Math.min(sideTopOffset + sideH, clampedMax);
        const sideDrawH = Math.max(0, sideMax - sideMin);
        const sideTransform = `translateY(${sideMin - sideTopOffset}px)`;
        if (sideTransform !== lastSideTransform) {
          sideCanvas.style.transform = sideTransform;
          lastSideTransform = sideTransform;
        }
        paintSlice(sideCanvas, sideSetup, sideLeft, panelW, sideMin, sideDrawH, true);
      }

      // Run at display refresh during hops/glints; at rest the last frame stays, as on every
      // client, and a scroll, resize, focus or theme change draws again.
      if (fast && !reduced.matches && !covered && active()) schedule();
    };

    const schedule = () => {
      if (!frame && !railLost && railSetup) frame = requestAnimationFrame(draw);
    };
    kick.current = (prime = false) => {
      layoutDirty = true;
      cancelScheduled();
      if (!active()) last = 0;
      if (prime && !reduced.matches) {
        primed = true;
        last = performance.now();
      }
      schedule();
    };
    const wake = () => kick.current();

    // 1:1 scroll lock on rail & sidebar scrollers: redraw synchronously in the scroll turn
    // so the WebGL slices land on the same paint as the scrolled DOM without a 1-frame rAF lag.
    // Shift cached Y coordinates by the scrollTop delta when layout is already clean so scrolling
    // avoids querySelectorAll + getBoundingClientRect() reflows on every scroll tick.
    const onScrollSync = (event: Event) => {
      const target = event.target as HTMLElement | null;
      if (target === railList) {
        const nextTop = railList.scrollTop;
        const delta = lastRailScrollTop - nextTop;
        lastRailScrollTop = nextTop;
        if (!layoutDirty) {
          if (delta === 0) return;
          for (let i = 0; i < railTilesY.length; i++) railTilesY[i] += delta;
          if (activeSpaceRect) activeSpaceRect.cy += delta;
        }
      } else if (target instanceof Element) {
        const activeBtn = sideHost?.querySelector<HTMLElement>(
          ".channel-navigation .channel-select[aria-current='page'], .channel-navigation .direct-select[aria-current='page']",
        );
        if (!activeBtn || !target.contains(activeBtn)) return;
        const scroller = target as HTMLElement;
        const nextTop = scroller.scrollTop;
        if (!layoutDirty && scroller === trackedSideScroller) {
          const delta = lastSideScrollTop - nextTop;
          lastSideScrollTop = nextTop;
          if (delta === 0) return;
          for (let i = 0; i < dmRowsY.length; i++) dmRowsY[i] += delta;
          if (activeRowRect) activeRowRect.cy += delta;
        } else {
          trackedSideScroller = scroller;
          lastSideScrollTop = nextTop;
          layoutDirty = true;
        }
      } else {
        layoutDirty = true;
      }
      cancelScheduled();
      if (!railLost && railSetup) draw(performance.now());
    };

    const onBlur = () => {
      cancelScheduled();
      last = 0;
    };
    const onTheme = () => {
      themeDirty = true;
      kick.current();
    };
    const themeObserver = new MutationObserver(onTheme);
    themeObserver.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["style", "class", "data-theme", "data-appearance"],
    });
    const resize = new ResizeObserver(wake);
    resize.observe(rail);
    if (railList !== rail) resize.observe(railList);
    if (panel) resize.observe(panel);
    if (channelsBox) resize.observe(channelsBox);
    // Collapsing Channels or a category hides the active row without resizing the sidebar
    // or changing the selection, so re-measure then and let the row pill retract.
    const collapse = new MutationObserver(wake);
    if (panel) collapse.observe(panel, { subtree: true, attributes: true, attributeFilter: ["data-collapsed"] });
    let intersection: IntersectionObserver | undefined;
    if (typeof IntersectionObserver !== "undefined") {
      intersection = new IntersectionObserver((entries) => {
        const visible = entries.some((entry) => entry.isIntersecting);
        if (visible === inView) return;
        inView = visible;
        if (inView) wake();
        else {
          cancelScheduled();
          last = 0;
        }
      });
      intersection.observe(rail);
    }
    railList.addEventListener("scroll", onScrollSync, { passive: true });
    panel?.addEventListener("scroll", onScrollSync, { passive: true, capture: true });
    const onVisibility = () => {
      if (document.hidden) onBlur();
      else wake();
    };
    window.addEventListener("resize", wake);
    document.addEventListener("visibilitychange", onVisibility);
    window.addEventListener("focus", wake);
    window.addEventListener("blur", onBlur);
    reduced.addEventListener("change", wake);
    narrow.addEventListener("change", wake);
    colorScheme.addEventListener("change", onTheme);
    const onRailLost = (event: Event) => {
      event.preventDefault();
      railLost = true;
      cancelScheduled();
      last = 0;
    };
    const onSideLost = (event: Event) => {
      event.preventDefault();
      sideLost = true;
      if (sideCanvas) sideCanvas.style.visibility = "hidden";
      if (room) room.dataset.navGlow = "off";
    };
    const onRailRestored = () => {
      railLost = false;
      railSetup = setUp(railCanvas);
      if (!railSetup) {
        rail.dataset.glow = "off";
        return;
      }
      delete rail.dataset.glow;
      lastRailHeight = "";
      lastRailTransform = "";
      lastHidden = undefined;
      kick.current();
    };
    const onSideRestored = () => {
      sideLost = false;
      sideSetup = sideCanvas ? setUp(sideCanvas) : undefined;
      if (room) room.dataset.navGlow = sideSetup ? "on" : "off";
      lastSideHeight = "";
      lastSideTransform = "";
      lastHidden = undefined;
      kick.current();
    };
    railCanvas.addEventListener("webglcontextlost", onRailLost);
    railCanvas.addEventListener("webglcontextrestored", onRailRestored);
    sideCanvas?.addEventListener("webglcontextlost", onSideLost);
    sideCanvas?.addEventListener("webglcontextrestored", onSideRestored);
    schedule();
    return () => {
      cancelScheduled();
      themeObserver.disconnect();
      resize.disconnect();
      intersection?.disconnect();
      collapse.disconnect();
      railList.removeEventListener("scroll", onScrollSync);
      panel?.removeEventListener("scroll", onScrollSync, true);
      window.removeEventListener("resize", wake);
      document.removeEventListener("visibilitychange", onVisibility);
      window.removeEventListener("focus", wake);
      window.removeEventListener("blur", onBlur);
      reduced.removeEventListener("change", wake);
      narrow.removeEventListener("change", wake);
      colorScheme.removeEventListener("change", onTheme);
      railCanvas.removeEventListener("webglcontextlost", onRailLost);
      railCanvas.removeEventListener("webglcontextrestored", onRailRestored);
      sideCanvas?.removeEventListener("webglcontextlost", onSideLost);
      sideCanvas?.removeEventListener("webglcontextrestored", onSideRestored);
      sideCanvas?.remove();
      setTimeout(() => {
        if (!railCanvas.isConnected) railSetup?.gl.getExtension("WEBGL_lose_context")?.loseContext();
        if (sideCanvas && !sideCanvas.isConnected) sideSetup?.gl.getExtension("WEBGL_lose_context")?.loseContext();
      });
      kick.current = () => {};
      delete rail.dataset.glow;
      if (room) delete room.dataset.navGlow;
    };
  }, []);

  useLayoutEffect(() => {
    for (const space of spaces) {
      const url = pictureSource(space.iconAsset, space.iconUrl);
      if (url) sampleIcon(url, () => kick.current());
    }
    kick.current(true);
  }, [spaces, activeSpaceId, activeRowKey, inDirect, navigationOpen]);

  return <canvas ref={canvas} className="space-glow" aria-hidden="true" />;
});

export default SpaceGlow;
