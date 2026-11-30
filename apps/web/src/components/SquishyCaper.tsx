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

const VIEW_SIZE = 200;
const CX = 100;
const CY = 104;
const RADIUS = 52;
const REPORT_IDLE_MS = 2_000;
const MAX_REPORT_BATCH = 200;
const WINDOW_GAZE_IDLE_MS = 1_600;

function releaseSoundFor(mood: SquishyMood): SquishySoundKind {
  if (mood === "dizzy") return "dizzy";
  if (mood === "blep") return "blep";
  return "boing";
}

function sendSquishBatch(client: "web", squishes: number, flings: number) {
  if (typeof fetch !== "function" || (squishes <= 0 && flings <= 0)) return;
  let remainingSquishes = squishes;
  let remainingFlings = flings;
  while (remainingSquishes > 0 || remainingFlings > 0) {
    const batchSquishes = Math.min(remainingSquishes, MAX_REPORT_BATCH);
    const batchFlings = Math.min(remainingFlings, MAX_REPORT_BATCH);
    remainingSquishes -= batchSquishes;
    remainingFlings -= batchFlings;
    void fetch("/api/squishes", {
      method: "POST",
      credentials: "include",
      keepalive: true,
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ squishes: batchSquishes, flings: batchFlings, client }),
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
  const svgRef = useRef<SVGSVGElement | null>(null);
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
  const flushTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const flushPendingSquishes = () => {
    if (flushTimerRef.current !== null) {
      clearTimeout(flushTimerRef.current);
      flushTimerRef.current = null;
    }
    const client = reportClientRef.current;
    const squishes = pendingSquishesRef.current;
    const flings = pendingFlingsRef.current;
    pendingSquishesRef.current = 0;
    pendingFlingsRef.current = 0;
    if (!client || (squishes === 0 && flings === 0)) return;
    sendSquishBatch(client, squishes, flings);
  };

  const recordSquishEvent = (squishes: number, flings: number) => {
    if (!reportClientRef.current || (squishes === 0 && flings === 0)) return;
    pendingSquishesRef.current += squishes;
    pendingFlingsRef.current += flings;
    if (pendingSquishesRef.current >= MAX_REPORT_BATCH || pendingFlingsRef.current >= MAX_REPORT_BATCH) {
      flushPendingSquishes();
      return;
    }
    if (flushTimerRef.current !== null) clearTimeout(flushTimerRef.current);
    flushTimerRef.current = setTimeout(flushPendingSquishes, REPORT_IDLE_MS);
  };

  useEffect(() => () => flushPendingSquishes(), []);

  // Frame counter forces SVG redraw at display refresh rate while mounted
  const [, setTick] = useState(0);

  useEffect(() => {
    setSquishyOptions(stateRef.current!, { reducedMotion: effectiveReducedMotion, error });
    setTick((n) => n + 1);
  }, [effectiveReducedMotion, error]);

  useImperativeHandle(
    handleRef,
    () => ({
      poke: () => {
        pokeSquishy(stateRef.current!, false);
        playSquishySound(releaseSoundFor(stateRef.current!.mood), stateRef.current!.pokes, mutedRef.current);
        setTick((n) => n + 1);
      },
      fling: () => {
        pokeSquishy(stateRef.current!, true);
        playSquishySound(releaseSoundFor(stateRef.current!.mood), stateRef.current!.pokes, mutedRef.current);
        setTick((n) => n + 1);
      },
      crouch: () => {
        crouchSquishy(stateRef.current!);
        setTick((n) => n + 1);
      },
      reset: () => {
        stateRef.current = createSquishyState({ reducedMotion: effectiveReducedMotion, error });
        setTick((n) => n + 1);
      },
    }),
    [effectiveReducedMotion, error],
  );

  useEffect(() => {
    let rafId = 0;
    let lastTime = performance.now();
    let telemetryCarry = 0;

    const frame = (now: number) => {
      const dt = (now - lastTime) / 1000;
      lastTime = now;
      const state = stateRef.current!;
      stepSquishy(state, dt);
      setTick((n) => (n + 1) & 0x3fffffff);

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
      rafId = requestAnimationFrame(frame);
    };

    rafId = requestAnimationFrame(frame);
    return () => cancelAnimationFrame(rafId);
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
      if (!state || !el || state.pressed) return;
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

  const handlePointerEnter = () => {
    onInteractionRef.current?.({ type: "hover", pokes: stateRef.current!.pokes });
  };

  const handlePointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0 && event.pointerType === "mouse") return;
    event.currentTarget.setPointerCapture?.(event.pointerId);
    const { nx, ny } = toNormalized(event.clientX, event.clientY);
    pressSquishy(stateRef.current!, nx, ny);
    recordSquishEvent(1, 0);
    onInteractionRef.current?.({ type: "press", pokes: stateRef.current!.pokes });
    playSquishySound("squish", stateRef.current!.pokes, mutedRef.current);
    setTick((n) => n + 1);
  };

  const handlePointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const { nx, ny } = toNormalized(event.clientX, event.clientY);
    moveSquishy(stateRef.current!, nx, ny);
  };

  const handlePointerUp = (event: PointerEvent<HTMLDivElement>) => {
    if (event.currentTarget.hasPointerCapture?.(event.pointerId)) {
      event.currentTarget.releasePointerCapture?.(event.pointerId);
    }
    const wasPressed = stateRef.current!.pressed;
    const result = releaseSquishy(stateRef.current!);
    if (wasPressed) {
      if (stateRef.current!.mood === "dizzy") recordSquishEvent(0, 1);
      onInteractionRef.current?.({ type: "release", pokes: result.pokes, flung: result.flung });
      playSquishySound(releaseSoundFor(stateRef.current!.mood), stateRef.current!.pokes, mutedRef.current);
    }
    setTick((n) => n + 1);
  };

  const handlePointerCancel = () => {
    const result = releaseSquishy(stateRef.current!);
    onInteractionRef.current?.({ type: "release", pokes: result.pokes, flung: result.flung });
    setTick((n) => n + 1);
  };

  const handlePointerLeave = () => {
    leaveSquishy(stateRef.current!);
    onInteractionRef.current?.({ type: "leave", pokes: stateRef.current!.pokes });
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === " " || event.key === "Enter") {
      event.preventDefault();
      pokeSquishy(stateRef.current!, event.shiftKey);
      const flung = stateRef.current!.mood === "dizzy";
      recordSquishEvent(1, flung ? 1 : 0);
      onInteractionRef.current?.({ type: "poke", pokes: stateRef.current!.pokes, flung });
      playSquishySound(releaseSoundFor(stateRef.current!.mood), stateRef.current!.pokes, mutedRef.current);
      setTick((n) => n + 1);
    }
  };

  const state = stateRef.current;
  const bodyPath = buildCaperBodyPath(state, CX, CY, RADIUS);
  const shinePath = buildCaperShinePath(state, CX, CY, RADIUS);
  const topShinePath = buildCaperTopShinePath(state, CX, CY, RADIUS);

  // Deformed facial coordinates with slight 3D berry parallax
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

  // Ground shadow reacts smoothly to bounce height and squish width
  const totalSquish = state.squish + state.idleSquish;
  const shadowRx = Math.max(20, (44 + totalSquish * 14) * (1 + state.hopY * 0.85));
  const shadowRy = Math.max(4, (8.5 + totalSquish * 2) * (1 + state.hopY * 0.65));
  const shadowCx = CX + state.pullX * RADIUS * 0.24;
  const shadowOpacity = Math.max(0.1, 0.28 + state.hopY * 0.4);

  const blushOpacity = squishyBlushOpacity(state);
  const isBlinking = state.mood === "idle" && state.blinkProgress > 0.35;
  const eyeScaleY = isBlinking ? Math.max(0.14, 1 - state.blinkProgress * 0.9) : 1;
  const tiltDeg = (state.spin * 180) / Math.PI - 16; // -16deg matches Caper's iconic tilted grin

  const hintOpacity = showCaption ? squishyHintOpacity(state) : 0;
  const subCaption = showCaption ? squishySubCaption(state) : null;

  return (
    <div className={`squishy-caper-wrap${className ? ` ${className}` : ""}`}>
      <div
        role="img"
        tabIndex={0}
        aria-label="Squishy Caper mascot — drag, press, or press Space to squish"
        className={`squishy-caper-stage${state.pressed ? " is-pressed" : ""}`}
        style={{ width: size, height: size }}
        onPointerEnter={handlePointerEnter}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerUp}
        onPointerCancel={handlePointerCancel}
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
            cx={shadowCx}
            cy={158}
            rx={shadowRx}
            ry={shadowRy}
            className="squishy-caper-shadow"
            style={{ opacity: shadowOpacity }}
          />

          {/* Main malleable Caper body */}
          <path d={bodyPath} className="squishy-caper-body" />

          {/* Soft upper highlight & iconic lower-right cheek shine */}
          <path d={topShinePath} className="squishy-caper-top-shine" />
          <path d={shinePath} className="squishy-caper-shine" />

          {/* Rosy cheeks: bright on joyful/squished/goofy moods, soft & warm while hovering or idling */}
          {blushOpacity > 0.02 && (
            <g className="squishy-caper-blush" style={{ opacity: blushOpacity }}>
              <ellipse
                cx={leftCheek.x}
                cy={leftCheek.y}
                rx={6.4}
                ry={4.0}
                transform={`rotate(${tiltDeg} ${leftCheek.x} ${leftCheek.y})`}
              />
              <ellipse
                cx={rightCheek.x}
                cy={rightCheek.y}
                rx={6.4}
                ry={4.0}
                transform={`rotate(${tiltDeg} ${rightCheek.x} ${rightCheek.y})`}
              />
            </g>
          )}

          {/* Eyes */}
          {renderEye(leftEye.x, leftEye.y, state.mood, true, eyeScaleY, state.elapsed, tiltDeg)}
          {renderEye(rightEye.x, rightEye.y, state.mood, false, eyeScaleY, state.elapsed, tiltDeg)}

          {/* Mouth */}
          {renderMouth(mouth.x, mouth.y, state.mood, tiltDeg)}

          {/* Little sweatdrop when worried/error */}
          {state.mood === "worried" && (
            <path
              d={`M ${rightEye.x + 15} ${rightEye.y - 12} C ${rightEye.x + 19} ${rightEye.y - 5}, ${rightEye.x + 19} ${rightEye.y + 1}, ${rightEye.x + 15} ${rightEye.y + 1} C ${rightEye.x + 11} ${rightEye.y + 1}, ${rightEye.x + 11} ${rightEye.y - 5}, ${rightEye.x + 15} ${rightEye.y - 12} Z`}
              className="squishy-caper-sweat"
            />
          )}

          {/* Bursting brine bubbles, stars, and mini hearts */}
          {state.particles.map((particle) => {
            const life = 1 - particle.age / particle.maxAge;
            const px = CX + particle.x * RADIUS;
            const py = CY + particle.y * RADIUS;
            const r = particle.size * RADIUS * (0.65 + 0.5 * Math.sin(life * Math.PI));
            const deg = (particle.rotation * 180) / Math.PI;
            if (particle.kind === "star") {
              return (
                <path
                  key={particle.id}
                  d={starPath(px, py, r * 1.15, r * 0.48)}
                  className="squishy-caper-star"
                  style={{ opacity: life }}
                  transform={`rotate(${deg} ${px} ${py})`}
                />
              );
            }
            if (particle.kind === "heart") {
              return (
                <path
                  key={particle.id}
                  d={heartPath(px, py, r * 1.1)}
                  className="squishy-caper-heart"
                  style={{ opacity: life }}
                  transform={`rotate(${deg * 0.35} ${px} ${py})`}
                />
              );
            }
            return (
              <circle
                key={particle.id}
                cx={px}
                cy={py}
                r={r}
                className="squishy-caper-bubble"
                style={{ opacity: life * 0.85 }}
              />
            );
          })}

          {/* Floating silly sound-effect callout */}
          {state.callout && (
            <text
              x={CX + state.callout.x * RADIUS}
              y={CY + state.callout.y * RADIUS - (state.callout.age / state.callout.maxAge) * 24}
              textAnchor="middle"
              className="squishy-caper-callout"
              style={{
                opacity: Math.max(0, 1 - Math.pow(state.callout.age / state.callout.maxAge, 1.8)),
              }}
            >
              {state.callout.text}
            </text>
          )}
        </svg>
      </div>

      {showCaption && (
        <div className="squishy-caper-meta" aria-hidden="true">
          {subCaption ? (
            <span className="squishy-caper-quip">{subCaption}</span>
          ) : (
            <span className="squishy-caper-hint" style={{ opacity: hintOpacity }}>
              psst — squish me
            </span>
          )}
        </div>
      )}
    </div>
  );
}

function renderEye(
  x: number,
  y: number,
  mood: SquishyMood,
  isLeft: boolean,
  eyeScaleY: number,
  elapsed: number,
  tiltDeg: number,
) {
  switch (mood) {
    case "squished":
      // Scrunched "> <" eyes
      return (
        <path
          d={
            isLeft
              ? `M ${x - 4.5} ${y - 3.8} L ${x + 3.2} ${y} L ${x - 4.5} ${y + 3.8}`
              : `M ${x + 4.5} ${y - 3.8} L ${x - 3.2} ${y} L ${x + 4.5} ${y + 3.8}`
          }
          className="squishy-caper-face-stroke"
          transform={`rotate(${tiltDeg} ${x} ${y})`}
        />
      );
    case "happy":
      // Beaming "^ ^" arcs
      return (
        <path
          d={`M ${x - 4.8} ${y + 1.5} Q ${x} ${y - 5.5} ${x + 4.8} ${y + 1.5}`}
          className="squishy-caper-face-stroke"
          transform={`rotate(${tiltDeg} ${x} ${y})`}
        />
      );
    case "stretched":
      // Wide surprised googly "O O" eyes with tiny shine dot
      return (
        <g>
          <circle cx={x} cy={y} r={5.4} className="squishy-caper-face-fill" />
          <circle cx={x - 1.7} cy={y - 1.8} r={1.8} className="squishy-caper-eye-glint" />
        </g>
      );
    case "dizzy": {
      // Spinning "@ @" spiral eyes
      const spin = (elapsed * 320 * (isLeft ? 1 : -1)) % 360;
      return (
        <path
          d={`M ${x} ${y} m 0 -0.5 a 1.3 1.3 0 1 1 1.3 1.3 a 2.7 2.7 0 1 1 -2.9 -2.5 a 4.4 4.4 0 1 1 4.6 4.2`}
          className="squishy-caper-face-stroke-thin"
          transform={`rotate(${spin} ${x} ${y})`}
        />
      );
    }
    case "blep":
      // Silly asymmetrical wink / wide eye
      if (isLeft) {
        return (
          <g>
            <circle cx={x} cy={y} r={5.0} className="squishy-caper-face-fill" />
            <circle cx={x - 1.4} cy={y - 1.5} r={1.5} className="squishy-caper-eye-glint" />
          </g>
        );
      }
      return (
        <path
          d={`M ${x - 4.5} ${y + 0.5} Q ${x} ${y - 4.5} ${x + 4.5} ${y + 0.5}`}
          className="squishy-caper-face-stroke"
          transform={`rotate(${tiltDeg} ${x} ${y})`}
        />
      );
    case "worried":
      return (
        <g transform={`rotate(${tiltDeg} ${x} ${y})`}>
          <circle cx={x} cy={y + 0.8} r={3.6} className="squishy-caper-face-fill" />
          <path
            d={
              isLeft ? `M ${x - 5} ${y - 4.5} L ${x + 3.5} ${y - 6.8}` : `M ${x - 3.5} ${y - 6.8} L ${x + 5} ${y - 4.5}`
            }
            className="squishy-caper-face-stroke-thin"
          />
        </g>
      );
    case "idle":
    default:
      return (
        <ellipse
          cx={x}
          cy={y}
          rx={4.4}
          ry={4.4 * eyeScaleY}
          className="squishy-caper-face-fill"
          transform={`rotate(${tiltDeg} ${x} ${y})`}
        />
      );
  }
}

function renderMouth(x: number, y: number, mood: SquishyMood, tiltDeg: number) {
  switch (mood) {
    case "squished":
      return (
        <ellipse
          cx={x}
          cy={y + 1}
          rx={3.1}
          ry={2.4}
          className="squishy-caper-face-fill"
          transform={`rotate(${tiltDeg} ${x} ${y})`}
        />
      );
    case "stretched":
      return (
        <ellipse
          cx={x}
          cy={y + 1.5}
          rx={4.2}
          ry={5.4}
          className="squishy-caper-face-fill"
          transform={`rotate(${tiltDeg} ${x} ${y})`}
        />
      );
    case "happy":
      return (
        <path
          d={`M ${x - 7.5} ${y - 1.2} Q ${x} ${y + 8.5} ${x + 7.5} ${y - 1.2}`}
          className="squishy-caper-face-stroke"
          transform={`rotate(${tiltDeg} ${x} ${y})`}
        />
      );
    case "blep":
      return (
        <g transform={`rotate(${tiltDeg} ${x} ${y})`}>
          <path
            d={`M ${x - 6.5} ${y - 0.5} Q ${x} ${y + 4.5} ${x + 6.5} ${y - 0.5}`}
            className="squishy-caper-face-stroke"
          />
          <path
            d={`M ${x - 2.6} ${y + 1.8} C ${x - 3.2} ${y + 8.8}, ${x + 3.8} ${y + 8.8}, ${x + 3.2} ${y + 1.8} Z`}
            className="squishy-caper-tongue"
          />
        </g>
      );
    case "dizzy":
      return (
        <path
          d={`M ${x - 7.5} ${y + 1} Q ${x - 3.8} ${y - 3} ${x} ${y + 1} T ${x + 7.5} ${y + 1}`}
          className="squishy-caper-face-stroke-thin"
          transform={`rotate(${tiltDeg} ${x} ${y})`}
        />
      );
    case "worried":
      return (
        <path
          d={`M ${x - 5.5} ${y + 3.2} Q ${x} ${y - 2.5} ${x + 5.5} ${y + 3.2}`}
          className="squishy-caper-face-stroke-thin"
          transform={`rotate(${tiltDeg} ${x} ${y})`}
        />
      );
    case "idle":
    default:
      return (
        <path
          d={`M ${x - 6.4} ${y - 0.4} Q ${x} ${y + 5.2} ${x + 6.4} ${y - 1.2}`}
          className="squishy-caper-face-stroke"
          transform={`rotate(${tiltDeg} ${x} ${y})`}
        />
      );
  }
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
