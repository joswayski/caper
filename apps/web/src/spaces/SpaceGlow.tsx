import { useEffect, useRef } from "react";
import { pictureSource } from "../account/pictures";
import type { Space } from "./client";

/*
 * The selected space's liquid glow in the space rail: a plate in the sidebar's
 * colour that melts out of the sidebar around the selected tile, rimmed in the
 * space icon's own colours. Switching spaces is a liquid merge: a drop pulls out
 * of the tab, glides to the new tile picking up the colours it passes, and sinks
 * into a tab welling up there; a light sweeps the rim once on arrival. A port of the native clients' reference,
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
/** How wide the gooey necks between the liquid's shapes are. */
const GOO = 16;
/** How far around the tabs a glide leaves and gathers into their light reaches. */
const TAB_REACH = 60;
/** Tiles near the plate that shape it or shade its light. */
const MAX_TILES = 16;
const TILE_HALF = 20;
const TILE_RADIUS = 13;

/**
 * The liquid's motion toward the selected tile. A drop glides eased out from the tab it leaves
 * (`from`) to the tab it gathers into (`to`): it leaves at speed and settles without overshoot,
 * longer for longer trips (about 0.28 s to the next tile, at most 0.42 s). A new target mid-flight
 * starts a new glide from where the drop is, keeping its speed when it already heads that way. A
 * step covers at most 1/30 s, so a frame the page was too busy to draw slows the glide rather than
 * making it jump.
 */
export class Glide {
  velocity = 0;
  /** Where the glide started and where it ends. */
  from: number;
  to: number;
  private startVelocity = 0;
  private elapsed = 0;
  private duration = 0;

  constructor(public y: number) {
    this.from = this.to = y;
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
      this.elapsed = 0;
    }
    this.elapsed = Math.min(this.elapsed + Math.min(Math.max(dt, 0), 1 / 30), this.duration);
    const t = this.duration > 0 ? this.elapsed / this.duration : 1;
    if (t >= 1) {
      Object.assign(this, new Glide(target));
      return false;
    }
    // A cubic from (from, startVelocity) to (to, at rest).
    const span = this.to - this.from;
    this.y =
      this.from + span * (3 * t * t - 2 * t ** 3) + this.startVelocity * this.duration * (t ** 3 - 2 * t * t + t);
    this.velocity = (span * (6 * t - 6 * t * t)) / this.duration + this.startVelocity * (3 * t * t - 4 * t + 1);
    return true;
  }
}

const smooth = (e0: number, e1: number, x: number) => {
  const t = Math.min(1, Math.max(0, (x - e0) / (e1 - e0)));
  return t * t * (3 - 2 * t);
};

/**
 * How big the glide's three parts are, 0 to 1: the tab it leaves, the drop travelling between,
 * and the tab it gathers into. The left tab drains back into the sidebar as the drop pulls away
 * from it; the drop swells out of it and sinks into the new tab, which wells up out of the sidebar
 * to meet it. At rest only the new tab is left, at full size.
 */
export function merge({ y, from, to }: Glide): Rgb {
  const span = to - from;
  const p = Math.abs(span) < 0.5 ? 1 : Math.min(1, Math.max(0, (y - from) / span));
  return [1 - smooth(0, 0.6, p), smooth(0, 0.2, p) * (1 - smooth(0.8, 1, p)), smooth(0.35, 1, p)];
}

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
const iconCache = new Map<string, Glow | null>();

function sampleIcon(url: string, done: () => void) {
  if (iconCache.has(url)) return;
  iconCache.set(url, null);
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
        iconCache.set(url, colors);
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
uniform float uBuffer, uScale, uTop, uLeft, uRailW, uHalf, uRadius, uY, uVelocity, uFrom, uTo, uSince, uTime;
uniform vec3 uA, uB, uSidebar, uMerge;
uniform float uTiles[${MAX_TILES}];
uniform int uCount;
const float REACH = ${REACH.toFixed(1)};
const float SPILL = ${SPILL.toFixed(1)};
const float GOO = ${GOO.toFixed(1)};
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
  // A liquid merge: the tab, from just inside the rail's left edge out under the sidebar, pulls a
  // drop out of itself that glides to the new tile and sinks into a tab welling up there, joined by
  // gooey necks while they are close. The tabs grow and shrink toward a point out in the sidebar,
  // so they melt in and out of it; the drop grows and shrinks about its own centre, inside the
  // tabs, and stretches as it speeds.
  vec2 tab = vec2((w + 4.) * .5, h + 5.);
  float r = uRadius + 2., right = w + 10., sink = w + 40., cTab = right - tab.x;
  float sl = uMerge.x, sd = uMerge.y, sg = uMerge.z;
  float plate = sdBox(vec2(p.x - sink - (cTab - sink) * sl, p.y - uFrom), tab * sl, r * sl);
  vec2 drop = vec2(tab.x, tab.y * (1. + .15 * ss(0., 800., abs(uVelocity)))) * sd;
  plate = smin(plate, sdBox(vec2(p.x - cTab, p.y - uY), drop, min(r * sd, drop.y)), GOO);
  plate = smin(plate, sdBox(vec2(p.x - sink - (cTab - sink) * sg, p.y - uTo), tab * sg, r * sg), GOO);
  if (plate > 16. && p.x < w - 12.) { gl_FragColor = vec4(0.); return; }
  float shadow = 1.;
  for (int i = 0; i < ${MAX_TILES}; i++) {
    if (i >= uCount) break;
    float t = uTiles[i];
    // The tiles the glide leaves and gathers into, and those the drop covers, cast none.
    float away = min(max(abs(t - uY) - tab.y * sd, 0.), min(abs(t - uFrom), abs(t - uTo))) / 22.;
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
  float rim = exp(-soft(d) / 1.3) * edge * .95 * breathe * mix(1., shadow, .6) * inner;
  float haze = d >= 0. ? exp(-d / 10.) * nearPlate * .45 * breathe * shadow : 0.;
  float sweepAt = -1.5707964 + uSince * 7.;
  float off = atan(sin(angle - sweepAt), cos(angle - sweepAt));
  float sweep = exp(-off * off * 5.) * (1. - ss(.2, 1.1, uSince)) * nearPlate;
  if (beyond > 0.) {
    // The line's own falloff, then a long soft halo that is gone by SPILL.
    float x = soft(beyond);
    float s = rim * (.45 * exp(-x / 1.3) + .55 * exp(-x / 6.)) * (1. - ss(SPILL - 6., SPILL, x));
    gl_FragColor = vec4(c * s, s);
    return;
  }
  float light = wash + rim + haze;
  float white = sweep * (rim * 1.3 + haze);
  float alpha = clamp(fill + light + sweep * rim, 0., 1.);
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
  "uVelocity",
  "uFrom",
  "uTo",
  "uMerge",
  "uSince",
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

export default function SpaceGlow({ spaces, activeSpaceId }: { spaces: Space[]; activeSpaceId: string }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const spillCanvas = useRef<HTMLCanvasElement>(null);
  const kick = useRef<() => void>(() => {});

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
    let spillAt = [0, 0];
    const probe = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
    const reduced = matchMedia("(prefers-reduced-motion: reduce)");
    let spring: Glide | undefined;
    let selected: string | undefined;
    let since = 99;
    // Whether the last frame ran at full rate; a glide out of the idle drift
    // starts from where it rests instead of a drift frame's long step.
    let fast = false;
    let frame = 0;
    let last = 0;
    let drawn = 0;
    let sidebar: Rgb = [13 / 255, 14 / 255, 17 / 255];
    let sidebarRead = -Infinity;
    const active = () => !document.hidden && document.hasFocus();

    const draw = (now: number) => {
      frame = 0;
      const dt = last ? Math.min(0.1, (now - last) / 1000) : 0;
      last = now;
      const items = [...rail.querySelectorAll<HTMLElement>(".space-rail-item")];
      const tiles = items.map((item) => item.offsetTop + item.offsetHeight / 2);
      const index = items.findIndex((item) => item.dataset.active === "true");
      const id = items[index]?.dataset.spaceId;
      if (index < 0 || !rail.clientWidth) {
        element.style.visibility = spill.style.visibility = "hidden";
        spring = undefined;
        selected = undefined;
        return;
      }
      element.style.visibility = "";
      spill.style.visibility = spillSetup ? "" : "hidden";
      const target = tiles[index];
      if (id !== selected) {
        // The first selection appears in place; later ones travel and sweep.
        if (selected !== undefined && !reduced.matches) since = 0;
        selected = id;
      }
      let moving = false;
      if (!spring || reduced.matches) {
        spring = new Glide(target);
      } else {
        const step = fast ? dt : 0;
        moving = spring.step(target, step);
        since += step;
      }
      fast = moving || since < 1.2;
      const { y, velocity, from, to } = spring;
      const sizes = merge(spring);

      const colors = items.map((item) => {
        const url = item.dataset.icon;
        return (url && iconCache.get(url)) || DEFAULT_COLORS;
      });
      const [a, b] = colorsAt(tiles, colors, y);
      if (now - sidebarRead > 1000) {
        sidebar = cssColor(getComputedStyle(rail).getPropertyValue("--surface-sidebar").trim(), probe);
        sidebarRead = now;
      }

      // Only a band around the plate is drawn, kept inside the rail's content so
      // it never lengthens the rail's scroll.
      let content = 1;
      for (const child of rail.children) {
        if (child !== element && child !== spill && child instanceof HTMLElement) {
          content = Math.max(content, child.offsetTop + child.offsetHeight);
        }
      }
      // REACH around the drop, and the tabs it leaves and gathers into while they show; whole 64px
      // steps, so a gliding liquid seldom resizes the canvas.
      let [bandTop, bandBottom] = [y - REACH, y + REACH];
      for (const [tab, size] of [
        [from, sizes[0]],
        [to, sizes[2]],
      ]) {
        if (size > 0)
          [bandTop, bandBottom] = [Math.min(bandTop, tab - TAB_REACH), Math.max(bandBottom, tab + TAB_REACH)];
      }
      const band = Math.min(Math.ceil((bandBottom - bandTop) / 64) * 64, content);
      const top = Math.min(Math.max(0, bandTop), content - band);
      const width = rail.clientWidth;
      // Device pixels, so the line stays crisp at any zoom.
      const scale = Math.min(devicePixelRatio || 1, 4);
      const near = tiles.filter((tile) => Math.abs(tile - y) < REACH + 60).slice(0, MAX_TILES);
      const list = new Float32Array(MAX_TILES);
      list.set(near);
      const paint = (target: HTMLCanvasElement, { gl, u }: NonNullable<typeof setup>, left: number, span: number) => {
        const bufferWidth = Math.round(span * scale);
        const bufferHeight = Math.round(band * scale);
        if (target.width !== bufferWidth || target.height !== bufferHeight) {
          target.width = bufferWidth;
          target.height = bufferHeight;
        }
        target.style.height = `${band}px`;
        gl.viewport(0, 0, bufferWidth, bufferHeight);
        gl.uniform1f(u.uBuffer, bufferHeight);
        gl.uniform1f(u.uScale, scale);
        gl.uniform1f(u.uTop, top);
        gl.uniform1f(u.uLeft, left);
        gl.uniform1f(u.uRailW, width);
        gl.uniform1f(u.uHalf, TILE_HALF);
        gl.uniform1f(u.uRadius, TILE_RADIUS);
        gl.uniform1f(u.uY, y);
        gl.uniform1f(u.uVelocity, velocity);
        gl.uniform1f(u.uFrom, from);
        gl.uniform1f(u.uTo, to);
        gl.uniform3fv(u.uMerge, sizes);
        gl.uniform1f(u.uSince, since);
        // A frozen clock under reduced motion; a wrapped one keeps float precision.
        gl.uniform1f(u.uTime, reduced.matches ? 2 : (now / 1000) % 3600);
        gl.uniform3fv(u.uA, a);
        gl.uniform3fv(u.uB, b);
        gl.uniform3fv(u.uSidebar, sidebar);
        gl.uniform1fv(u.uTiles, list);
        gl.uniform1i(u.uCount, near.length);
        gl.clearColor(0, 0, 0, 0);
        gl.clear(gl.COLOR_BUFFER_BIT);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
      };
      element.style.transform = `translateY(${top}px)`;
      paint(element, setup, 0, width);
      if (spillSetup) {
        // The spill is fixed, outside the rail's scroll clip: placed beside the rail's edge level
        // with the band, it follows the rail's scroll by hand and stops at the rail's ends.
        const box = rail.getBoundingClientRect();
        const at = spill.getBoundingClientRect();
        const origin = [at.left - spillAt[0], at.top - spillAt[1]];
        const bandTop = box.top + rail.clientTop + top - rail.scrollTop;
        spillAt = [box.left + rail.clientLeft + width - origin[0], bandTop - origin[1]];
        spill.style.transform = `translate(${spillAt[0]}px, ${spillAt[1]}px)`;
        const above = Math.max(0, box.top - bandTop);
        const below = Math.max(0, bandTop + band - box.bottom);
        spill.style.clipPath = `inset(${above}px 0 ${below}px 0)`;
        paint(spill, spillSetup, width, SPILL);
      }
      drawn = now;

      // Full rate while the plate moves or the light sweeps; then a slow drift at
      // about 20 fps, paused while the window is in the background.
      if (reduced.matches || !active()) return;
      if (fast) schedule();
      else
        frame = requestAnimationFrame(function idle(time) {
          if (time - drawn < 48) frame = requestAnimationFrame(idle);
          else draw(time);
        });
    };
    const schedule = () => {
      if (!frame) frame = requestAnimationFrame(draw);
    };
    kick.current = () => {
      if (frame) cancelAnimationFrame(frame);
      frame = 0;
      if (!active()) last = 0;
      schedule();
    };
    const wake = () => kick.current();
    const resize = new ResizeObserver(wake);
    resize.observe(rail);
    rail.addEventListener("scroll", wake, { passive: true });
    window.addEventListener("resize", wake);
    document.addEventListener("visibilitychange", wake);
    window.addEventListener("focus", wake);
    reduced.addEventListener("change", wake);
    const lost = (event: Event) => event.preventDefault();
    element.addEventListener("webglcontextlost", lost);
    schedule();
    return () => {
      cancelAnimationFrame(frame);
      resize.disconnect();
      rail.removeEventListener("scroll", wake);
      window.removeEventListener("resize", wake);
      document.removeEventListener("visibilitychange", wake);
      window.removeEventListener("focus", wake);
      reduced.removeEventListener("change", wake);
      element.removeEventListener("webglcontextlost", lost);
      kick.current = () => {};
      delete rail.dataset.glow;
    };
  }, []);

  useEffect(() => {
    for (const space of spaces) {
      const url = pictureSource(space.iconAsset, space.iconUrl);
      if (url) sampleIcon(url, () => kick.current());
    }
    kick.current();
  }, [spaces, activeSpaceId]);

  return (
    <>
      <canvas ref={canvas} className="space-glow" aria-hidden="true" />
      <canvas ref={spillCanvas} className="space-glow-spill" aria-hidden="true" />
    </>
  );
}
