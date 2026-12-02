import {
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
  type Ref,
} from "react";
import {
  buildCaperBodyPath,
  buildCaperShinePath,
  buildCaperTopShinePath,
  CAPER_FACE_ANCHORS,
  createSquishyState,
  crouchSquishy,
  deformCaperPoint,
  leaveSquishy,
  moveSquishy,
  pokeSquishy,
  pressSquishy,
  releaseSquishy,
  setSquishyOptions,
  squishyBlushOpacity,
  squishyHintOpacity,
  squishySubCaption,
  stepSquishy,
  type SquishyCaperState,
  type SquishyMood,
} from "./squishy-caper";
import { playSquishySound, type SquishySoundKind } from "./squishy-sounds";
import "./squishy-caper.css";

export interface SquishyCaperHandle {
  poke: () => void;
  fling: () => void;
  crouch: () => void;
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
  /** Show the delayed "psst — squish me" hint and playful sub-caption beneath the mascot. */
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

function buildEyeNode(
  x: number,
  y: number,
  mood: SquishyMood,
  isLeft: boolean,
  eyeScaleY: number,
  elapsed: number,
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
      const spin = (elapsed * 320 * (isLeft ? 1 : -1)) % 360;
      return svgEl("path", {
        d: `M ${x} ${y} m 0 -0.5 a 1.3 1.3 0 1 1 1.3 1.3 a 2.7 2.7 0 1 1 -2.9 -2.5 a 4.4 4.4 0 1 1 4.6 4.2`,
        class: "squishy-caper-face-stroke-thin",
        transform: `rotate(${spin} ${x} ${y})`,
      });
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

function buildMouthNode(x: number, y: number, mood: SquishyMood, tiltDeg: number): SVGElement {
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
    case "dizzy":
      return svgEl("path", {
        d: `M ${x - 7.5} ${y + 1} Q ${x - 3.8} ${y - 3} ${x} ${y + 1} T ${x + 7.5} ${y + 1}`,
        class: "squishy-caper-face-stroke-thin",
        transform: `rotate(${tiltDeg} ${x} ${y})`,
      });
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
  className,
}: SquishyCaperProps) {
  const systemReducedMotion = usePrefersReducedMotion();
  const effectiveReducedMotion = reducedMotion ?? systemReducedMotion;

  const stateRef = useRef<SquishyCaperState | null>(null);
  if (stateRef.current === null) {
    stateRef.current = createSquishyState({ reducedMotion: effectiveReducedMotion, error });
  }
  const stageRef = useRef<HTMLDivElement | null>(null);
  const svgRef = useRef<SVGSVGElement | null>(null);
  const shadowRef = useRef<SVGEllipseElement | null>(null);
  const bodyRef = useRef<SVGPathElement | null>(null);
  const topShineRef = useRef<SVGPathElement | null>(null);
  const shineRef = useRef<SVGPathElement | null>(null);
  const dynamicRef = useRef<SVGGElement | null>(null);
  const captionRef = useRef<HTMLSpanElement | null>(null);
  const showCaptionRef = useRef(showCaption);
  showCaptionRef.current = showCaption;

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

  /** Syncs the current physics frame directly to SVG DOM nodes without React re-renders. */
  const syncDom = () => {
    const state = stateRef.current;
    if (!state || !svgRef.current) return;

    stageRef.current?.classList.toggle("is-pressed", state.pressed);

    const totalSquish = state.squish + state.idleSquish;
    const shadowRx = Math.max(20, (44 + totalSquish * 14) * (1 + state.hopY * 0.85));
    const shadowRy = Math.max(4, (8.5 + totalSquish * 2) * (1 + state.hopY * 0.65));
    const shadowCx = CX + state.pullX * RADIUS * 0.24;
    const shadowOpacity = Math.max(0.1, 0.28 + state.hopY * 0.4);

    if (shadowRef.current) {
      shadowRef.current.setAttribute("cx", String(shadowCx));
      shadowRef.current.setAttribute("rx", String(shadowRx));
      shadowRef.current.setAttribute("ry", String(shadowRy));
      shadowRef.current.style.opacity = String(shadowOpacity);
    }
    if (bodyRef.current) bodyRef.current.setAttribute("d", buildCaperBodyPath(state, CX, CY, RADIUS));
    if (topShineRef.current) topShineRef.current.setAttribute("d", buildCaperTopShinePath(state, CX, CY, RADIUS));
    if (shineRef.current) shineRef.current.setAttribute("d", buildCaperShinePath(state, CX, CY, RADIUS));

    const dynamic = dynamicRef.current;
    if (dynamic) {
      const facePt = (anchor: { x: number; y: number }, extraX = 0, extraY = 0) => {
        const d = deformCaperPoint(state, anchor.x + extraX, anchor.y + extraY, 0.09);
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

      const nodes: SVGElement[] = [];
      if (blushOpacity > 0.02) {
        const blushGroup = svgEl("g", { class: "squishy-caper-blush", style: `opacity:${blushOpacity}` });
        blushGroup.append(
          svgEl("ellipse", {
            cx: leftCheek.x,
            cy: leftCheek.y,
            rx: 6.4,
            ry: 4.0,
            transform: `rotate(${tiltDeg} ${leftCheek.x} ${leftCheek.y})`,
          }),
          svgEl("ellipse", {
            cx: rightCheek.x,
            cy: rightCheek.y,
            rx: 6.4,
            ry: 4.0,
            transform: `rotate(${tiltDeg} ${rightCheek.x} ${rightCheek.y})`,
          }),
        );
        nodes.push(blushGroup);
      }

      if (state.mood === "cool") {
        nodes.push(
          svgEl("path", {
            d: `M ${leftEye.x} ${leftEye.y} L ${rightEye.x} ${rightEye.y}`,
            class: "squishy-caper-face-stroke-thin",
          }),
        );
      }
      nodes.push(
        buildEyeNode(leftEye.x, leftEye.y, state.mood, true, eyeScaleY, state.elapsed, tiltDeg),
        buildEyeNode(rightEye.x, rightEye.y, state.mood, false, eyeScaleY, state.elapsed, tiltDeg),
        buildMouthNode(mouth.x, mouth.y, state.mood, tiltDeg),
      );

      if (state.mood === "worried") {
        nodes.push(
          svgEl("path", {
            d: `M ${rightEye.x + 15} ${rightEye.y - 12} C ${rightEye.x + 19} ${rightEye.y - 5}, ${rightEye.x + 19} ${rightEye.y + 1}, ${rightEye.x + 15} ${rightEye.y + 1} C ${rightEye.x + 11} ${rightEye.y + 1}, ${rightEye.x + 11} ${rightEye.y - 5}, ${rightEye.x + 15} ${rightEye.y - 12} Z`,
            class: "squishy-caper-sweat",
          }),
        );
      }

      for (const particle of state.particles) {
        const life = 1 - particle.age / particle.maxAge;
        const px = CX + particle.x * RADIUS;
        const py = CY + particle.y * RADIUS;
        const r = particle.size * RADIUS * (0.65 + 0.5 * Math.sin(life * Math.PI));
        const deg = (particle.rotation * 180) / Math.PI;
        if (particle.kind === "star") {
          nodes.push(
            svgEl("path", {
              d: starPath(px, py, r * 1.15, r * 0.48),
              class: "squishy-caper-star",
              style: `opacity:${life}`,
              transform: `rotate(${deg} ${px} ${py})`,
            }),
          );
        } else if (particle.kind === "heart") {
          nodes.push(
            svgEl("path", {
              d: heartPath(px, py, r * 1.1),
              class: "squishy-caper-heart",
              style: `opacity:${life}`,
              transform: `rotate(${deg * 0.35} ${px} ${py})`,
            }),
          );
        } else {
          nodes.push(
            svgEl("circle", {
              cx: px,
              cy: py,
              r,
              class: "squishy-caper-bubble",
              style: `opacity:${life * 0.85}`,
            }),
          );
        }
      }

      if (state.callout) {
        const calloutNode = svgEl("text", {
          x: CX + state.callout.x * RADIUS,
          y: CY + state.callout.y * RADIUS - (state.callout.age / state.callout.maxAge) * 24,
          "text-anchor": "middle",
          class: "squishy-caper-callout",
          style: `opacity:${Math.max(0, 1 - Math.pow(state.callout.age / state.callout.maxAge, 1.8))}`,
        });
        calloutNode.textContent = state.callout.text;
        nodes.push(calloutNode);
      }

      dynamic.replaceChildren(...nodes);
    }

    if (showCaptionRef.current && captionRef.current) {
      const subCaption = squishySubCaption(state);
      if (subCaption) {
        captionRef.current.className = "squishy-caper-quip";
        captionRef.current.textContent = subCaption;
        captionRef.current.style.opacity = "1";
      } else {
        captionRef.current.className = "squishy-caper-hint";
        captionRef.current.textContent = "psst — squish me";
        captionRef.current.style.opacity = String(squishyHintOpacity(state));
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
      reset: () => {
        stateRef.current = createSquishyState({ reducedMotion: effectiveReducedMotion, error });
        syncDomRef.current();
        wakeLoopRef.current();
      },
    }),
    [effectiveReducedMotion, error],
  );

  useEffect(() => {
    let rafId = 0;
    let lastTime = performance.now();
    let telemetryCarry = 0;
    // Off screen (scrolled away or in a hidden panel), the mascot pauses like a hidden tab.
    let visible = true;
    let focused = typeof document === "undefined" || document.hasFocus();

    const needsFrames = () => {
      const state = stateRef.current;
      if (!state) return false;
      if (!state.reducedMotion) return true;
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
    };

    const frame = (now: number) => {
      rafId = 0;
      if (document.hidden || !visible || !focused) return;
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
      if (needsFrames()) rafId = requestAnimationFrame(frame);
    };

    const start = () => {
      if (rafId || document.hidden || !visible || !focused || !needsFrames()) return;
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
      stop();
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
    const el = svgRef.current;
    if (!el) return { nx: 0, ny: 0 };
    const rect = el.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return { nx: 0, ny: 0 };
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
      const el = svgRef.current;
      if (!el) return;
      const rect = el.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return;
      const vx = ((event.clientX - rect.left) / rect.width) * VIEW_SIZE;
      const vy = ((event.clientY - rect.top) / rect.height) * VIEW_SIZE;
      moveSquishy(state, (vx - CX) / RADIUS, (vy - CY) / RADIUS);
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
      const el = svgRef.current;
      if (!state || !el) return;
      if (state.pressed) {
        if (event.pointerType === "mouse" && (event.buttons & 1) === 0) {
          finishReleaseRef.current();
        }
        return;
      }
      const rect = el.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return;
      const centerX = rect.left + rect.width / 2;
      const centerY = rect.top + (rect.height * CY) / VIEW_SIZE;
      const scale = Math.max(rect.width * 1.4, 180);
      const nx = Math.tanh((event.clientX - centerX) / scale) * 1.9;
      const ny = Math.tanh((event.clientY - centerY) / scale) * 1.6;
      moveSquishy(state, nx, ny);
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
  const bodyPath = buildCaperBodyPath(state, CX, CY, RADIUS);
  const shinePath = buildCaperShinePath(state, CX, CY, RADIUS);
  const topShinePath = buildCaperTopShinePath(state, CX, CY, RADIUS);
  const facePt = (anchor: { x: number; y: number }) => {
    const d = deformCaperPoint(state, anchor.x, anchor.y, 0.09);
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
        aria-label="Squishy Caper mascot — drag, press, or press Space to squish"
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

          {/* Main malleable Caper body */}
          <path ref={bodyRef} d={bodyPath} className="squishy-caper-body" />

          {/* Soft upper highlight & iconic lower-right cheek shine */}
          <path ref={topShineRef} d={topShinePath} className="squishy-caper-top-shine" />
          <path ref={shineRef} d={shinePath} className="squishy-caper-shine" />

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
