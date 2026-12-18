import {
  buildCaperBodyPath,
  buildCaperShinePath,
  buildCaperTopShinePath,
  deformCaperPoint,
  type CubicSegment,
  type Point2D,
  type SquishyCaperState,
} from "./squishy-caper";

export type SquishyVariant =
  | "caper"
  | "mac"
  | "windows"
  | "linux"
  | "iphone"
  | "android"
  | "server"
  | "sweeper"
  | "opensource";

export interface VariantLayerPath {
  d: string;
  className: string;
  opacity?: number;
}

export interface VariantFaceLayout {
  offsetX: number;
  offsetY: number;
  scale: number;
}

const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));

function mapContour(
  state: SquishyCaperState,
  start: Point2D,
  segments: readonly CubicSegment[],
  cx: number,
  cy: number,
  radius: number,
  shiftX = 0,
  shiftY = 0,
): string {
  const pt = (p: Point2D) => {
    const d = deformCaperPoint(state, p.x + shiftX, p.y + shiftY);
    return `${(cx + d.x * radius).toFixed(2)} ${(cy + d.y * radius).toFixed(2)}`;
  };
  let d = `M ${pt(start)}`;
  for (const seg of segments) {
    d += ` C ${pt(seg.c1)}, ${pt(seg.c2)}, ${pt(seg.to)}`;
  }
  return `${d} Z`;
}

function roundedRectContour(
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
): { start: Point2D; segments: CubicSegment[] } {
  const k = r * 0.55228;
  const x0 = x;
  const x1 = x + w;
  const y0 = y;
  const y1 = y + h;
  return {
    start: { x: x0 + r, y: y0 },
    segments: [
      {
        c1: { x: x0 + r + (w - 2 * r) / 3, y: y0 },
        c2: { x: x1 - r - (w - 2 * r) / 3, y: y0 },
        to: { x: x1 - r, y: y0 },
      },
      { c1: { x: x1 - r + k, y: y0 }, c2: { x: x1, y: y0 + r - k }, to: { x: x1, y: y0 + r } },
      {
        c1: { x: x1, y: y0 + r + (h - 2 * r) / 3 },
        c2: { x: x1, y: y1 - r - (h - 2 * r) / 3 },
        to: { x: x1, y: y1 - r },
      },
      { c1: { x: x1, y: y1 - r + k }, c2: { x: x1 - r + k, y: y1 }, to: { x: x1 - r, y: y1 } },
      {
        c1: { x: x1 - r - (w - 2 * r) / 3, y: y1 },
        c2: { x: x0 + r + (w - 2 * r) / 3, y: y1 },
        to: { x: x0 + r, y: y1 },
      },
      { c1: { x: x0 + r - k, y: y1 }, c2: { x: x0, y: y1 - r + k }, to: { x: x0, y: y1 - r } },
      {
        c1: { x: x0, y: y1 - r - (h - 2 * r) / 3 },
        c2: { x: x0, y: y0 + r + (h - 2 * r) / 3 },
        to: { x: x0, y: y0 + r },
      },
      { c1: { x: x0, y: y0 + r - k }, c2: { x: x0 + r - k, y: y0 }, to: { x: x0 + r, y: y0 } },
    ],
  };
}

function ellipseContour(
  cx: number,
  cy: number,
  rx: number,
  ry: number,
  rotRad = 0,
): { start: Point2D; segments: CubicSegment[] } {
  const k = 0.55228;
  const cos = Math.cos(rotRad);
  const sin = Math.sin(rotRad);
  const rot = (x: number, y: number): Point2D => ({
    x: cx + x * cos - y * sin,
    y: cy + x * sin + y * cos,
  });
  return {
    start: rot(0, -ry),
    segments: [
      { c1: rot(rx * k, -ry), c2: rot(rx, -ry * k), to: rot(rx, 0) },
      { c1: rot(rx, ry * k), c2: rot(rx * k, ry), to: rot(0, ry) },
      { c1: rot(-rx * k, ry), c2: rot(-rx, ry * k), to: rot(-rx, 0) },
      { c1: rot(-rx, -ry * k), c2: rot(-rx * k, -ry), to: rot(0, -ry) },
    ],
  };
}

// 1. Apple-Caper (Mac) normalized silhouette in [-1, 1]
const MAC_START: Point2D = { x: -0.02, y: -0.62 };
const MAC_SEGMENTS: readonly CubicSegment[] = [
  { c1: { x: -0.34, y: -0.78 }, c2: { x: -0.88, y: -0.62 }, to: { x: -0.92, y: -0.06 } },
  { c1: { x: -0.96, y: 0.54 }, c2: { x: -0.58, y: 0.94 }, to: { x: -0.22, y: 0.94 } },
  { c1: { x: -0.08, y: 0.94 }, c2: { x: -0.04, y: 0.86 }, to: { x: 0.03, y: 0.86 } },
  { c1: { x: 0.1, y: 0.86 }, c2: { x: 0.16, y: 0.94 }, to: { x: 0.28, y: 0.94 } },
  { c1: { x: 0.6, y: 0.94 }, c2: { x: 0.86, y: 0.64 }, to: { x: 0.94, y: 0.34 } },
  // Iconic side bite
  { c1: { x: 0.64, y: 0.26 }, c2: { x: 0.6, y: -0.14 }, to: { x: 0.88, y: -0.28 } },
  { c1: { x: 0.74, y: -0.6 }, c2: { x: 0.38, y: -0.76 }, to: { x: 0.06, y: -0.62 } },
  { c1: { x: 0.02, y: -0.6 }, c2: { x: 0, y: -0.6 }, to: { x: -0.02, y: -0.62 } },
];

// 2. Tux-Caper (Linux) normalized silhouette
const LINUX_START: Point2D = { x: 0, y: -0.92 };
const LINUX_SEGMENTS: readonly CubicSegment[] = [
  { c1: { x: -0.44, y: -0.92 }, c2: { x: -0.68, y: -0.6 }, to: { x: -0.72, y: -0.1 } },
  { c1: { x: -0.78, y: 0.52 }, c2: { x: -0.54, y: 0.88 }, to: { x: 0, y: 0.88 } },
  { c1: { x: 0.54, y: 0.88 }, c2: { x: 0.78, y: 0.52 }, to: { x: 0.72, y: -0.1 } },
  { c1: { x: 0.68, y: -0.6 }, c2: { x: 0.44, y: -0.92 }, to: { x: 0, y: -0.92 } },
];

// 3. Pocket-Caper (iPhone) normalized silhouette
const IPHONE_CONTOUR = roundedRectContour(-0.66, -0.98, 1.32, 1.96, 0.34);

// 4. Bot-Caper (Android) normalized dome head
const ANDROID_START: Point2D = { x: -0.96, y: 0.54 };
const ANDROID_SEGMENTS: readonly CubicSegment[] = [
  { c1: { x: -0.96, y: -0.32 }, c2: { x: -0.56, y: -0.74 }, to: { x: 0, y: -0.74 } },
  { c1: { x: 0.56, y: -0.74 }, c2: { x: 0.96, y: -0.32 }, to: { x: 0.96, y: 0.54 } },
  { c1: { x: 0.96, y: 0.72 }, c2: { x: 0.84, y: 0.82 }, to: { x: 0.66, y: 0.82 } },
  { c1: { x: 0.22, y: 0.82 }, c2: { x: -0.22, y: 0.82 }, to: { x: -0.66, y: 0.82 } },
  { c1: { x: -0.84, y: 0.82 }, c2: { x: -0.96, y: 0.72 }, to: { x: -0.96, y: 0.54 } },
];

// 5. Window-Caper (Windows) 4 panes
const WIN_PANES = [
  { rect: roundedRectContour(-0.9, -0.86, 0.82, 0.8, 0.22), dirX: -1, dirY: -1 },
  { rect: roundedRectContour(0.08, -0.92, 0.86, 0.86, 0.22), dirX: 1, dirY: -1 },
  { rect: roundedRectContour(-0.88, 0.08, 0.82, 0.82, 0.22), dirX: -1, dirY: 1 },
  { rect: roundedRectContour(0.08, 0.08, 0.86, 0.88, 0.22), dirX: 1, dirY: 1 },
] as const;

// 6. Server-Caper (Center Caper Server rack chassis)
const SERVER_CONTOUR = roundedRectContour(-0.82, -0.9, 1.64, 1.8, 0.4);

export function variantFaceLayout(variant: SquishyVariant): VariantFaceLayout {
  switch (variant) {
    case "mac":
      return { offsetX: -0.1, offsetY: 0.06, scale: 0.94 };
    case "windows":
      return { offsetX: 0, offsetY: -0.02, scale: 0.96 };
    case "linux":
      return { offsetX: 0, offsetY: -0.24, scale: 0.82 };
    case "iphone":
      return { offsetX: 0, offsetY: -0.02, scale: 0.82 };
    case "android":
      return { offsetX: 0, offsetY: 0.14, scale: 0.98 };
    case "server":
      return { offsetX: 0, offsetY: -0.28, scale: 0.8 };
    case "sweeper":
      return { offsetX: -0.05, offsetY: -0.02, scale: 0.96 };
    case "opensource":
      return { offsetX: 0, offsetY: 0.12, scale: 0.96 };
    default:
      return { offsetX: 0, offsetY: 0, scale: 1 };
  }
}

export function buildVariantBodyPath(
  variant: SquishyVariant,
  state: SquishyCaperState,
  cx: number,
  cy: number,
  radius: number,
): string {
  switch (variant) {
    case "mac":
      return mapContour(state, MAC_START, MAC_SEGMENTS, cx, cy, radius);
    case "linux":
      return mapContour(state, LINUX_START, LINUX_SEGMENTS, cx, cy, radius);
    case "iphone":
      return mapContour(state, IPHONE_CONTOUR.start, IPHONE_CONTOUR.segments, cx, cy, radius);
    case "android":
      return mapContour(state, ANDROID_START, ANDROID_SEGMENTS, cx, cy, radius);
    case "server":
      return mapContour(state, SERVER_CONTOUR.start, SERVER_CONTOUR.segments, cx, cy, radius);
    case "windows": {
      // Subtle clockwise floating 4-pane ripple + elastic spread when stretched
      const pullMag = Math.hypot(state.pullX, state.pullY);
      const baseSpread = clamp(pullMag * 0.09 + Math.max(0, state.squish + state.idleSquish) * 0.06, 0, 0.16);
      const order = [0, 1, 3, 2];
      return WIN_PANES.map((pane, idx) => {
        const wave = state.reducedMotion
          ? 0
          : Math.max(0, Math.sin(state.elapsed * 1.9 - order[idx] * 1.1)) ** 2 * 0.055;
        const spread = clamp(baseSpread + wave, 0, 0.18);
        return mapContour(
          state,
          pane.rect.start,
          pane.rect.segments,
          cx,
          cy,
          radius,
          pane.dirX * spread,
          pane.dirY * spread,
        );
      }).join(" ");
    }
    default:
      return buildCaperBodyPath(state, cx, cy, radius);
  }
}

export function buildVariantTopShine(
  variant: SquishyVariant,
  state: SquishyCaperState,
  cx: number,
  cy: number,
  radius: number,
): string {
  if (variant === "caper" || variant === "sweeper" || variant === "opensource") {
    return buildCaperTopShinePath(state, cx, cy, radius);
  }
  const map = (x: number, y: number) => {
    const d = deformCaperPoint(state, x, y, 0.02);
    return `${(cx + d.x * radius).toFixed(2)} ${(cy + d.y * radius).toFixed(2)}`;
  };
  if (variant === "mac") {
    return `M ${map(-0.62, -0.24)} C ${map(-0.6, -0.46)}, ${map(-0.44, -0.58)}, ${map(-0.24, -0.58)}`;
  }
  if (variant === "windows") {
    return `M ${map(-0.68, -0.64)} C ${map(-0.56, -0.72)}, ${map(-0.38, -0.74)}, ${map(-0.24, -0.72)}`;
  }
  if (variant === "linux") {
    return `M ${map(-0.42, -0.58)} C ${map(-0.32, -0.74)}, ${map(-0.16, -0.8)}, ${map(0, -0.8)}`;
  }
  if (variant === "iphone") {
    return `M ${map(-0.48, -0.62)} C ${map(-0.46, -0.76)}, ${map(-0.36, -0.84)}, ${map(-0.22, -0.84)}`;
  }
  if (variant === "server") {
    return `M ${map(-0.56, -0.7)} C ${map(-0.32, -0.78)}, ${map(0.18, -0.78)}, ${map(0.46, -0.7)}`;
  }
  return `M ${map(-0.62, -0.26)} C ${map(-0.5, -0.48)}, ${map(-0.3, -0.6)}, ${map(-0.08, -0.62)}`;
}

export function buildVariantShine(
  variant: SquishyVariant,
  state: SquishyCaperState,
  cx: number,
  cy: number,
  radius: number,
): string {
  if (variant === "caper" || variant === "sweeper" || variant === "opensource") {
    return buildCaperShinePath(state, cx, cy, radius);
  }
  if (variant === "windows" || variant === "iphone" || variant === "server") return "";
  const map = (x: number, y: number) => {
    const d = deformCaperPoint(state, x, y, 0.03);
    return `${(cx + d.x * radius).toFixed(2)} ${(cy + d.y * radius).toFixed(2)}`;
  };
  if (variant === "mac") {
    return `M ${map(0.74, 0.44)} C ${map(0.68, 0.58)}, ${map(0.56, 0.72)}, ${map(0.42, 0.78)}`;
  }
  if (variant === "linux") {
    return `M ${map(0.56, 0.34)} C ${map(0.52, 0.5)}, ${map(0.42, 0.64)}, ${map(0.28, 0.72)}`;
  }
  return `M ${map(0.78, 0.36)} C ${map(0.76, 0.5)}, ${map(0.7, 0.62)}, ${map(0.58, 0.68)}`;
}

/**
 * Custom per-platform secondary animated parts rendered BEHIND the main body
 * (Linux flapping flippers & feet, Android springy antennae, iPhone buttons, Mac swaying leaf).
 */
export function buildVariantBackLayers(
  variant: SquishyVariant,
  state: SquishyCaperState,
  cx: number,
  cy: number,
  radius: number,
): VariantLayerPath[] {
  if (variant === "mac") {
    // Articulated apple leaf gently rustling + responding to drag velocity + hop
    const rustle = state.reducedMotion
      ? 0
      : Math.sin(state.elapsed * 1.9) * 0.13 + Math.sin(state.elapsed * 3.8) * 0.03;
    const sway = clamp(rustle - state.pullVx * 0.08 - state.spin * 0.35 - state.pullX * 0.2, -0.45, 0.45);
    const lift = clamp(Math.abs(rustle) * 0.5 - state.hopY * 0.55 - state.pullVy * 0.04, -0.2, 0.25);
    const leafStart: Point2D = { x: 0.04, y: -0.64 };
    const leafSegs: CubicSegment[] = [
      {
        c1: { x: 0.06 + sway * 0.3, y: -0.96 - lift },
        c2: { x: 0.34 + sway * 0.85, y: -1.1 - lift },
        to: { x: 0.5 + sway, y: -1.04 - lift * 0.8 },
      },
      {
        c1: { x: 0.44 + sway * 0.65, y: -0.78 - lift * 0.4 },
        c2: { x: 0.24 + sway * 0.2, y: -0.64 },
        to: { x: 0.04, y: -0.64 },
      },
    ];
    return [{ d: mapContour(state, leafStart, leafSegs, cx, cy, radius), className: "squishy-variant-accent" }];
  }

  if (variant === "windows") {
    // Soft green bridge behind the center cross-gap so Windows Caper's eyes and smile stay crisp
    const bridge = ellipseContour(0, -0.02, 0.34, 0.26, 0);
    return [
      { d: mapContour(state, bridge.start, bridge.segments, cx, cy, radius), className: "squishy-variant-bridge" },
    ];
  }

  if (variant === "linux") {
    // Gentle penguin flipper sway & subtle foot tap during waddle
    const energy = Math.min(
      1,
      Math.hypot(state.pullX, state.pullY) + Math.abs(state.squish) + Math.abs(state.spinV) * 0.12,
    );
    const flapWave = state.reducedMotion
      ? 0
      : Math.sin(state.elapsed * (state.mood !== "idle" ? 16 : 4.2)) * (0.14 + energy * 0.34);
    const hopFlap = -state.hopY * 1.3;
    const flapAngle = clamp(0.42 + flapWave + hopFlap, 0.08, 1.15);
    const footWiggle = state.reducedMotion ? 0 : Math.sin(state.elapsed * 5.4) * (0.075 + energy * 0.12);

    const leftFlipper = ellipseContour(-0.84, 0.14 - hopFlap * 0.2, 0.22, 0.42, flapAngle);
    const rightFlipper = ellipseContour(0.84, 0.14 - hopFlap * 0.2, 0.22, 0.42, -flapAngle);
    const leftFoot = ellipseContour(-0.36, 0.92, 0.28, 0.14, -0.14 + footWiggle);
    const rightFoot = ellipseContour(0.36, 0.92, 0.28, 0.14, 0.14 - footWiggle);

    return [
      {
        d: mapContour(state, leftFlipper.start, leftFlipper.segments, cx, cy, radius),
        className: "squishy-variant-shade",
      },
      {
        d: mapContour(state, rightFlipper.start, rightFlipper.segments, cx, cy, radius),
        className: "squishy-variant-shade",
      },
      { d: mapContour(state, leftFoot.start, leftFoot.segments, cx, cy, radius), className: "squishy-variant-accent" },
      {
        d: mapContour(state, rightFoot.start, rightFoot.segments, cx, cy, radius),
        className: "squishy-variant-accent",
      },
    ];
  }

  if (variant === "iphone") {
    const volUp = roundedRectContour(-0.74, -0.44, 0.1, 0.26, 0.04);
    const volDown = roundedRectContour(-0.74, -0.1, 0.1, 0.26, 0.04);
    const power = roundedRectContour(0.64, -0.28, 0.1, 0.34, 0.04);
    return [
      { d: mapContour(state, volUp.start, volUp.segments, cx, cy, radius), className: "squishy-variant-shade" },
      { d: mapContour(state, volDown.start, volDown.segments, cx, cy, radius), className: "squishy-variant-shade" },
      { d: mapContour(state, power.start, power.segments, cx, cy, radius), className: "squishy-variant-shade" },
    ];
  }

  if (variant === "android") {
    // Subtle independent radar antennae wiggle on head-tilt
    const twitchL = state.reducedMotion
      ? 0
      : Math.sin(state.elapsed * 2.1) * 0.11 + Math.sin(state.elapsed * 4.8) * 0.035;
    const twitchR = state.reducedMotion
      ? 0
      : Math.sin(state.elapsed * 2.3 + 1.5) * 0.11 - Math.cos(state.elapsed * 4.5) * 0.035;
    const lagX = clamp(-state.pullVx * 0.08 - state.spinV * 0.04 - state.pullX * 0.18, -0.45, 0.45);
    const lagY = clamp(-state.pullVy * 0.06 - state.hopY * 0.5, -0.25, 0.25);
    const pt = (x: number, y: number) => {
      const d = deformCaperPoint(state, x, y);
      return `${(cx + d.x * radius).toFixed(2)} ${(cy + d.y * radius).toFixed(2)}`;
    };
    const leftD = `M ${pt(-0.42, -0.54)} Q ${pt(-0.54 + (lagX + twitchL) * 0.45, -0.82 + lagY * 0.5)} ${pt(-0.68 + lagX + twitchL, -1.02 + lagY)}`;
    const rightD = `M ${pt(0.42, -0.54)} Q ${pt(0.54 + (lagX + twitchR) * 0.45, -0.82 + lagY * 0.5)} ${pt(0.68 + lagX + twitchR, -1.02 + lagY)}`;
    return [
      { d: leftD, className: "squishy-variant-antenna" },
      { d: rightD, className: "squishy-variant-antenna" },
    ];
  }

  if (variant === "sweeper") {
    // Grounded dustpan at bottom-left + tiny clutter bits swept smoothly into it
    const toPx = (x: number, y: number) => `${(cx + x * radius).toFixed(2)} ${(cy + y * radius).toFixed(2)}`;
    const panTray =
      `M ${toPx(-1.28, 0.86)} L ${toPx(-0.62, 0.96)} Q ${toPx(-0.56, 1.04)} ${toPx(-0.66, 1.06)} ` +
      `L ${toPx(-1.26, 1.06)} Q ${toPx(-1.34, 1.05)} ${toPx(-1.32, 0.94)} Z`;
    const panLip = `M ${toPx(-0.64, 0.96)} L ${toPx(-0.52, 1.05)} L ${toPx(-0.66, 1.06)} Z`;
    const panHandle = `M ${toPx(-1.24, 0.9)} L ${toPx(-1.46, 0.54)}`;

    const layers: VariantLayerPath[] = [
      { d: panHandle, className: "squishy-variant-pan-handle" },
      { d: panTray, className: "squishy-variant-pan" },
      { d: panLip, className: "squishy-variant-pan-lip" },
    ];

    // 3 little clutter scraps sweeping leftward into the dustpan
    const baseT = state.reducedMotion ? 0.35 : state.elapsed * 0.52;
    const specks = [
      { phase: 0, y: 0.98, r: 0.065 },
      { phase: 0.33, y: 0.93, r: 0.05 },
      { phase: 0.67, y: 1.01, r: 0.055 },
    ];
    for (const s of specks) {
      const p = (baseT + s.phase) % 1;
      const ease = p * p * (3 - 2 * p);
      const sx = 0.28 - ease * 1.02;
      const sy = s.y - Math.sin(p * Math.PI) * 0.1;
      const fade = p < 0.14 ? p / 0.14 : p > 0.78 ? (1 - p) / 0.22 : 1;
      const rx = s.r * radius;
      const ry = s.r * 0.72 * radius;
      const px = cx + sx * radius;
      const py = cy + sy * radius;
      const speckD = `M ${(px - rx).toFixed(2)} ${py.toFixed(2)} a ${rx.toFixed(2)} ${ry.toFixed(2)} 0 1 0 ${(rx * 2).toFixed(2)} 0 a ${rx.toFixed(2)} ${ry.toFixed(2)} 0 1 0 ${(-rx * 2).toFixed(2)} 0`;
      layers.push({ d: speckD, className: "squishy-variant-dust", opacity: clamp(fade * 0.85, 0, 0.85) });
    }
    return layers;
  }

  if (variant === "server") {
    // Two flexible server rack blade bays, vent strips, and live-blinking emerald LEDs
    // that deform directly with the jelly body and flash brighter on every squish/message!
    const bayTop = roundedRectContour(-0.6, 0.14, 1.2, 0.24, 0.12);
    const bayBot = roundedRectContour(-0.6, 0.46, 1.2, 0.24, 0.12);
    const ledTop = ellipseContour(-0.4, 0.26, 0.072, 0.072, 0);
    const ledBot = ellipseContour(-0.4, 0.58, 0.072, 0.072, 0);
    const pt = (x: number, y: number) => {
      const d = deformCaperPoint(state, x, y);
      return `${(cx + d.x * radius).toFixed(2)} ${(cy + d.y * radius).toFixed(2)}`;
    };
    const ventsD = `M ${pt(-0.14, 0.26)} L ${pt(0.42, 0.26)} M ${pt(-0.14, 0.58)} L ${pt(0.42, 0.58)}`;
    const activity = clamp(
      (state.pressed ? 0.9 : 0) +
        (state.mood !== "idle" ? 0.85 : 0) +
        Math.abs(state.squish) * 1.4 +
        Math.hypot(state.pullX, state.pullY) * 0.8,
      0,
      1,
    );
    const blinkA = state.reducedMotion
      ? 0.65
      : 0.42 + 0.58 * clamp(activity + (Math.sin(state.elapsed * 5.2) * 0.5 + 0.5) * 0.35, 0, 1);
    const blinkB = state.reducedMotion
      ? 0.65
      : 0.42 + 0.58 * clamp(activity + (Math.sin(state.elapsed * 5.2 + 2.4) * 0.5 + 0.5) * 0.35, 0, 1);
    return [
      { d: mapContour(state, bayTop.start, bayTop.segments, cx, cy, radius), className: "squishy-variant-server-bay" },
      { d: mapContour(state, bayBot.start, bayBot.segments, cx, cy, radius), className: "squishy-variant-server-bay" },
      { d: ventsD, className: "squishy-variant-server-vent" },
      {
        d: mapContour(state, ledTop.start, ledTop.segments, cx, cy, radius),
        className: "squishy-variant-live-dot",
        opacity: blinkA,
      },
      {
        d: mapContour(state, ledBot.start, ledBot.segments, cx, cy, radius),
        className: "squishy-variant-live-dot",
        opacity: blinkB,
      },
    ];
  }

  return [];
}

/**
 * Custom per-platform front details rendered ON TOP of the body (behind the face):
 * Linux sage belly, iPhone live expanding Dynamic Island + home indicator.
 */
export function buildVariantFrontLayers(
  variant: SquishyVariant,
  state: SquishyCaperState,
  cx: number,
  cy: number,
  radius: number,
): VariantLayerPath[] {
  if (variant === "linux") {
    const belly = ellipseContour(0, 0.36, 0.46, 0.42, 0);
    return [{ d: mapContour(state, belly.start, belly.segments, cx, cy, radius), className: "squishy-variant-belly" }];
  }

  if (variant === "iphone") {
    // Dynamic Island gently expands on every 3.4s notification ping with a subtle emerald indicator
    const cycle = state.elapsed % 3.4;
    const notifExpand = state.reducedMotion ? 0 : cycle < 1.15 ? Math.sin((cycle / 1.15) * Math.PI) * 0.7 : 0;
    const activity = clamp(
      notifExpand +
        (state.pressed ? 0.85 : 0) +
        (state.mood !== "idle" ? 0.7 : 0) +
        Math.hypot(state.pullX, state.pullY) * 0.65 +
        Math.abs(state.squish) * 0.5,
      0,
      1,
    );
    const halfW = 0.19 + activity * 0.19;
    const h = 0.11 + activity * 0.04;
    const island = roundedRectContour(-halfW, -0.82, halfW * 2, h, h * 0.5);
    const home = roundedRectContour(-0.24, 0.82, 0.48, 0.055, 0.027);
    const screen = roundedRectContour(-0.56, -0.88, 1.12, 1.76, 0.26);
    const layers: VariantLayerPath[] = [
      { d: mapContour(state, screen.start, screen.segments, cx, cy, radius), className: "squishy-variant-screen" },
      { d: mapContour(state, island.start, island.segments, cx, cy, radius), className: "squishy-variant-island" },
      {
        d: mapContour(state, home.start, home.segments, cx, cy, radius),
        className: "squishy-variant-island",
        opacity: 0.4,
      },
    ];
    if (activity > 0.22) {
      const dot = ellipseContour(halfW - 0.09, -0.82 + h * 0.5, 0.042, 0.042, 0);
      layers.push({
        d: mapContour(state, dot.start, dot.segments, cx, cy, radius),
        className: "squishy-variant-live-dot",
        opacity: clamp((activity - 0.22) * 1.6, 0, 1),
      });
    }
    return layers;
  }

  if (variant === "sweeper") {
    // Articulated wooden broom + golden bristles sweeping clutter left-to-right,
    // reacting live to drag velocity and pokes!
    const sweepOsc = state.reducedMotion ? -0.06 : Math.sin(state.elapsed * 3.4) * 0.22;
    const sweep = clamp(sweepOsc - state.pullX * 0.24 - state.pullVx * 0.05, -0.44, 0.36);
    const pivot = deformCaperPoint(state, 0.72, 0.08);
    const px = cx + pivot.x * radius;
    const py = cy + pivot.y * radius;
    const angle = 0.22 + sweep;
    const cos = Math.cos(angle);
    const sin = Math.sin(angle);
    const broomPt = (lx: number, ly: number) => {
      const rx = lx * cos - ly * sin;
      const ry = lx * sin + ly * cos;
      return `${(px + rx * radius).toFixed(2)} ${(py + ry * radius).toFixed(2)}`;
    };

    const handleD = `M ${broomPt(0.02, -0.82)} L ${broomPt(0.02, 0.48)}`;
    const collarD =
      `M ${broomPt(-0.11, 0.44)} L ${broomPt(0.15, 0.44)} ` + `L ${broomPt(0.18, 0.56)} L ${broomPt(-0.14, 0.56)} Z`;
    const bristleD =
      `M ${broomPt(-0.14, 0.56)} L ${broomPt(0.18, 0.56)} ` +
      `L ${broomPt(0.32, 0.98)} Q ${broomPt(0.02, 1.04)} ${broomPt(-0.28, 0.98)} Z`;
    const bristleLinesD =
      `M ${broomPt(-0.04, 0.6)} L ${broomPt(-0.1, 0.96)} ` + `M ${broomPt(0.06, 0.6)} L ${broomPt(0.12, 0.96)}`;
    const paw = ellipseContour(0.7, 0.14, 0.2, 0.15, -0.25 + sweep * 0.5);

    return [
      { d: handleD, className: "squishy-variant-wood" },
      { d: bristleD, className: "squishy-variant-bristle" },
      { d: bristleLinesD, className: "squishy-variant-bristle-line" },
      { d: collarD, className: "squishy-variant-band" },
      { d: mapContour(state, paw.start, paw.segments, cx, cy, radius), className: "squishy-variant-accent" },
    ];
  }

  if (variant === "opensource") {
    // Cozy dark GitHub cat-ear beanie perched on Caper's head with a subtle <> emblem
    const earTilt = clamp(-state.pullVx * 0.06 - state.spin * 0.28, -0.24, 0.24);
    const earBounce = clamp(-state.hopY * 0.45, -0.14, 0.18);
    const pt = (x: number, y: number) => {
      const d = deformCaperPoint(state, x, y);
      return `${(cx + d.x * radius).toFixed(2)} ${(cy + d.y * radius).toFixed(2)}`;
    };

    const leftEar =
      `M ${pt(-0.64, -0.58)} Q ${pt(-0.74 + earTilt, -0.98 - earBounce)} ${pt(-0.56 + earTilt, -1.18 - earBounce)} ` +
      `Q ${pt(-0.34 + earTilt * 0.5, -1.04 - earBounce * 0.6)} ${pt(-0.26, -0.78)} Z`;
    const rightEar =
      `M ${pt(0.64, -0.58)} Q ${pt(0.74 + earTilt, -0.98 - earBounce)} ${pt(0.56 + earTilt, -1.18 - earBounce)} ` +
      `Q ${pt(0.34 + earTilt * 0.5, -1.04 - earBounce * 0.6)} ${pt(0.26, -0.78)} Z`;
    const leftInner = `M ${pt(-0.55, -0.68)} L ${pt(-0.54 + earTilt * 0.8, -1.04 - earBounce * 0.8)} L ${pt(-0.35, -0.79)} Z`;
    const rightInner = `M ${pt(0.55, -0.68)} L ${pt(0.54 + earTilt * 0.8, -1.04 - earBounce * 0.8)} L ${pt(0.35, -0.79)} Z`;

    const crown =
      `M ${pt(-0.82, -0.34)} C ${pt(-0.82, -0.84)}, ${pt(-0.46, -1.04)}, ${pt(0, -1.04)} ` +
      `C ${pt(0.46, -1.04)}, ${pt(0.82, -0.84)}, ${pt(0.82, -0.34)} ` +
      `Q ${pt(0, -0.46)} ${pt(-0.82, -0.34)} Z`;

    const cuff =
      `M ${pt(-0.86, -0.42)} Q ${pt(0, -0.56)} ${pt(0.86, -0.42)} ` +
      `Q ${pt(0.9, -0.32)} ${pt(0.82, -0.24)} ` +
      `Q ${pt(0, -0.38)} ${pt(-0.82, -0.24)} ` +
      `Q ${pt(-0.9, -0.32)} ${pt(-0.86, -0.42)} Z`;

    const codeMark =
      `M ${pt(-0.08, -0.43)} L ${pt(-0.18, -0.37)} L ${pt(-0.08, -0.31)} ` +
      `M ${pt(0.08, -0.43)} L ${pt(0.18, -0.37)} L ${pt(0.08, -0.31)}`;

    return [
      { d: leftEar, className: "squishy-variant-hat" },
      { d: rightEar, className: "squishy-variant-hat" },
      { d: leftInner, className: "squishy-variant-hat-inner" },
      { d: rightInner, className: "squishy-variant-hat-inner" },
      { d: crown, className: "squishy-variant-hat" },
      { d: cuff, className: "squishy-variant-hat-brim" },
      { d: codeMark, className: "squishy-variant-hat-mark" },
    ];
  }

  if (variant === "server") {
    // Two flexible server rack blade bays, vent strips, and live-blinking emerald LEDs
    // that deform directly with the jelly body and flash brighter on every squish/message!
    const bayTop = roundedRectContour(-0.6, 0.14, 1.2, 0.24, 0.12);
    const bayBot = roundedRectContour(-0.6, 0.46, 1.2, 0.24, 0.12);
    const ledTop = ellipseContour(-0.4, 0.26, 0.072, 0.072, 0);
    const ledBot = ellipseContour(-0.4, 0.58, 0.072, 0.072, 0);
    const pt = (x: number, y: number) => {
      const d = deformCaperPoint(state, x, y);
      return `${(cx + d.x * radius).toFixed(2)} ${(cy + d.y * radius).toFixed(2)}`;
    };
    const ventsD = `M ${pt(-0.14, 0.26)} L ${pt(0.42, 0.26)} M ${pt(-0.14, 0.58)} L ${pt(0.42, 0.58)}`;
    const activity = clamp(
      (state.pressed ? 0.9 : 0) +
        (state.mood !== "idle" ? 0.85 : 0) +
        Math.abs(state.squish) * 1.4 +
        Math.hypot(state.pullX, state.pullY) * 0.8,
      0,
      1,
    );
    const blinkA = state.reducedMotion
      ? 0.65
      : 0.42 + 0.58 * clamp(activity + (Math.sin(state.elapsed * 5.2) * 0.5 + 0.5) * 0.35, 0, 1);
    const blinkB = state.reducedMotion
      ? 0.65
      : 0.42 + 0.58 * clamp(activity + (Math.sin(state.elapsed * 5.2 + 2.4) * 0.5 + 0.5) * 0.35, 0, 1);
    return [
      { d: mapContour(state, bayTop.start, bayTop.segments, cx, cy, radius), className: "squishy-variant-server-bay" },
      { d: mapContour(state, bayBot.start, bayBot.segments, cx, cy, radius), className: "squishy-variant-server-bay" },
      { d: ventsD, className: "squishy-variant-server-vent" },
      {
        d: mapContour(state, ledTop.start, ledTop.segments, cx, cy, radius),
        className: "squishy-variant-live-dot",
        opacity: blinkA,
      },
      {
        d: mapContour(state, ledBot.start, ledBot.segments, cx, cy, radius),
        className: "squishy-variant-live-dot",
        opacity: blinkB,
      },
    ];
  }

  return [];
}
