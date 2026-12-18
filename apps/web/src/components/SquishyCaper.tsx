import {
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
  type Ref,
} from "react";
import {
  CAPER_FACE_ANCHORS,
  createSquishyState,
  crouchSquishy,
  deformCaperPoint,
  leaveSquishy,
  moveSquishy,
  nudgeSquishy,
  pokeSquishy,
  pressSquishy,
  releaseSquishy,
  setSquishyOptions,
  squishyAtRest,
  squishyBlushOpacity,
  squishyDizzyRecovery,
  squishyHintOpacity,
  squishySubCaption,
  stepSquishy,
  type SquishyCaperState,
  type SquishyIdleStyle,
  type SquishyMood,
} from "./squishy-caper";
import { playSquishySound, type SquishySoundKind } from "./squishy-sounds";
import {
  buildVariantBackLayers,
  buildVariantBodyPath,
  buildVariantFrontLayers,
  buildVariantShine,
  buildVariantTopShine,
  variantFaceLayout,
  type SquishyVariant,
} from "./squishy-variants";
import "./squishy-caper.css";

export interface SquishyCaperHandle {
  poke: () => void;
  fling: () => void;
  crouch: () => void;
  nudge: (dirX?: number, dirY?: number, strength?: number) => void;
  reset: () => void;
}

export interface SquishyTelemetry {
  elapsed: number;
  pokes: number;
  mood: SquishyMood;
  squish: number;
  pullMag: number;
  spinDeg: number;
  particles: number;
}

export interface SquishyInteractionEvent {
  type: "hover" | "leave" | "press" | "release" | "poke";
  pokes: number;
  flung?: boolean;
  mood?: SquishyMood;
  /** How hard the released squish was, 0 (a tap) to 1 (a long hold or full stretch). */
  power?: number;
}

export interface SquishyCaperProps {
  /** Pixel width/height of the interactive canvas (the caper sits centered inside with generous wiggle room). */
  size?: number;
  /** Override system prefers-reduced-motion (useful for previews and tests). */
  reducedMotion?: boolean;
  /** Switch to a sympathetic worried face when loading fails. */
  error?: boolean;
  /** Mute interaction sound effects (sounds only ever play on explicit interaction). */
  muted?: boolean;
  /**
   * Show the delayed "psst — squish me" hint and playful sub-caption beneath the mascot, as loading screens do.
   * A captioned caper keeps playing; one without a caption rests after a few quiet seconds until touched.
   */
  showCaption?: boolean;
  /** Follow mouse movement anywhere in the window (returning to sneaky left/right peeks when idle). */
  trackWindowPointer?: boolean;
  /** When set, batches user squishes/flings and reports them to POST /api/squishes on idle or unmount. */
  reportClient?: "web";
  /** Optional ref for scripted poke/fling/crouch/reset in previews and intro transitions. */
  handleRef?: Ref<SquishyCaperHandle>;
  /** Optional callback receiving snapshots while animating. */
  onTelemetry?: (snapshot: SquishyTelemetry) => void;
  /** Optional callback fired on hover/press/release/poke so parents (like LiveWindow) can pause auto-dismiss. */
  onInteraction?: (event: SquishyInteractionEvent) => void;
  /** Shown between the mascot and its caption, so the caption fades in below it without moving it. */
  status?: ReactNode;
  /** Platform silhouette morph (uses full SquishyCaper physics + custom per-OS animations). */
  variant?: SquishyVariant;
  /** Custom accessible label for the interactive mascot stage. */
  ariaLabel?: string;
  /** Initial animation phase offset in seconds so sibling mascots don't bounce in lockstep. */
  phaseOffset?: number;
  className?: string;
}

const SVG_NS = "http://www.w3.org/2000/svg";
const VIEW_SIZE = 200;
const CX = 100;
const CY = 104;
const RADIUS = 52;
const REPORT_IDLE_MS = 2_000;
const MAX_REPORT_BATCH = 200;
const WINDOW_GAZE_IDLE_MS = 1_600;

const REPORTABLE_MOODS = new Set<SquishyMood>([
  "happy",
  "giggle",
  "surprised",
  "shy",
  "blep",
  "love",
  "smug",
  "starry",
  "sleepy",
  "yay",
  "wink",
  "cool",
  "dizzy",
]);

function releaseSoundFor(mood: SquishyMood): SquishySoundKind {
  if (mood === "dizzy") return "dizzy";
  if (mood === "blep") return "blep";
  return "boing";
}

function sendSquishBatch(client: "web", squishes: number, flings: number, moods: Record<string, number>) {
  if (typeof fetch !== "function" || (squishes <= 0 && flings <= 0)) return;
  let remainingSquishes = squishes;
  let remainingFlings = flings;
  let pendingMoods: Record<string, number> | null = Object.keys(moods).length > 0 ? moods : null;
  while (remainingSquishes > 0 || remainingFlings > 0) {
    const batchSquishes = Math.min(remainingSquishes, MAX_REPORT_BATCH);
    const batchFlings = Math.min(remainingFlings, MAX_REPORT_BATCH);
    remainingSquishes -= batchSquishes;
    remainingFlings -= batchFlings;
    const body: Record<string, unknown> = { squishes: batchSquishes, flings: batchFlings, client };
    if (pendingMoods) {
      body.moods = pendingMoods;
      pendingMoods = null;
    }
    void fetch("/api/squishes", {
      method: "POST",
      credentials: "include",
      keepalive: true,
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    }).catch(() => {});
  }
}

function usePrefersReducedMotion(): boolean {
  const [reduced, setReduced] = useState(false);
  useEffect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") return;
    const query = window.matchMedia("(prefers-reduced-motion: reduce)");
    setReduced(query.matches);
    const onChange = (event: MediaQueryListEvent) => setReduced(event.matches);
    query.addEventListener("change", onChange);
    return () => query.removeEventListener("change", onChange);
  }, []);
  return reduced;
}

function svgEl<K extends keyof SVGElementTagNameMap>(
  tag: K,
  attrs: Record<string, string | number>,
): SVGElementTagNameMap[K] {
  const node = document.createElementNS(SVG_NS, tag);
  for (const [key, value] of Object.entries(attrs)) {
    node.setAttribute(key, String(value));
  }
  return node;
}

function smoothstepUnit(t: number): number {
  const c = t < 0 ? 0 : t > 1 ? 1 : t;
  return c * c * (3 - 2 * c);
}

function lerp(a: number, b: number, t: number): number {
  return a + (b - a) * t;
}

function buildEyeNode(
  x: number,
  y: number,
  mood: SquishyMood,
  isLeft: boolean,
  eyeScaleY: number,
  elapsed: number,
  dizzySpin: number,
  dizzyRecover: number,
  tiltDeg: number,
): SVGElement {
  switch (mood) {
    case "squished":
      return svgEl("path", {
        d: isLeft
          ? `M ${x - 4.5} ${y - 3.8} L ${x + 3.2} ${y} L ${x - 4.5} ${y + 3.8}`
          : `M ${x + 4.5} ${y - 3.8} L ${x - 3.2} ${y} L ${x + 4.5} ${y + 3.8}`,
        class: "squishy-caper-face-stroke",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
    case "happy":
      return svgEl("path", {
        d: `M ${x - 4.8} ${y + 1.5} Q ${x} ${y - 5.5} ${x + 4.8} ${y + 1.5}`,
        class: "squishy-caper-face-stroke",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
    case "stretched": {
      const g = svgEl("g", {});
      g.append(
        svgEl("circle", { cx: x, cy: y, r: 5.4, class: "squishy-caper-face-fill" }),
        svgEl("circle", { cx: x - 1.7, cy: y - 1.8, r: 1.8, class: "squishy-caper-eye-glint" }),
      );
      return g;
    }
    case "dizzy": {
      const spin = (dizzySpin * (isLeft ? 1 : -1)) % 360;
      if (dizzyRecover <= 0.001) {
        return svgEl("path", {
          d: `M ${x} ${y} m 0 -0.5 a 1.3 1.3 0 1 1 1.3 1.3 a 2.7 2.7 0 1 1 -2.9 -2.5 a 4.4 4.4 0 1 1 4.6 4.2`,
          class: "squishy-caper-face-stroke-thin",
          transform: `rotate(${spin} ${x} ${y})`,
        });
      }
      const g = svgEl("g", {});
      const spiralAlpha = 1 - smoothstepUnit(dizzyRecover / 0.82);
      const spiralScale = 1 - 0.35 * dizzyRecover;
      if (spiralAlpha > 0.01) {
        g.append(
          svgEl("path", {
            d: `M ${x} ${y} m 0 -0.5 a 1.3 1.3 0 1 1 1.3 1.3 a 2.7 2.7 0 1 1 -2.9 -2.5 a 4.4 4.4 0 1 1 4.6 4.2`,
            class: "squishy-caper-face-stroke-thin",
            transform: `translate(${x} ${y}) rotate(${spin}) scale(${spiralScale}) translate(${-x} ${-y})`,
            opacity: spiralAlpha,
          }),
        );
      }
      const normalAlpha = smoothstepUnit((dizzyRecover - 0.22) / 0.78);
      if (normalAlpha > 0.01) {
        g.append(
          svgEl("ellipse", {
            cx: x,
            cy: y,
            rx: 4.4,
            ry: 4.4 * (0.45 + 0.55 * normalAlpha),
            class: "squishy-caper-face-fill",
            transform: `rotate(${tiltDeg} ${x} ${y})`,
            opacity: normalAlpha,
          }),
        );
      }
      return g;
    }
    case "yay": {
      const g = svgEl("g", { transform: `rotate(${tiltDeg} ${x} ${y})` });
      g.append(
        svgEl("circle", { cx: x, cy: y + 0.2, r: 5.8, class: "squishy-caper-face-fill" }),
        svgEl("circle", { cx: x - 1.9, cy: y - 1.8, r: 2.0, class: "squishy-caper-eye-glint" }),
        svgEl("circle", { cx: x + 1.9, cy: y + 1.7, r: 1.0, class: "squishy-caper-eye-glint" }),
      );
      return g;
    }
    case "cool": {
      // Sunglasses lens; the bridge between the lenses is drawn with the face.
      const g = svgEl("g", { transform: `rotate(${tiltDeg} ${x} ${y})` });
      g.append(
        svgEl("path", {
          d: `M ${x - 6.4} ${y - 3.2} L ${x + 6.4} ${y - 3.2} C ${x + 6.4} ${y + 2.4}, ${x + 4.2} ${y + 4.6}, ${x} ${y + 4.6} C ${x - 4.2} ${y + 4.6}, ${x - 6.4} ${y + 2.4}, ${x - 6.4} ${y - 3.2} Z`,
          class: "squishy-caper-face-fill",
        }),
        svgEl("path", {
          d: `M ${x - 4.2} ${y - 1.8} L ${x - 2.4} ${y - 1.8} L ${x - 3.6} ${y + 1.6} L ${x - 4.8} ${y + 1.6} Z`,
          class: "squishy-caper-eye-glint",
        }),
      );
      return g;
    }
    case "blep":
    case "wink": {
      if (isLeft) {
        const g = svgEl("g", {});
        g.append(
          svgEl("circle", { cx: x, cy: y, r: 5.0, class: "squishy-caper-face-fill" }),
          svgEl("circle", { cx: x - 1.4, cy: y - 1.5, r: 1.5, class: "squishy-caper-eye-glint" }),
        );
        return g;
      }
      return svgEl("path", {
        d: `M ${x - 4.5} ${y + 0.5} Q ${x} ${y - 4.5} ${x + 4.5} ${y + 0.5}`,
        class: "squishy-caper-face-stroke",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
    }
    case "worried": {
      const g = svgEl("g", { transform: `rotate(${tiltDeg} ${x} ${y})` });
      g.append(
        svgEl("circle", { cx: x, cy: y + 0.8, r: 3.6, class: "squishy-caper-face-fill" }),
        svgEl("path", {
          d: isLeft ? `M ${x - 5} ${y - 4.5} L ${x + 3.5} ${y - 6.8}` : `M ${x - 3.5} ${y - 6.8} L ${x + 5} ${y - 4.5}`,
          class: "squishy-caper-face-stroke-thin",
        }),
      );
      return g;
    }
    case "love":
      return svgEl("path", {
        d: heartPath(x, y + 0.4, 5.6),
        class: "squishy-caper-eye-heart",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
    case "starry":
      return svgEl("path", {
        d: starPath(x, y, 6.2, 2.7),
        class: "squishy-caper-eye-star",
        transform: `rotate(${tiltDeg + Math.sin(elapsed * 8) * 10} ${x} ${y})`,
      });
    case "smug": {
      const g = svgEl("g", { transform: `rotate(${tiltDeg} ${x} ${y})` });
      g.append(
        svgEl("path", {
          d: `M ${x - 4.8} ${y - 1.2} L ${x + 4.8} ${y - 1.2} A 4.8 4.4 0 0 1 ${x - 4.8} ${y - 1.2} Z`,
          class: "squishy-caper-face-fill",
        }),
        svgEl("path", {
          d: `M ${x - 5.4} ${y - 1.4} L ${x + 5.4} ${y - 1.4}`,
          class: "squishy-caper-face-stroke-thin",
        }),
      );
      return g;
    }
    case "shy":
      return svgEl("path", {
        d: `M ${x - 4.2} ${y - 0.8} Q ${x} ${y + 3.6} ${x + 4.2} ${y - 0.8}`,
        class: "squishy-caper-face-stroke",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
    case "giggle":
      return svgEl("path", {
        d: isLeft
          ? `M ${x - 4.6} ${y - 3.2} L ${x + 3.2} ${y + 0.4} L ${x - 4.6} ${y + 3.8}`
          : `M ${x + 4.6} ${y - 3.2} L ${x - 3.2} ${y + 0.4} L ${x + 4.6} ${y + 3.8}`,
        class: "squishy-caper-face-stroke",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
    case "surprised": {
      const g = svgEl("g", { transform: `rotate(${tiltDeg} ${x} ${y})` });
      g.append(
        svgEl("circle", { cx: x, cy: y + 0.6, r: 5.2, class: "squishy-caper-face-fill" }),
        svgEl("circle", { cx: x - 1.6, cy: y - 1.1, r: 1.9, class: "squishy-caper-eye-glint" }),
        svgEl("path", {
          d: `M ${x - 4.4} ${y - 6.6} Q ${x} ${y - 9.2} ${x + 4.4} ${y - 6.6}`,
          class: "squishy-caper-face-stroke-thin",
        }),
      );
      return g;
    }
    case "sleepy": {
      const g = svgEl("g", { transform: `rotate(${tiltDeg} ${x} ${y})` });
      g.append(
        svgEl("path", {
          d: `M ${x - 4.6} ${y + 0.2} Q ${x} ${y + 4.4} ${x + 4.6} ${y + 0.2}`,
          class: "squishy-caper-face-stroke-thin",
        }),
        svgEl("path", {
          d: `M ${x - 4.4} ${y - 2.6} L ${x + 4.4} ${y - 2.6}`,
          class: "squishy-caper-face-stroke-thin",
        }),
      );
      return g;
    }
    case "idle":
    default:
      return svgEl("ellipse", {
        cx: x,
        cy: y,
        rx: 4.4,
        ry: 4.4 * eyeScaleY,
        class: "squishy-caper-face-fill",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
  }
}

function buildMouthNode(x: number, y: number, mood: SquishyMood, tiltDeg: number, dizzyRecover = 0): SVGElement {
  switch (mood) {
    case "squished":
      return svgEl("ellipse", {
        cx: x,
        cy: y + 1,
        rx: 3.1,
        ry: 2.4,
        class: "squishy-caper-face-fill",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
    case "stretched":
      return svgEl("ellipse", {
        cx: x,
        cy: y + 1.5,
        rx: 4.2,
        ry: 5.4,
        class: "squishy-caper-face-fill",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
    case "happy":
    case "love":
    case "starry":
      return svgEl("path", {
        d: `M ${x - 7.5} ${y - 1.2} Q ${x} ${y + 8.5} ${x + 7.5} ${y - 1.2}`,
        class: "squishy-caper-face-stroke",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
    case "blep": {
      const g = svgEl("g", { transform: `rotate(${tiltDeg} ${x} ${y})` });
      g.append(
        svgEl("path", {
          d: `M ${x - 6.5} ${y - 0.5} Q ${x} ${y + 4.5} ${x + 6.5} ${y - 0.5}`,
          class: "squishy-caper-face-stroke",
        }),
        svgEl("path", {
          d: `M ${x - 2.6} ${y + 1.8} C ${x - 3.2} ${y + 8.8}, ${x + 3.8} ${y + 8.8}, ${x + 3.2} ${y + 1.8} Z`,
          class: "squishy-caper-tongue",
        }),
      );
      return g;
    }
    case "dizzy": {
      const lx = lerp(-7.5, -6.4, dizzyRecover);
      const ly = lerp(1, -0.4, dizzyRecover);
      const c1x = lerp(-3.8, -3.2, dizzyRecover);
      const c1y = lerp(-3, 2.4, dizzyRecover);
      const my = lerp(1, 2.2, dizzyRecover);
      const c2x = lerp(3.8, 3.2, dizzyRecover);
      const c2y = lerp(5, 2.0, dizzyRecover);
      const rx = lerp(7.5, 6.4, dizzyRecover);
      const ry = lerp(1, -1.2, dizzyRecover);
      return svgEl("path", {
        d: `M ${x + lx} ${y + ly} Q ${x + c1x} ${y + c1y} ${x} ${y + my} Q ${x + c2x} ${y + c2y} ${x + rx} ${y + ry}`,
        class: "squishy-caper-face-stroke-thin",
        style: dizzyRecover > 0.001 ? `stroke-width:${lerp(2.3, 3.2, dizzyRecover)}` : "",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
    }
    case "worried":
      return svgEl("path", {
        d: `M ${x - 5.5} ${y + 3.2} Q ${x} ${y - 2.5} ${x + 5.5} ${y + 3.2}`,
        class: "squishy-caper-face-stroke-thin",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
    case "yay": {
      const g = svgEl("g", { transform: `rotate(${tiltDeg} ${x} ${y})` });
      g.append(
        svgEl("path", {
          d: `M ${x - 7.8} ${y - 1.6} L ${x + 7.8} ${y - 1.6} Q ${x} ${y + 12.4} ${x - 7.8} ${y - 1.6} Z`,
          class: "squishy-caper-mouth-open",
        }),
        svgEl("ellipse", { cx: x, cy: y + 3.6, rx: 3.2, ry: 1.6, class: "squishy-caper-tongue" }),
      );
      return g;
    }
    case "wink":
      return svgEl("path", {
        d: `M ${x - 6.6} ${y - 1.2} L ${x + 7.2} ${y - 2.6} Q ${x + 1.6} ${y + 9.6} ${x - 6.6} ${y - 1.2} Z`,
        class: "squishy-caper-mouth-open",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
    case "smug":
    case "cool":
      return svgEl("path", {
        d: `M ${x - 5.5} ${y + 1.6} Q ${x + 1.2} ${y + 3.8} ${x + 6.8} ${y - 2.2}`,
        class: "squishy-caper-face-stroke",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
    case "shy":
      return svgEl("path", {
        d: `M ${x - 5.4} ${y + 0.4} Q ${x - 2.7} ${y + 3.8} ${x} ${y + 0.6} Q ${x + 2.7} ${y + 3.8} ${x + 5.4} ${y + 0.4}`,
        class: "squishy-caper-face-stroke-thin",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
    case "giggle":
      return svgEl("path", {
        d: `M ${x - 7.2} ${y - 1.2} L ${x + 7.2} ${y - 1.2} Q ${x} ${y + 10.2} ${x - 7.2} ${y - 1.2} Z`,
        class: "squishy-caper-mouth-open",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
    case "surprised":
      return svgEl("ellipse", {
        cx: x,
        cy: y + 1.6,
        rx: 3.4,
        ry: 4.1,
        class: "squishy-caper-face-fill",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
    case "sleepy":
      return svgEl("ellipse", {
        cx: x,
        cy: y + 1.8,
        rx: 2.8,
        ry: 3.3,
        class: "squishy-caper-face-stroke-thin",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
    case "idle":
    default:
      return svgEl("path", {
        d: `M ${x - 6.4} ${y - 0.4} Q ${x} ${y + 5.2} ${x + 6.4} ${y - 1.2}`,
        class: "squishy-caper-face-stroke",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
  }
}

function idleStyleForVariant(variant: SquishyVariant): SquishyIdleStyle {
  switch (variant) {
    case "mac":
      return "sway";
    case "windows":
      return "breathe";
    case "linux":
      return "waddle";
    case "iphone":
      return "buzz";
    case "android":
      return "tilt";
    case "server":
      return "breathe";
    case "sweeper":
      return "sway";
    case "opensource":
      return "tilt";
    default:
      return "bounce";
  }
}

export default function SquishyCaper({
  size = 148,
  reducedMotion,
  error = false,
  muted = false,
  showCaption = true,
  trackWindowPointer = true,
  reportClient,
  handleRef,
  onTelemetry,
  onInteraction,
  status,
  variant = "caper",
  ariaLabel,
  phaseOffset = 0,
  className,
}: SquishyCaperProps) {
  const systemReducedMotion = usePrefersReducedMotion();
  const effectiveReducedMotion = reducedMotion ?? systemReducedMotion;

  const stateRef = useRef<SquishyCaperState | null>(null);
  if (stateRef.current === null) {
    stateRef.current = createSquishyState({
      reducedMotion: effectiveReducedMotion,
      error,
      restsWhenIdle: !showCaption && variant === "caper",
      idleStyle: idleStyleForVariant(variant),
    });
    if (phaseOffset > 0) {
      stateRef.current.elapsed = phaseOffset;
      stepSquishy(stateRef.current, 0.016);
    }
  }
  const stageRef = useRef<HTMLDivElement | null>(null);
  const svgRef = useRef<SVGSVGElement | null>(null);
  const shadowRef = useRef<SVGEllipseElement | null>(null);
  const backLayerRef = useRef<SVGGElement | null>(null);
  const bodyRef = useRef<SVGPathElement | null>(null);
  const topShineRef = useRef<SVGPathElement | null>(null);
  const shineRef = useRef<SVGPathElement | null>(null);
  const frontLayerRef = useRef<SVGGElement | null>(null);
  const dynamicRef = useRef<SVGGElement | null>(null);
  const captionRef = useRef<HTMLSpanElement | null>(null);
  const showCaptionRef = useRef(showCaption);
  showCaptionRef.current = showCaption;
  const variantRef = useRef<SquishyVariant>(variant);
  variantRef.current = variant;
  const trackWindowPointerRef = useRef(trackWindowPointer);
  trackWindowPointerRef.current = trackWindowPointer;

  const onTelemetryRef = useRef(onTelemetry);
  onTelemetryRef.current = onTelemetry;
  const onInteractionRef = useRef(onInteraction);
  onInteractionRef.current = onInteraction;
  const mutedRef = useRef(muted);
  mutedRef.current = muted;
  const reportClientRef = useRef(reportClient);
  reportClientRef.current = reportClient;
  const pendingSquishesRef = useRef(0);
  const pendingFlingsRef = useRef(0);
  const pendingMoodsRef = useRef<Record<string, number>>({});
  const flushTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const flushPendingSquishes = () => {
    if (flushTimerRef.current !== null) {
      clearTimeout(flushTimerRef.current);
      flushTimerRef.current = null;
    }
    const client = reportClientRef.current;
    const squishes = pendingSquishesRef.current;
    const flings = pendingFlingsRef.current;
    const moods = pendingMoodsRef.current;
    pendingSquishesRef.current = 0;
    pendingFlingsRef.current = 0;
    pendingMoodsRef.current = {};
    if (!client || (squishes === 0 && flings === 0)) return;
    sendSquishBatch(client, squishes, flings, moods);
  };

  const recordSquishEvent = (squishes: number, flings: number, mood?: SquishyMood) => {
    if (!reportClientRef.current || (squishes === 0 && flings === 0 && !mood)) return;
    pendingSquishesRef.current += squishes;
    pendingFlingsRef.current += flings;
    if (mood && REPORTABLE_MOODS.has(mood)) {
      pendingMoodsRef.current[mood] = (pendingMoodsRef.current[mood] ?? 0) + 1;
    }
    const moodSum = Object.values(pendingMoodsRef.current).reduce((a, b) => a + b, 0);
    if (
      pendingSquishesRef.current >= MAX_REPORT_BATCH ||
      pendingFlingsRef.current >= MAX_REPORT_BATCH ||
      moodSum >= MAX_REPORT_BATCH
    ) {
      flushPendingSquishes();
      return;
    }
    if (flushTimerRef.current !== null) clearTimeout(flushTimerRef.current);
    flushTimerRef.current = setTimeout(flushPendingSquishes, REPORT_IDLE_MS);
  };

  useEffect(() => () => flushPendingSquishes(), []);

  const getSvgRect = () => {
    const el = svgRef.current;
    if (!el) return null;
    const rect = el.getBoundingClientRect();
    return rect.width > 0 && rect.height > 0 ? rect : null;
  };

  const domCacheRef = useRef<{
    initialized: boolean;
    bodyD: string;
    topShineD: string;
    shineD: string;
    shadowCx: string;
    shadowRx: string;
    shadowRy: string;
    shadowOpacity: string;
    captionClass: string;
    captionText: string;
    captionOpacity: string;
    blushGroup?: SVGGElement;
    leftCheek?: SVGEllipseElement;
    rightCheek?: SVGEllipseElement;
    blushVisible: boolean;
    idleGroup?: SVGGElement;
    idleLeftEye?: SVGEllipseElement;
    idleRightEye?: SVGEllipseElement;
    idleMouth?: SVGPathElement;
    idleVisible: boolean;
    moodGroup?: SVGGElement;
    moodHasContent: boolean;
    particlesGroup?: SVGGElement;
    particles: Map<number, SVGElement>;
    calloutEl?: SVGTextElement;
    calloutVisible: boolean;
    calloutText: string;
  }>({
    initialized: false,
    bodyD: "",
    topShineD: "",
    shineD: "",
    shadowCx: "",
    shadowRx: "",
    shadowRy: "",
    shadowOpacity: "",
    captionClass: "",
    captionText: "",
    captionOpacity: "",
    blushVisible: false,
    idleVisible: true,
    moodHasContent: false,
    particles: new Map(),
    calloutVisible: false,
    calloutText: "",
  });

  /** Syncs the current physics frame directly to SVG DOM nodes without React re-renders. */
  const syncDom = () => {
    const state = stateRef.current;
    if (!state || !svgRef.current) return;
    const cache = domCacheRef.current;

    stageRef.current?.classList.toggle("is-pressed", state.pressed);

    const totalSquish = state.squish + state.idleSquish;
    const shadowRx = String(Math.max(20, (44 + totalSquish * 14) * (1 + state.hopY * 0.85)));
    const shadowRy = String(Math.max(4, (8.5 + totalSquish * 2) * (1 + state.hopY * 0.65)));
    const shadowCx = String(CX + state.pullX * RADIUS * 0.24);
    const shadowOpacity = String(Math.max(0.1, 0.28 + state.hopY * 0.4));

    if (shadowRef.current) {
      if (cache.shadowCx !== shadowCx) {
        shadowRef.current.setAttribute("cx", shadowCx);
        cache.shadowCx = shadowCx;
      }
      if (cache.shadowRx !== shadowRx) {
        shadowRef.current.setAttribute("rx", shadowRx);
        cache.shadowRx = shadowRx;
      }
      if (cache.shadowRy !== shadowRy) {
        shadowRef.current.setAttribute("ry", shadowRy);
        cache.shadowRy = shadowRy;
      }
      if (cache.shadowOpacity !== shadowOpacity) {
        shadowRef.current.style.opacity = shadowOpacity;
        cache.shadowOpacity = shadowOpacity;
      }
    }
    const activeVariant = variantRef.current;
    const syncLayer = (group: SVGGElement | null, paths: ReturnType<typeof buildVariantBackLayers>) => {
      if (!group) return;
      if (paths.length === 0) {
        if (group.childNodes.length > 0) group.replaceChildren();
        return;
      }
      while (group.childNodes.length > paths.length) group.lastChild?.remove();
      for (let i = 0; i < paths.length; i++) {
        const spec = paths[i]!;
        let el = group.childNodes[i] as SVGPathElement | undefined;
        if (!el) {
          el = svgEl("path", {}) as SVGPathElement;
          group.append(el);
        }
        el.setAttribute("d", spec.d);
        el.setAttribute("class", spec.className);
        if (spec.opacity !== undefined) el.style.opacity = String(spec.opacity);
        else el.style.opacity = "";
      }
    };
    syncLayer(backLayerRef.current, buildVariantBackLayers(activeVariant, state, CX, CY, RADIUS));

    if (bodyRef.current) {
      const d = buildVariantBodyPath(activeVariant, state, CX, CY, RADIUS);
      if (cache.bodyD !== d) {
        bodyRef.current.setAttribute("d", d);
        cache.bodyD = d;
      }
    }
    if (topShineRef.current) {
      const d = buildVariantTopShine(activeVariant, state, CX, CY, RADIUS);
      if (cache.topShineD !== d) {
        topShineRef.current.setAttribute("d", d);
        cache.topShineD = d;
      }
    }
    if (shineRef.current) {
      const d = buildVariantShine(activeVariant, state, CX, CY, RADIUS);
      if (cache.shineD !== d) {
        shineRef.current.setAttribute("d", d);
        cache.shineD = d;
      }
    }
    syncLayer(frontLayerRef.current, buildVariantFrontLayers(activeVariant, state, CX, CY, RADIUS));

    const dynamic = dynamicRef.current;
    if (dynamic) {
      if (!cache.initialized || cache.blushGroup?.parentNode !== dynamic) {
        const blushGroup = svgEl("g", { class: "squishy-caper-blush", style: "display:none" });
        const leftCheek = svgEl("ellipse", { rx: 6.4, ry: 4.0 });
        const rightCheek = svgEl("ellipse", { rx: 6.4, ry: 4.0 });
        blushGroup.append(leftCheek, rightCheek);

        const idleGroup = svgEl("g", {});
        const idleLeftEye = svgEl("ellipse", { rx: 4.4, ry: 4.4, class: "squishy-caper-face-fill" });
        const idleRightEye = svgEl("ellipse", { rx: 4.4, ry: 4.4, class: "squishy-caper-face-fill" });
        const idleMouth = svgEl("path", { class: "squishy-caper-face-stroke" });
        idleGroup.append(idleLeftEye, idleRightEye, idleMouth);

        const moodGroup = svgEl("g", {});
        const particlesGroup = svgEl("g", {});
        const calloutEl = svgEl("text", {
          "text-anchor": "middle",
          class: "squishy-caper-callout",
          style: "display:none",
        });

        dynamic.replaceChildren(blushGroup, idleGroup, moodGroup, particlesGroup, calloutEl);
        cache.initialized = true;
        cache.blushGroup = blushGroup;
        cache.leftCheek = leftCheek;
        cache.rightCheek = rightCheek;
        cache.blushVisible = false;
        cache.idleGroup = idleGroup;
        cache.idleLeftEye = idleLeftEye;
        cache.idleRightEye = idleRightEye;
        cache.idleMouth = idleMouth;
        cache.idleVisible = true;
        cache.moodGroup = moodGroup;
        cache.moodHasContent = false;
        cache.particlesGroup = particlesGroup;
        cache.particles.clear();
        cache.calloutEl = calloutEl;
        cache.calloutVisible = false;
        cache.calloutText = "";
      }

      const layout = variantFaceLayout(activeVariant);
      const facePt = (anchor: { x: number; y: number }, extraX = 0, extraY = 0) => {
        const d = deformCaperPoint(
          state,
          anchor.x * layout.scale + layout.offsetX + extraX,
          anchor.y * layout.scale + layout.offsetY + extraY,
          0.09,
        );
        return { x: CX + d.x * RADIUS, y: CY + d.y * RADIUS };
      };
      const gazeX = state.lookX * 0.165;
      const gazeY = state.lookY * 0.115;
      const leftEye = facePt(CAPER_FACE_ANCHORS.leftEye, gazeX, gazeY);
      const rightEye = facePt(CAPER_FACE_ANCHORS.rightEye, gazeX, gazeY);
      const mouth = facePt(CAPER_FACE_ANCHORS.mouth, gazeX * 0.52, gazeY * 0.42);
      const leftCheek = facePt(CAPER_FACE_ANCHORS.leftCheek, gazeX * 0.3, gazeY * 0.25);
      const rightCheek = facePt(CAPER_FACE_ANCHORS.rightCheek, gazeX * 0.3, gazeY * 0.25);

      const blushOpacity = squishyBlushOpacity(state);
      const isBlinking = state.mood === "idle" && state.blinkProgress > 0.35;
      const eyeScaleY = isBlinking ? Math.max(0.14, 1 - state.blinkProgress * 0.9) : 1;
      const tiltDeg = (state.spin * 180) / Math.PI - 16;

      if (blushOpacity > 0.02) {
        if (!cache.blushVisible) {
          cache.blushGroup!.style.display = "";
          cache.blushVisible = true;
        }
        cache.blushGroup!.style.opacity = String(blushOpacity);
        cache.leftCheek!.setAttribute("cx", String(leftCheek.x));
        cache.leftCheek!.setAttribute("cy", String(leftCheek.y));
        cache.leftCheek!.setAttribute("transform", `rotate(${tiltDeg} ${leftCheek.x} ${leftCheek.y})`);
        cache.rightCheek!.setAttribute("cx", String(rightCheek.x));
        cache.rightCheek!.setAttribute("cy", String(rightCheek.y));
        cache.rightCheek!.setAttribute("transform", `rotate(${tiltDeg} ${rightCheek.x} ${rightCheek.y})`);
      } else if (cache.blushVisible) {
        cache.blushGroup!.style.display = "none";
        cache.blushVisible = false;
      }

      if (state.mood === "idle") {
        if (!cache.idleVisible) {
          cache.idleGroup!.style.display = "";
          cache.idleVisible = true;
        }
        if (cache.moodHasContent) {
          cache.moodGroup!.replaceChildren();
          cache.moodHasContent = false;
        }
        const eyeRy = String(4.4 * eyeScaleY);
        cache.idleLeftEye!.setAttribute("cx", String(leftEye.x));
        cache.idleLeftEye!.setAttribute("cy", String(leftEye.y));
        cache.idleLeftEye!.setAttribute("ry", eyeRy);
        cache.idleLeftEye!.setAttribute("transform", `rotate(${tiltDeg} ${leftEye.x} ${leftEye.y})`);
        cache.idleRightEye!.setAttribute("cx", String(rightEye.x));
        cache.idleRightEye!.setAttribute("cy", String(rightEye.y));
        cache.idleRightEye!.setAttribute("ry", eyeRy);
        cache.idleRightEye!.setAttribute("transform", `rotate(${tiltDeg} ${rightEye.x} ${rightEye.y})`);
        cache.idleMouth!.setAttribute(
          "d",
          `M ${mouth.x - 6.4} ${mouth.y - 0.4} Q ${mouth.x} ${mouth.y + 5.2} ${mouth.x + 6.4} ${mouth.y - 1.2}`,
        );
        cache.idleMouth!.setAttribute("transform", `rotate(${tiltDeg} ${mouth.x} ${mouth.y})`);
      } else {
        if (cache.idleVisible) {
          cache.idleGroup!.style.display = "none";
          cache.idleVisible = false;
        }
        const moodNodes: SVGElement[] = [];
        if (state.mood === "cool") {
          moodNodes.push(
            svgEl("path", {
              d: `M ${leftEye.x} ${leftEye.y} L ${rightEye.x} ${rightEye.y}`,
              class: "squishy-caper-face-stroke-thin",
            }),
          );
        }
        const dizzyRecover = squishyDizzyRecovery(state);
        moodNodes.push(
          buildEyeNode(
            leftEye.x,
            leftEye.y,
            state.mood,
            true,
            eyeScaleY,
            state.elapsed,
            state.dizzySpin,
            dizzyRecover,
            tiltDeg,
          ),
          buildEyeNode(
            rightEye.x,
            rightEye.y,
            state.mood,
            false,
            eyeScaleY,
            state.elapsed,
            state.dizzySpin,
            dizzyRecover,
            tiltDeg,
          ),
          buildMouthNode(mouth.x, mouth.y, state.mood, tiltDeg, dizzyRecover),
        );
        if (state.mood === "worried") {
          moodNodes.push(
            svgEl("path", {
              d: `M ${rightEye.x + 15} ${rightEye.y - 12} C ${rightEye.x + 19} ${rightEye.y - 5}, ${rightEye.x + 19} ${rightEye.y + 1}, ${rightEye.x + 15} ${rightEye.y + 1} C ${rightEye.x + 11} ${rightEye.y + 1}, ${rightEye.x + 11} ${rightEye.y - 5}, ${rightEye.x + 15} ${rightEye.y - 12} Z`,
              class: "squishy-caper-sweat",
            }),
          );
        }
        cache.moodGroup!.replaceChildren(...moodNodes);
        cache.moodHasContent = true;
      }

      if (state.particles.length > 0 || cache.particles.size > 0) {
        const activeIds = new Set<number>();
        for (const particle of state.particles) {
          activeIds.add(particle.id);
          const life = 1 - particle.age / particle.maxAge;
          const px = CX + particle.x * RADIUS;
          const py = CY + particle.y * RADIUS;
          const r = particle.size * RADIUS * (0.65 + 0.5 * Math.sin(life * Math.PI));
          const deg = (particle.rotation * 180) / Math.PI;
          let el = cache.particles.get(particle.id);
          if (particle.kind === "star") {
            if (!el) {
              el = svgEl("path", { class: "squishy-caper-star" });
              cache.particles.set(particle.id, el);
              cache.particlesGroup!.append(el);
            }
            el.setAttribute("d", starPath(px, py, r * 1.15, r * 0.48));
            el.style.opacity = String(life);
            el.setAttribute("transform", `rotate(${deg} ${px} ${py})`);
          } else if (particle.kind === "heart") {
            if (!el) {
              el = svgEl("path", { class: "squishy-caper-heart" });
              cache.particles.set(particle.id, el);
              cache.particlesGroup!.append(el);
            }
            el.setAttribute("d", heartPath(px, py, r * 1.1));
            el.style.opacity = String(life);
            el.setAttribute("transform", `rotate(${deg * 0.35} ${px} ${py})`);
          } else {
            if (!el) {
              el = svgEl("circle", { class: "squishy-caper-bubble" });
              cache.particles.set(particle.id, el);
              cache.particlesGroup!.append(el);
            }
            el.setAttribute("cx", String(px));
            el.setAttribute("cy", String(py));
            el.setAttribute("r", String(r));
            el.style.opacity = String(life * 0.85);
          }
        }
        for (const [id, el] of cache.particles) {
          if (!activeIds.has(id)) {
            el.remove();
            cache.particles.delete(id);
          }
        }
      }

      if (state.callout) {
        const calloutEl = cache.calloutEl!;
        if (!cache.calloutVisible) {
          calloutEl.style.display = "";
          cache.calloutVisible = true;
        }
        calloutEl.setAttribute("x", String(CX + state.callout.x * RADIUS));
        calloutEl.setAttribute(
          "y",
          String(CY + state.callout.y * RADIUS - (state.callout.age / state.callout.maxAge) * 24),
        );
        calloutEl.style.opacity = String(Math.max(0, 1 - Math.pow(state.callout.age / state.callout.maxAge, 1.8)));
        if (cache.calloutText !== state.callout.text) {
          calloutEl.textContent = state.callout.text;
          cache.calloutText = state.callout.text;
        }
      } else if (cache.calloutVisible) {
        cache.calloutEl!.style.display = "none";
        cache.calloutVisible = false;
      }
    }

    if (showCaptionRef.current && captionRef.current) {
      const subCaption = squishySubCaption(state);
      const nextClass = subCaption ? "squishy-caper-quip" : "squishy-caper-hint";
      const nextText = subCaption ?? "psst — squish me";
      const nextOpacity = subCaption ? "1" : String(squishyHintOpacity(state));
      if (cache.captionClass !== nextClass) {
        captionRef.current.className = nextClass;
        cache.captionClass = nextClass;
      }
      if (cache.captionText !== nextText) {
        captionRef.current.textContent = nextText;
        cache.captionText = nextText;
      }
      if (cache.captionOpacity !== nextOpacity) {
        captionRef.current.style.opacity = nextOpacity;
        cache.captionOpacity = nextOpacity;
      }
    }
  };
  const syncDomRef = useRef(syncDom);
  syncDomRef.current = syncDom;

  const wakeLoopRef = useRef<() => void>(() => {});

  useEffect(() => {
    setSquishyOptions(stateRef.current!, { reducedMotion: effectiveReducedMotion, error });
    syncDomRef.current();
    wakeLoopRef.current();
  }, [effectiveReducedMotion, error]);

  useImperativeHandle(
    handleRef,
    () => ({
      poke: () => {
        pokeSquishy(stateRef.current!, false);
        playSquishySound(releaseSoundFor(stateRef.current!.mood), stateRef.current!.pokes, mutedRef.current);
        syncDomRef.current();
        wakeLoopRef.current();
      },
      fling: () => {
        pokeSquishy(stateRef.current!, true);
        playSquishySound(releaseSoundFor(stateRef.current!.mood), stateRef.current!.pokes, mutedRef.current);
        syncDomRef.current();
        wakeLoopRef.current();
      },
      crouch: () => {
        crouchSquishy(stateRef.current!);
        syncDomRef.current();
        wakeLoopRef.current();
      },
      nudge: (dirX = 0, dirY = 0, strength = 1) => {
        nudgeSquishy(stateRef.current!, dirX, dirY, strength);
        syncDomRef.current();
        wakeLoopRef.current();
      },
      reset: () => {
        stateRef.current = createSquishyState({
          reducedMotion: effectiveReducedMotion,
          error,
          restsWhenIdle: !showCaptionRef.current,
        });
        syncDomRef.current();
        wakeLoopRef.current();
      },
    }),
    [effectiveReducedMotion, error],
  );

  useEffect(() => {
    let rafId = 0;
    let idleTimerId: ReturnType<typeof setTimeout> | undefined;
    let lastTime = performance.now();
    let telemetryCarry = 0;
    // Off screen (scrolled away or in a hidden panel), the mascot pauses like a hidden tab.
    let visible = true;
    let focused = typeof document === "undefined" || document.hasFocus();

    const isActiveMotion = (state: SquishyCaperState) =>
      state.pressed ||
      state.hovering ||
      state.mood !== "idle" ||
      state.particles.length > 0 ||
      state.callout !== null ||
      Math.abs(state.squish) > 0.002 ||
      Math.abs(state.squishV) > 0.002 ||
      Math.abs(state.pullX) > 0.002 ||
      Math.abs(state.pullY) > 0.002 ||
      Math.abs(state.pullVx) > 0.002 ||
      Math.abs(state.pullVy) > 0.002 ||
      Math.abs(state.spin) > 0.002 ||
      Math.abs(state.spinV) > 0.002;

    const needsFrames = () => {
      const state = stateRef.current;
      if (!state) return false;
      if (state.error && !state.pressed && state.particles.length === 0 && state.callout === null) {
        return (
          Math.abs(state.squish) > 0.002 ||
          Math.abs(state.squishV) > 0.002 ||
          Math.abs(state.pullX) > 0.002 ||
          Math.abs(state.pullY) > 0.002 ||
          Math.abs(state.spin) > 0.002 ||
          Math.abs(state.spinV) > 0.002
        );
      }
      if (!state.reducedMotion) {
        if (variantRef.current !== "caper") return true;
        return !squishyAtRest(state);
      }
      return (
        state.pressed ||
        state.mood !== "idle" ||
        state.particles.length > 0 ||
        state.callout !== null ||
        Math.abs(state.squish) > 0.002 ||
        Math.abs(state.squishV) > 0.002
      );
    };

    const stop = () => {
      if (rafId) {
        cancelAnimationFrame(rafId);
        rafId = 0;
      }
      if (idleTimerId !== undefined) {
        clearTimeout(idleTimerId);
        idleTimerId = undefined;
      }
    };

    const canRun = () => {
      if (document.hidden || !visible) return false;
      if (focused || variantRef.current !== "caper" || trackWindowPointerRef.current) return true;
      const state = stateRef.current;
      return state ? isActiveMotion(state) : false;
    };

    const scheduleNext = (state: SquishyCaperState) => {
      if (!needsFrames()) return;
      if (isActiveMotion(state)) {
        rafId = requestAnimationFrame(frame);
      } else {
        // Gentle idle bounce/peek runs at ~30 fps instead of spinning 60–120 fps rAF.
        idleTimerId = setTimeout(() => {
          idleTimerId = undefined;
          if (canRun() && needsFrames()) {
            rafId = requestAnimationFrame(frame);
          }
        }, 33);
      }
    };

    const frame = (now: number) => {
      rafId = 0;
      if (!canRun()) return;
      const dt = (now - lastTime) / 1000;
      lastTime = now;
      const state = stateRef.current!;
      stepSquishy(state, dt);
      syncDomRef.current();

      telemetryCarry += dt;
      if (onTelemetryRef.current && telemetryCarry >= 0.08) {
        telemetryCarry = 0;
        onTelemetryRef.current({
          elapsed: state.elapsed,
          pokes: state.pokes,
          mood: state.mood,
          squish: state.squish + state.idleSquish,
          pullMag: Math.hypot(state.pullX, state.pullY),
          spinDeg: (state.spin * 180) / Math.PI,
          particles: state.particles.length,
        });
      }
      scheduleNext(state);
    };

    const start = () => {
      if (!canRun() || !needsFrames()) return;
      if (idleTimerId !== undefined) {
        clearTimeout(idleTimerId);
        idleTimerId = undefined;
      }
      if (rafId) return;
      lastTime = performance.now();
      rafId = requestAnimationFrame(frame);
    };
    wakeLoopRef.current = start;

    const onVisibility = () => {
      if (document.hidden) stop();
      else start();
    };
    const onFocus = () => {
      focused = true;
      start();
    };
    const onBlur = () => {
      focused = false;
      if (!canRun()) stop();
    };

    const stage = stageRef.current;
    const observer =
      stage && typeof IntersectionObserver !== "undefined"
        ? new IntersectionObserver(([entry]) => {
            visible = entry?.isIntersecting ?? true;
            if (!visible) stop();
            else start();
          })
        : undefined;
    if (stage) observer?.observe(stage);

    syncDomRef.current();
    start();
    document.addEventListener("visibilitychange", onVisibility);
    window.addEventListener("focus", onFocus);
    window.addEventListener("blur", onBlur);
    return () => {
      wakeLoopRef.current = () => {};
      observer?.disconnect();
      document.removeEventListener("visibilitychange", onVisibility);
      window.removeEventListener("focus", onFocus);
      window.removeEventListener("blur", onBlur);
      stop();
    };
  }, []);

  const activePointerIdRef = useRef<number | null>(null);

  const toNormalized = (clientX: number, clientY: number): { nx: number; ny: number } => {
    const rect = getSvgRect();
    if (!rect || rect.width <= 0 || rect.height <= 0) return { nx: 0, ny: 0 };
    const vx = ((clientX - rect.left) / rect.width) * VIEW_SIZE;
    const vy = ((clientY - rect.top) / rect.height) * VIEW_SIZE;
    return {
      nx: (vx - CX) / RADIUS,
      ny: (vy - CY) / RADIUS,
    };
  };

  const finishRelease = (pointerId?: number) => {
    if (pointerId !== undefined && activePointerIdRef.current !== null && pointerId !== activePointerIdRef.current) {
      return;
    }
    const capturedId = activePointerIdRef.current;
    activePointerIdRef.current = null;
    if (capturedId !== null && stageRef.current) {
      try {
        if (stageRef.current.hasPointerCapture?.(capturedId)) {
          stageRef.current.releasePointerCapture?.(capturedId);
        }
      } catch {
        // Capture may already have been released by the browser.
      }
    }
    const state = stateRef.current;
    if (!state || !state.pressed) return;
    const result = releaseSquishy(state);
    // A squish counts when it is let go, so a press-and-drag is one squish.
    recordSquishEvent(1, state.mood === "dizzy" ? 1 : 0, state.mood);
    onInteractionRef.current?.({
      type: "release",
      pokes: result.pokes,
      flung: result.flung,
      mood: state.mood,
      power: result.power,
    });
    playSquishySound(releaseSoundFor(state.mood), state.pokes, mutedRef.current);
    syncDomRef.current();
    wakeLoopRef.current();
  };
  const finishReleaseRef = useRef(finishRelease);
  finishReleaseRef.current = finishRelease;

  // Global release safety net: guarantees drags never stay stuck if pointer capture is lost,
  // the pointer releases over an iframe/outside the window, focus blurs, or a context menu opens.
  useEffect(() => {
    if (typeof window === "undefined") return;
    const onWindowPointerUp = (event: globalThis.PointerEvent) => {
      finishReleaseRef.current(event.pointerId);
    };
    const onWindowPointerCancel = (event: globalThis.PointerEvent) => {
      finishReleaseRef.current(event.pointerId);
    };
    const onWindowBlurOrMenu = () => {
      finishReleaseRef.current();
    };
    const onWindowDragMove = (event: globalThis.PointerEvent) => {
      const state = stateRef.current;
      if (!state?.pressed) return;
      if (event.pointerType === "mouse" && (event.buttons & 1) === 0) {
        finishReleaseRef.current();
        return;
      }
      if (activePointerIdRef.current !== null && event.pointerId !== activePointerIdRef.current) return;
      const rect = getSvgRect();
      if (!rect || rect.width <= 0 || rect.height <= 0) return;
      const vx = ((event.clientX - rect.left) / rect.width) * VIEW_SIZE;
      const vy = ((event.clientY - rect.top) / rect.height) * VIEW_SIZE;
      moveSquishy(state, (vx - CX) / RADIUS, (vy - CY) / RADIUS);
      wakeLoopRef.current();
    };

    window.addEventListener("pointerup", onWindowPointerUp);
    window.addEventListener("pointercancel", onWindowPointerCancel);
    window.addEventListener("pointermove", onWindowDragMove, { passive: true });
    window.addEventListener("blur", onWindowBlurOrMenu);
    window.addEventListener("contextmenu", onWindowBlurOrMenu);
    return () => {
      window.removeEventListener("pointerup", onWindowPointerUp);
      window.removeEventListener("pointercancel", onWindowPointerCancel);
      window.removeEventListener("pointermove", onWindowDragMove);
      window.removeEventListener("blur", onWindowBlurOrMenu);
      window.removeEventListener("contextmenu", onWindowBlurOrMenu);
    };
  }, []);

  // Watch the cursor anywhere in the window so the caper eagerly follows your mouse,
  // then falls back to its sneaky left/right "crossing the street" look after brief stillness.
  useEffect(() => {
    if (!trackWindowPointer || typeof window === "undefined") return;
    let idleTimer: ReturnType<typeof setTimeout> | null = null;

    const onWindowMove = (event: globalThis.PointerEvent) => {
      if (event.pointerType === "touch") return;
      const state = stateRef.current;
      if (!state) return;
      if (state.pressed) {
        if (event.pointerType === "mouse" && (event.buttons & 1) === 0) {
          finishReleaseRef.current();
        }
        return;
      }
      const rect = getSvgRect();
      if (!rect || rect.width <= 0 || rect.height <= 0) return;
      const centerX = rect.left + rect.width / 2;
      const centerY = rect.top + (rect.height * CY) / VIEW_SIZE;
      const scale = Math.max(rect.width * 1.4, 180);
      const nx = Math.tanh((event.clientX - centerX) / scale) * 1.9;
      const ny = Math.tanh((event.clientY - centerY) / scale) * 1.6;
      moveSquishy(state, nx, ny);
      wakeLoopRef.current();
      if (idleTimer !== null) clearTimeout(idleTimer);
      idleTimer = setTimeout(() => {
        if (stateRef.current && !stateRef.current.pressed) {
          leaveSquishy(stateRef.current);
        }
      }, WINDOW_GAZE_IDLE_MS);
    };

    const onWindowLeave = () => {
      if (idleTimer !== null) {
        clearTimeout(idleTimer);
        idleTimer = null;
      }
      if (stateRef.current && !stateRef.current.pressed) {
        leaveSquishy(stateRef.current);
      }
    };

    window.addEventListener("pointermove", onWindowMove, { passive: true });
    document.addEventListener("pointerleave", onWindowLeave);
    return () => {
      if (idleTimer !== null) clearTimeout(idleTimer);
      window.removeEventListener("pointermove", onWindowMove);
      document.removeEventListener("pointerleave", onWindowLeave);
    };
  }, [trackWindowPointer]);

  const handlePointerEnter = () => {
    onInteractionRef.current?.({ type: "hover", pokes: stateRef.current!.pokes });
    wakeLoopRef.current();
  };

  const handlePointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0 && event.pointerType === "mouse") return;
    activePointerIdRef.current = event.pointerId;
    try {
      event.currentTarget.setPointerCapture?.(event.pointerId);
    } catch {
      // Synthetic or unsupported pointers fall back to window listeners.
    }
    const { nx, ny } = toNormalized(event.clientX, event.clientY);
    pressSquishy(stateRef.current!, nx, ny);
    onInteractionRef.current?.({ type: "press", pokes: stateRef.current!.pokes });
    playSquishySound("squish", stateRef.current!.pokes, mutedRef.current);
    syncDomRef.current();
    wakeLoopRef.current();
  };

  const handlePointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const state = stateRef.current!;
    if (state.pressed) {
      if (event.pointerType === "mouse" && (event.buttons & 1) === 0) {
        finishRelease();
        return;
      }
      if (activePointerIdRef.current !== null && event.pointerId !== activePointerIdRef.current) return;
    }
    const { nx, ny } = toNormalized(event.clientX, event.clientY);
    moveSquishy(state, nx, ny);
    wakeLoopRef.current();
  };

  const handlePointerUp = (event: PointerEvent<HTMLDivElement>) => {
    finishRelease(event.pointerId);
  };

  const handlePointerCancel = (event: PointerEvent<HTMLDivElement>) => {
    finishRelease(event.pointerId);
  };

  const handleLostPointerCapture = (event: PointerEvent<HTMLDivElement>) => {
    finishRelease(event.pointerId);
  };

  const handlePointerLeave = () => {
    leaveSquishy(stateRef.current!);
    onInteractionRef.current?.({ type: "leave", pokes: stateRef.current!.pokes });
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === " " || event.key === "Enter") {
      event.preventDefault();
      pokeSquishy(stateRef.current!, event.shiftKey);
      const mood = stateRef.current!.mood;
      const flung = mood === "dizzy";
      recordSquishEvent(1, flung ? 1 : 0, mood);
      onInteractionRef.current?.({ type: "poke", pokes: stateRef.current!.pokes, flung, mood });
      playSquishySound(releaseSoundFor(mood), stateRef.current!.pokes, mutedRef.current);
      syncDomRef.current();
      wakeLoopRef.current();
    }
  };

  // Initial/SSR frame geometry (live animation frames update the SVG DOM directly via refs).
  const state = stateRef.current;
  const backLayers = buildVariantBackLayers(variant, state, CX, CY, RADIUS);
  const bodyPath = buildVariantBodyPath(variant, state, CX, CY, RADIUS);
  const shinePath = buildVariantShine(variant, state, CX, CY, RADIUS);
  const topShinePath = buildVariantTopShine(variant, state, CX, CY, RADIUS);
  const frontLayers = buildVariantFrontLayers(variant, state, CX, CY, RADIUS);
  const initialLayout = variantFaceLayout(variant);
  const facePt = (anchor: { x: number; y: number }) => {
    const d = deformCaperPoint(
      state,
      anchor.x * initialLayout.scale + initialLayout.offsetX,
      anchor.y * initialLayout.scale + initialLayout.offsetY,
      0.09,
    );
    return { x: CX + d.x * RADIUS, y: CY + d.y * RADIUS };
  };
  const leftEye = facePt(CAPER_FACE_ANCHORS.leftEye);
  const rightEye = facePt(CAPER_FACE_ANCHORS.rightEye);
  const mouth = facePt(CAPER_FACE_ANCHORS.mouth);
  const tiltDeg = (state.spin * 180) / Math.PI - 16;

  return (
    <div className={`squishy-caper-wrap${className ? ` ${className}` : ""}`}>
      <div
        ref={stageRef}
        role="img"
        tabIndex={0}
        draggable={false}
        aria-label={ariaLabel ?? "Squishy Caper mascot — drag, press, or press Space to squish"}
        className="squishy-caper-stage"
        style={{ width: size, height: size }}
        onDragStart={(event) => event.preventDefault()}
        onPointerEnter={handlePointerEnter}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerUp}
        onPointerCancel={handlePointerCancel}
        onLostPointerCapture={handleLostPointerCapture}
        onPointerLeave={handlePointerLeave}
        onKeyDown={handleKeyDown}
      >
        <svg
          ref={svgRef}
          viewBox={`0 0 ${VIEW_SIZE} ${VIEW_SIZE}`}
          width={size}
          height={size}
          className="squishy-caper-svg"
          aria-hidden="true"
        >
          {/* Soft ground shadow */}
          <ellipse
            ref={shadowRef}
            cx={CX}
            cy={158}
            rx={44}
            ry={8.5}
            className="squishy-caper-shadow"
            style={{ opacity: 0.28 }}
          />

          {/* Per-platform back accessories (leaf, flippers, antennae, buttons) */}
          <g ref={backLayerRef}>
            {backLayers.map((spec, index) => (
              <path
                key={index}
                d={spec.d}
                className={spec.className}
                style={spec.opacity !== undefined ? { opacity: spec.opacity } : undefined}
              />
            ))}
          </g>

          {/* Main malleable Caper body */}
          <path ref={bodyRef} d={bodyPath} className="squishy-caper-body" />

          {/* Soft upper highlight & iconic lower-right cheek shine */}
          <path ref={topShineRef} d={topShinePath} className="squishy-caper-top-shine" />
          <path ref={shineRef} d={shinePath} className="squishy-caper-shine" />

          {/* Per-platform front accessories (belly, Dynamic Island) */}
          <g ref={frontLayerRef}>
            {frontLayers.map((spec, index) => (
              <path
                key={index}
                d={spec.d}
                className={spec.className}
                style={spec.opacity !== undefined ? { opacity: spec.opacity } : undefined}
              />
            ))}
          </g>

          {/* Dynamic face, blush, sweatdrop, particles, and callouts */}
          <g ref={dynamicRef}>
            <ellipse
              cx={leftEye.x}
              cy={leftEye.y}
              rx={4.4}
              ry={4.4}
              className="squishy-caper-face-fill"
              transform={`rotate(${tiltDeg} ${leftEye.x} ${leftEye.y})`}
            />
            <ellipse
              cx={rightEye.x}
              cy={rightEye.y}
              rx={4.4}
              ry={4.4}
              className="squishy-caper-face-fill"
              transform={`rotate(${tiltDeg} ${rightEye.x} ${rightEye.y})`}
            />
            <path
              d={`M ${mouth.x - 6.4} ${mouth.y - 0.4} Q ${mouth.x} ${mouth.y + 5.2} ${mouth.x + 6.4} ${mouth.y - 1.2}`}
              className="squishy-caper-face-stroke"
              transform={`rotate(${tiltDeg} ${mouth.x} ${mouth.y})`}
            />
          </g>
        </svg>
      </div>

      {status}
      {showCaption && (
        <div className="squishy-caper-meta" aria-hidden="true">
          <span ref={captionRef} className="squishy-caper-hint" style={{ opacity: 0 }}>
            psst — squish me
          </span>
        </div>
      )}
    </div>
  );
}

function starPath(cx: number, cy: number, outerR: number, innerR: number): string {
  let d = "";
  for (let i = 0; i < 8; i++) {
    const r = i % 2 === 0 ? outerR : innerR;
    const angle = (i * Math.PI) / 4 - Math.PI / 2;
    const x = cx + Math.cos(angle) * r;
    const y = cy + Math.sin(angle) * r;
    d += `${i === 0 ? "M" : "L"} ${x.toFixed(1)} ${y.toFixed(1)} `;
  }
  return `${d}Z`;
}

function heartPath(cx: number, cy: number, r: number): string {
  return `M ${cx} ${cy + r * 0.75} C ${cx - r * 1.2} ${cy}, ${cx - r * 0.85} ${cy - r * 0.95}, ${cx} ${cy - r * 0.25} C ${cx + r * 0.85} ${cy - r * 0.95}, ${cx + r * 1.2} ${cy}, ${cx} ${cy + r * 0.75} Z`;
}
