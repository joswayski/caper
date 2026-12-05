import { memo, useEffect, useLayoutEffect, useRef } from "react";
import { pictureSource } from "../account/pictures";
import type { Space } from "./client";

/*
 * The selected space's liquid glow in the space rail: a plate in the sidebar's
 * colour that melts out of the sidebar around the selected tile, rimmed in the
 * space icon's own colours. Switching spaces moves it like a soft cell: its leading
 * end reaches ahead, its trailing end lags and then snaps after it, pinching a
 * waist as it stretches and bulging as it squashes, and it wobbles still, picking
 * up the colours of the tiles it passes; on arrival a faint glint, different every time, flickers
 * along the rim. A port of the native clients' reference,
 * apps/native/client/src/space_glow.rs; keep them in step.
 */

type Rgb = [number, number, number];
type Glow = [Rgb, Rgb];

const hex = (value: string): Rgb => [1, 3, 5].map((i) => parseInt(value.slice(i, i + 2), 16) / 255) as Rgb;
/** Monogram tiles and icons without a clear colour glow in Caper green. */
const DEFAULT_COLORS: Glow = [hex("#77a659"), hex("#4cc970")];
/** How far above and below the plate the glow reaches, in CSS pixels. */
const REACH = 150;
/** How far the rail edge's line spills into the sidebar, in CSS pixels. */
const SPILL = 16;
/** How far the cell's ends may part beyond its resting length, and how far they may squash together. */
const STRETCH = 40;
const SQUASH = 9;
/** How deep and tall the waist a stretched cell pinches is; how far it bulges per point it squashes. */
const WAIST = 12;
const WAIST_SPREAD = 16;
const BULGE = 1;
/**
 * How far a stretched cell swells out at its middle on a long jump, and the glide spans over which
 * it turns from dividing (a waist, between neighbours) to round (a swelling, further). A waist held
 * all the way down a long jump reads as two lobes, an "M", travelling.
 */
const SWELL = 7;
const ROUND = [60, 110] as const;
/**
 * Momentum: the cell's weight leans toward where it is going. Its lean chases the glide's speed,
 * eased into -1..1 by LEAN_SPEED, on a damped spring [angular frequency, damping ratio], so it
 * builds up as the cell sets off, still leans forward as it brakes into the tile, and wobbles back
 * once before resting. Leaning, the swelling moves LEAN_SHIFT of the way to the leading end, which
 * swells HEAD more, the waist slides back, and the trailing end tapers in by TAPER.
 */
const LEAN = [16, 0.5] as const;
const LEAN_SPEED = 300;
const LEAN_SHIFT = 0.45;
const HEAD = 4;
const TAPER = 8;
/**
 * How the cell's ends chase its centre: [angular frequency in radians per second, damping ratio,
 * seconds ahead]. The leading end is quick, chases where the centre will be a moment on, and
 * overshoots a little; the trailing end lags, then snaps in after it. The leading end never reaches
 * more than REACH_AHEAD ahead: on a long jump it would otherwise race ahead early, then stall while
 * the cell folds in behind it.
 */
const LEAD = [34, 0.35, 0.06] as const;
const REACH_AHEAD = 20;
const TRAIL = [14, 0.42, 0] as const;
/** Tiles near the plate that shape it or shade its light. */
const MAX_TILES = 16;
const TILE_HALF = 20;
const TILE_RADIUS = 13;

/**
 * The liquid's motion toward the selected tile. Its centre glides eased out: it leaves at speed and
 * settles without overshoot, longer for longer trips (about 0.28 s to the next tile, at most
 * 0.42 s). A new target mid-flight starts a new glide from where it is, keeping its speed when it
 * already heads that way. Its two ends chase the centre on damped springs (LEAD and TRAIL), held
 * within STRETCH and SQUASH of each other, and it settles once they rest on it. A step covers at
 * most 1/30 s, so a frame the page was too busy to draw slows the glide rather than making it jump.
 */
export class Glide {
  velocity = 0;
  /** The cell's ends: its top edge sits a tab's half-height above `upper`, its bottom as far below `lower`. */
  upper: number;
  lower: number;
  /** How round the stretched cell is: 0 pinches a waist, as between neighbours; 1 swells out, as on a long jump. */
  round = 0;
  /** Which way and how far the cell's weight leans: -1 fully up the rail, 1 fully down, 0 even. */
  lean = 0;
  private upperVelocity = 0;
  private lowerVelocity = 0;
  private leanVelocity = 0;
  private from: number;
  private to: number;
  private startVelocity = 0;
  private elapsed = 0;
  private duration = 0;

  constructor(public y: number) {
    this.from = this.to = this.upper = this.lower = y;
  }

  /** Advances `dt` seconds toward `target`. Returns false once settled. */
  step(target: number, dt: number): boolean {
    if (target !== this.to) {
      const span = target - this.y;
      this.duration = Math.min(0.24 + Math.abs(span) * 0.0008, 0.42);
      // Leaves at twice the average speed (an ease-out), or faster if it is already moving that
      // way; three times is the most that never overshoots.
      const average = Math.abs(span / this.duration);
      const toward = this.velocity * Math.sign(span);
      this.startVelocity = Math.sign(span) * Math.min(Math.max(toward, 2 * average), 3 * average);
      this.from = this.y;
      this.to = target;
      // Never less round within a chain of glides, so a waist does not pop in on a cell still stretched.
      this.round = Math.max(smooth(ROUND[0], ROUND[1], Math.abs(span)), this.round);
      this.elapsed = 0;
    }
    dt = Math.min(Math.max(dt, 0), 1 / 30);
    if (this.elapsed < this.duration) {
      this.elapsed = Math.min(this.elapsed + dt, this.duration);
      const t = this.elapsed / this.duration;
      // A cubic from (from, startVelocity) to (to, at rest).
      const span = this.to - this.from;
      this.y =
        this.from + span * (3 * t * t - 2 * t ** 3) + this.startVelocity * this.duration * (t ** 3 - 2 * t * t + t);
      this.velocity = (span * (6 * t - 6 * t * t)) / this.duration + this.startVelocity * (3 * t * t - 4 * t + 1);
    }
    // The ends, in steps of at most 1/240 s so every frame rate moves them alike.
    const down = this.to >= this.from;
    const [upper, lower] = down ? [TRAIL, LEAD] : [LEAD, TRAIL];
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
      const toward = this.velocity / (Math.abs(this.velocity) + LEAN_SPEED);
      this.leanVelocity += (nw * nw * (toward - this.lean) - 2 * nz * nw * this.leanVelocity) * h;
      this.lean += this.leanVelocity * h;
      // The leading end drags the trailing one along past the stretch it holds, and pushes it
      // back past the squash.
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

const smooth = (e0: number, e1: number, x: number) => {
  const t = Math.min(1, Math.max(0, (x - e0) / (e1 - e0)));
  return t * t * (3 - 2 * t);
};

/** The glow colours at plate position `y`, blending between the two nearest tiles. */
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

// Icon colours by picture URL; null while loading or when the picture has none.
const MAX_ICON_CACHE = 128;
const iconCache = new Map<string, Glow | null>();

function rememberIcon(url: string, colors: Glow | null) {
  if (iconCache.has(url)) iconCache.delete(url);
  else if (iconCache.size >= MAX_ICON_CACHE) {
    const oldest = iconCache.keys().next().value;
    if (oldest !== undefined) iconCache.delete(oldest);
  }
  iconCache.set(url, colors);
}

function sampleIcon(url: string, done: () => void) {
  if (iconCache.has(url)) return;
  rememberIcon(url, null);
  const image = new Image();
  // The media CDN allows cross-origin reads, so the pixels can be sampled.
  image.crossOrigin = "anonymous";
  image.decoding = "async";
  image.onload = () => {
    try {
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = 24;
      const context = canvas.getContext("2d", { willReadFrequently: true });
      if (!context) return;
      context.drawImage(image, 0, 0, 24, 24);
      const colors = iconColors(context.getImageData(0, 0, 24, 24).data);
      if (colors) {
        rememberIcon(url, colors);
        done();
      }
    } catch {
      // A tainted or undecodable picture keeps the default glow.
    }
  };
  image.src = url;
}

const VERTEX = "attribute vec2 a; void main() { gl_Position = vec4(a, 0., 1.); }";
const FRAGMENT = `precision highp float;
uniform float uBuffer, uScale, uTop, uLeft, uRailW, uHalf, uRadius, uY, uUpper, uLower, uRound, uLean, uSince, uSeed, uTime;
uniform vec3 uA, uB, uSidebar;
uniform float uTiles[${MAX_TILES}];
uniform int uCount;
const float REACH = ${REACH.toFixed(1)};
const float SPILL = ${SPILL.toFixed(1)};
const float STRETCH = ${STRETCH.toFixed(1)};
const float WAIST = ${WAIST.toFixed(1)};
const float WAIST_SPREAD = ${WAIST_SPREAD.toFixed(1)};
const float BULGE = ${BULGE.toFixed(1)};
const float SWELL = ${SWELL.toFixed(1)};
const float LEAN_SHIFT = ${LEAN_SHIFT.toFixed(2)};
const float HEAD = ${HEAD.toFixed(1)};
const float TAPER = ${TAPER.toFixed(1)};
// |x| rounded off within a device pixel of zero, so the rim's line never gets thinner than a pixel
// and stays smooth instead of beading where pixel centres land on it.
float soft(float x) { float p = 1. / uScale; return sqrt(x * x + p * p) - p; }
float ss(float e0, float e1, float x) { float t = clamp((x - e0) / (e1 - e0), 0., 1.); return t * t * (3. - 2. * t); }
float sdBox(vec2 p, vec2 b, float r) { vec2 q = abs(p) - b + r; return length(max(q, 0.)) + min(max(q.x, q.y), 0.) - r; }
float smin(float a, float b, float k) { float h = clamp(.5 + .5 * (b - a) / k, 0., 1.); return mix(b, a, h) - k * h * (1. - h); }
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
void main() {
  vec2 p = vec2(gl_FragCoord.x, uBuffer - gl_FragCoord.y) / uScale + vec2(uLeft, uTop);
  float w = uRailW, h = uHalf, cx = w * .5;
  // Past the rail's edge is the spill: the edge's light, carried into the sidebar.
  float beyond = max(p.x - w, 0.);
  p.x = min(p.x, w);
  float qx = p.x - cx, qy = p.y - uY;
  // The cell: the resting tab, from just inside the rail's left edge out under the sidebar (its
  // right side reaching far under it, so near the rail only its top, bottom and left edges count),
  // spanning its two ends. Stretched, it pinches a waist in at its middle, as a cell does dividing;
  // squashed, it bulges.
  float len = uLower - uUpper;
  vec2 body = vec2((w + 44.) * .5, max(h + 5. + len * .5, h));
  float by = (uUpper + uLower) * .5, dy = p.y - by, across = dy / body.y;
  // Moving, its weight leans ahead: the swelling peaks toward the leading end, the waist slides back
  // toward the trailing one, and the trailing end tapers in. Leaning never swells the rim further
  // out than a long jump's round drop does.
  float lean = clamp(uLean, -1., 1.), peak = LEAN_SHIFT * lean;
  float u = (across - peak) / (across > peak ? 1. - peak : 1. + peak);
  float waistAt = dy + .3 * lean * max(body.y - h - 5., 0.);
  float bulge = BULGE * max(-len, 0.) + min(SWELL * ss(6., STRETCH, len) * uRound + HEAD * abs(lean), SWELL);
  float plate = sdBox(vec2(p.x - 6. - body.x, dy), body, uRadius + 2.)
    + WAIST * ss(6., STRETCH, len) * (1. - uRound) * exp(-(waistAt / WAIST_SPREAD) * (waistAt / WAIST_SPREAD))
    - bulge * max(1. - u * u, 0.)
    + TAPER * abs(lean) * ss(0., 1., -across * sign(lean));
  if (plate > 16. && p.x < w - 12.) { gl_FragColor = vec4(0.); return; }
  float shadow = 1.;
  for (int i = 0; i < ${MAX_TILES}; i++) {
    if (i >= uCount) break;
    float t = uTiles[i];
    // Those the cell covers cast none.
    float away = max(abs(t - by) - max(body.y - h - 5., 0.), 0.) / 22.;
    float other = 1. - exp(-away * away);
    float s = sdBox(vec2(p.x - cx - 1., p.y - t - 3.), vec2(h), uRadius);
    shadow = min(shadow, 1. - .7 * other * exp(-max(s, 0.) / 5.));
  }
  float d = smin(plate, w - p.x, 9.);
  float fill = 1. - ss(-.5, .5, d);
  float time = uTime;
  float n = fbm(vec2(p.x * .05 + time * .14, p.y * .05 - time * .1));
  float angle = atan(qy, qx);
  float m = clamp(.5 + .5 * sin(angle + time * .5) + (n - .5) * 1.2, 0., 1.);
  vec3 c = mix(uA, uB, m);
  float nearPlate = ss(16., -2., plate);
  float along = abs(p.y - uY);
  float trailOff = exp(-along / 70.) * (1. - ss(REACH * .6, REACH, along));
  float edge = max(nearPlate, trailOff * ss(w - 12., w - 1., p.x));
  float breathe = .85 + .15 * sin(time * 1.3);
  // The plate's inner light fades out before the rail's edge, so the plate meets the
  // sidebar in its exact colour; the rim's thin line stays.
  float blend = 1. - ss(w - 20., w - 1., p.x);
  float inner = d < 0. ? max(blend, ss(-2., 0., d)) : 1.;
  float wash = fill * nearPlate * (.12 + .3 * n) * breathe * shadow * exp(-length(vec2(qx, qy)) / 52.)
    * blend;
  float strength = edge * .95 * breathe * mix(1., shadow, .6);
  float rim = exp(-soft(d) / 1.3) * strength * inner;
  float haze = d >= 0. ? exp(-d / 10.) * nearPlate * .45 * breathe * shadow : 0.;
  // The arrival glint: from each selection's seed it starts anywhere round the plate and runs either
  // way at its own speed, a soft, wide patch broken up by noise along the rim, so it flickers rather
  // than sliding round as one clean highlight.
  float glintAt = uSeed * 6.2831855 + (uSeed < .5 ? -1. : 1.) * (2.4 + 2. * fract(uSeed * 7.31)) * uSince;
  float off = atan(sin(angle - glintAt), cos(angle - glintAt));
  float g = p.y * .09 + p.x * .05 + uSeed * 37. + uSince * .8, gi = floor(g), gt = g - gi;
  float grain = mix(hash(vec2(gi, 7.)), hash(vec2(gi + 1., 7.)), gt * gt * (3. - 2. * gt));
  float glint = exp(-off * off * 1.5) * (.35 + .65 * ss(.2, .75, grain)) * ss(0., .15, uSince) * (1. - ss(.3, .95, uSince))
    * nearPlate;
  if (beyond > 0.) {
    // The line's own falloff, then a long soft halo that is gone by SPILL, measured from the line
    // itself so the halo wraps round the tab's corners, where the line curves away from the edge.
    float x = soft(length(vec2(beyond, d)));
    float s = strength * (.45 * exp(-x / 1.3) + .55 * exp(-x / 6.)) * (1. - ss(SPILL - 6., SPILL, x));
    gl_FragColor = vec4(c * s, s);
    return;
  }
  // Inside the plate by the rail's edge, the halo the spill carries on past it, so the light
  // wraps round the tab's corners without a seam at the edge.
  float bend = d < 0. ? strength * .55 * exp(-soft(d) / 6.) * (1. - ss(SPILL - 6., SPILL, soft(d))) * (1. - blend) : 0.;
  // The glint mostly brightens the rim in its own colours, with only a touch of white.
  float light = wash + rim + haze + bend + glint * (rim * .5 + haze * .4);
  float white = glint * rim * .3;
  float alpha = clamp(fill + light + white, 0., 1.);
  // The light covers the plate rather than adding to it, so it shows on light themes too.
  float cover = 1. - min(light, 1.);
  gl_FragColor = vec4(min(uSidebar * fill * cover + c * light + white, vec3(alpha)), alpha);
}`;

const UNIFORMS = [
  "uBuffer",
  "uScale",
  "uTop",
  "uLeft",
  "uRailW",
  "uHalf",
  "uRadius",
  "uY",
  "uUpper",
  "uLower",
  "uRound",
  "uLean",
  "uSince",
  "uSeed",
  "uTime",
  "uA",
  "uB",
  "uSidebar",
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

/** Reads a CSS colour (any syntax) as linear 0..1 RGB, through a 2D canvas. */
function cssColor(value: string, probe: CanvasRenderingContext2D | null): Rgb {
  if (!probe) return [13 / 255, 14 / 255, 17 / 255];
  probe.fillStyle = "#0d0e11";
  probe.fillStyle = value;
  probe.clearRect(0, 0, 1, 1);
  probe.fillRect(0, 0, 1, 1);
  const [r, g, b] = probe.getImageData(0, 0, 1, 1).data;
  return [r / 255, g / 255, b / 255];
}

const SpaceGlow = memo(function SpaceGlow({ spaces, activeSpaceId }: { spaces: Space[]; activeSpaceId: string }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const spillCanvas = useRef<HTMLCanvasElement>(null);
  const kick = useRef<(prime?: boolean) => void>(() => {});

  useEffect(() => {
    const element = canvas.current;
    const spill = spillCanvas.current;
    const rail = element?.parentElement;
    if (!element || !spill || !rail) return;
    const setup = setUp(element);
    if (!setup) {
      rail.dataset.glow = "off";
      return;
    }
    // The spill draws with its own context of the same shader, over the sidebar beside the rail.
    const spillSetup = setUp(spill);
    let spillAt: [number, number] = [0, 0];
    const probe = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
    const reduced = matchMedia("(prefers-reduced-motion: reduce)");
    const colorScheme = matchMedia("(prefers-color-scheme: dark)");
    let spring: Glide | undefined;
    let selected: string | undefined;
    let since = 99;
    // The arrival glint's seed, drawn at each selection change.
    let seed = 0;
    // Whether the last frame ran at full rate; a glide out of the idle drift
    // starts from where it rests instead of a drift frame's long step.
    let fast = false;
    let primed = false;
    let frame = 0;
    let idleTimer: ReturnType<typeof setTimeout> | undefined;
    let last = 0;
    let sidebar: Rgb = [13 / 255, 14 / 255, 17 / 255];
    let themeDirty = true;
    let layoutDirty = true;
    // Cached rail/tile geometry so idle drift frames avoid DOM queries and reflows.
    let cachedTiles: number[] = [];
    let cachedColors: Glow[] = [];
    let cachedIndex = -1;
    let cachedId: string | undefined;
    let cachedContent = 1;
    let cachedWidth = 0;
    let cachedRailRect:
      | { top: number; bottom: number; left: number; clientTop: number; clientLeft: number; scrollTop: number }
      | undefined;
    let cachedSpillOrigin: [number, number] = [0, 0];
    let lastElemHeight = "";
    let lastElemTransform = "";
    let lastSpillHeight = "";
    let lastSpillTransform = "";
    let lastSpillClip = "";
    let lastHidden: boolean | undefined;
    const tileBuffer = new Float32Array(MAX_TILES);
    const active = () => !document.hidden && document.hasFocus();

    const cancelScheduled = () => {
      if (frame) {
        cancelAnimationFrame(frame);
        frame = 0;
      }
      if (idleTimer !== undefined) {
        clearTimeout(idleTimer);
        idleTimer = undefined;
      }
    };

    const readLayout = () => {
      // Batch all DOM layout reads together before any style mutations to avoid forced reflows.
      const items = [...rail.querySelectorAll<HTMLElement>(".space-rail-item")];
      cachedTiles = items.map((item) => item.offsetTop + item.offsetHeight / 2);
      cachedIndex = items.findIndex((item) => item.dataset.active === "true");
      cachedId = items[cachedIndex]?.dataset.spaceId;
      cachedColors = items.map((item) => {
        const url = item.dataset.icon;
        return (url && iconCache.get(url)) || DEFAULT_COLORS;
      });
      cachedWidth = rail.clientWidth;
      let content = 1;
      for (const child of rail.children) {
        if (child !== element && child !== spill && child instanceof HTMLElement) {
          content = Math.max(content, child.offsetTop + child.offsetHeight);
        }
      }
      cachedContent = content;
      if (spillSetup) {
        const box = rail.getBoundingClientRect();
        const at = spill.getBoundingClientRect();
        cachedRailRect = {
          top: box.top,
          bottom: box.bottom,
          left: box.left,
          clientTop: rail.clientTop,
          clientLeft: rail.clientLeft,
          scrollTop: rail.scrollTop,
        };
        cachedSpillOrigin = [at.left - spillAt[0], at.top - spillAt[1]];
      }
      layoutDirty = false;
    };

    const draw = (now: number) => {
      frame = 0;
      const dt = last ? Math.min(0.1, Math.max(0, (now - last) / 1000)) : 0;
      last = now;
      if (layoutDirty) readLayout();
      if (cachedIndex < 0 || !cachedWidth) {
        if (lastHidden !== true) {
          element.style.visibility = spill.style.visibility = "hidden";
          lastHidden = true;
        }
        spring = undefined;
        selected = undefined;
        return;
      }
      if (lastHidden !== false) {
        element.style.visibility = "";
        spill.style.visibility = spillSetup ? "" : "hidden";
        lastHidden = false;
      }
      const tiles = cachedTiles;
      const target = tiles[cachedIndex];
      const changed = cachedId !== selected;
      if (changed) {
        // The first selection appears in place; later ones travel and glint.
        if (selected !== undefined && !reduced.matches) {
          since = 0;
          seed = Math.random();
        }
        selected = cachedId;
      }
      let moving = false;
      if (!spring || reduced.matches) {
        spring = new Glide(target);
      } else {
        const step = fast ? Math.max(dt, primed || changed ? 1 / 120 : 0) : changed ? 1 / 120 : 0;
        moving = spring.step(target, step);
        since += step;
      }
      primed = false;
      fast = moving || since < 1.2;
      const { y, upper, lower, round, lean } = spring;

      const [a, b] = colorsAt(tiles, cachedColors, y);
      if (themeDirty) {
        sidebar = cssColor(getComputedStyle(rail).getPropertyValue("--surface-sidebar").trim(), probe);
        themeDirty = false;
      }

      // REACH around the cell; whole 64px steps, so a gliding cell seldom resizes the canvas.
      const content = cachedContent;
      const [bandTop, bandBottom] = [Math.min(y, upper) - REACH, Math.max(y, lower) + REACH];
      const band = Math.min(Math.ceil((bandBottom - bandTop) / 64) * 64, content);
      const top = Math.min(Math.max(0, bandTop), content - band);
      const width = cachedWidth;
      // Device pixels, so the line stays crisp at any zoom.
      const scale = Math.min(devicePixelRatio || 1, 4);
      let nearCount = 0;
      for (let i = 0; i < tiles.length && nearCount < MAX_TILES; i++) {
        if (Math.abs(tiles[i] - y) < REACH + 60) tileBuffer[nearCount++] = tiles[i];
      }
      const paint = (
        targetCanvas: HTMLCanvasElement,
        { gl, u }: NonNullable<typeof setup>,
        left: number,
        span: number,
        isSpill: boolean,
      ) => {
        const bufferWidth = Math.round(span * scale);
        const bufferHeight = Math.round(band * scale);
        if (targetCanvas.width !== bufferWidth || targetCanvas.height !== bufferHeight) {
          targetCanvas.width = bufferWidth;
          targetCanvas.height = bufferHeight;
        }
        const heightCss = `${band}px`;
        if (isSpill) {
          if (heightCss !== lastSpillHeight) {
            targetCanvas.style.height = heightCss;
            lastSpillHeight = heightCss;
          }
        } else if (heightCss !== lastElemHeight) {
          targetCanvas.style.height = heightCss;
          lastElemHeight = heightCss;
        }
        gl.viewport(0, 0, bufferWidth, bufferHeight);
        gl.uniform1f(u.uBuffer, bufferHeight);
        gl.uniform1f(u.uScale, scale);
        gl.uniform1f(u.uTop, top);
        gl.uniform1f(u.uLeft, left);
        gl.uniform1f(u.uRailW, width);
        gl.uniform1f(u.uHalf, TILE_HALF);
        gl.uniform1f(u.uRadius, TILE_RADIUS);
        gl.uniform1f(u.uY, y);
        gl.uniform1f(u.uUpper, upper);
        gl.uniform1f(u.uLower, lower);
        gl.uniform1f(u.uRound, round);
        gl.uniform1f(u.uLean, lean);
        gl.uniform1f(u.uSince, since);
        gl.uniform1f(u.uSeed, seed);
        // A frozen clock under reduced motion; a wrapped one keeps float precision.
        gl.uniform1f(u.uTime, reduced.matches ? 2 : (now / 1000) % 3600);
        gl.uniform3fv(u.uA, a);
        gl.uniform3fv(u.uB, b);
        gl.uniform3fv(u.uSidebar, sidebar);
        gl.uniform1fv(u.uTiles, tileBuffer);
        gl.uniform1i(u.uCount, nearCount);
        gl.clearColor(0, 0, 0, 0);
        gl.clear(gl.COLOR_BUFFER_BIT);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
      };
      const elemTransform = `translateY(${top}px)`;
      if (elemTransform !== lastElemTransform) {
        element.style.transform = elemTransform;
        lastElemTransform = elemTransform;
      }
      paint(element, setup, 0, width, false);
      if (spillSetup && cachedRailRect) {
        // The spill is fixed, outside the rail's scroll clip: placed beside the rail's edge level
        // with the band, it follows the rail's scroll by hand and stops at the rail's ends.
        const box = cachedRailRect;
        const spillBandTop = box.top + box.clientTop + top - box.scrollTop;
        spillAt = [box.left + box.clientLeft + width - cachedSpillOrigin[0], spillBandTop - cachedSpillOrigin[1]];
        const spillTransform = `translate(${spillAt[0]}px, ${spillAt[1]}px)`;
        if (spillTransform !== lastSpillTransform) {
          spill.style.transform = spillTransform;
          lastSpillTransform = spillTransform;
        }
        const above = Math.max(0, box.top - spillBandTop);
        const below = Math.max(0, spillBandTop + band - box.bottom);
        const spillClip = `inset(${above}px 0 ${below}px 0)`;
        if (spillClip !== lastSpillClip) {
          spill.style.clipPath = spillClip;
          lastSpillClip = spillClip;
        }
        paint(spill, spillSetup, width, SPILL, true);
      }

      // Full rate while the plate moves or the rim glints; then a slow drift at
      // ~20 fps using a timer (not a 60-120 Hz rAF spin), paused in the background.
      if (reduced.matches || !active()) return;
      if (fast) {
        schedule();
      } else {
        idleTimer = setTimeout(() => {
          idleTimer = undefined;
          if (!reduced.matches && active()) schedule();
        }, 48);
      }
    };
    const schedule = () => {
      if (!frame) frame = requestAnimationFrame(draw);
    };
    kick.current = (prime = false) => {
      layoutDirty = true;
      cancelScheduled();
      if (!active()) last = 0;
      if (prime && spring && !reduced.matches) {
        readLayout();
        if (cachedIndex >= 0 && cachedId !== selected && selected !== undefined) {
          since = 0;
          seed = Math.random();
          selected = cachedId;
          spring.step(cachedTiles[cachedIndex], 0);
          fast = true;
          primed = true;
          last = performance.now();
        }
      }
      schedule();
    };
    const wake = () => kick.current();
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
      attributeFilter: ["style", "class", "data-theme"],
    });
    const resize = new ResizeObserver(wake);
    resize.observe(rail);
    rail.addEventListener("scroll", wake, { passive: true });
    window.addEventListener("resize", wake);
    document.addEventListener("visibilitychange", wake);
    window.addEventListener("focus", wake);
    window.addEventListener("blur", onBlur);
    reduced.addEventListener("change", wake);
    colorScheme.addEventListener("change", onTheme);
    const lost = (event: Event) => event.preventDefault();
    element.addEventListener("webglcontextlost", lost);
    spill.addEventListener("webglcontextlost", lost);
    schedule();
    return () => {
      cancelScheduled();
      themeObserver.disconnect();
      resize.disconnect();
      rail.removeEventListener("scroll", wake);
      window.removeEventListener("resize", wake);
      document.removeEventListener("visibilitychange", wake);
      window.removeEventListener("focus", wake);
      window.removeEventListener("blur", onBlur);
      reduced.removeEventListener("change", wake);
      colorScheme.removeEventListener("change", onTheme);
      element.removeEventListener("webglcontextlost", lost);
      spill.removeEventListener("webglcontextlost", lost);
      // Release the contexts only once the canvases have left the page: React's development
      // remount runs this cleanup and then the effect again on the same canvases, which would
      // otherwise get their contexts back lost and switch the glow off.
      setTimeout(() => {
        if (!element.isConnected) setup.gl.getExtension("WEBGL_lose_context")?.loseContext();
        if (!spill.isConnected) spillSetup?.gl.getExtension("WEBGL_lose_context")?.loseContext();
      });
      kick.current = () => {};
      delete rail.dataset.glow;
    };
  }, []);

  useLayoutEffect(() => {
    for (const space of spaces) {
      const url = pictureSource(space.iconAsset, space.iconUrl);
      if (url) sampleIcon(url, () => kick.current());
    }
    kick.current(true);
  }, [spaces, activeSpaceId]);

  return (
    <>
      <canvas ref={canvas} className="space-glow" aria-hidden="true" />
      <canvas ref={spillCanvas} className="space-glow-spill" aria-hidden="true" />
    </>
  );
});

export default SpaceGlow;
