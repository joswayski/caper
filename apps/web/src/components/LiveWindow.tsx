import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Link, useNavigate } from "@tanstack/react-router";
import { attachLiveMotion } from "./liveMotion";
import SquishyCaper, { type SquishyCaperHandle, type SquishyInteractionEvent } from "./SquishyCaper";
import "./live-window.css";

type DemoPhase = "loading" | "popping" | "revealed";

type BurstKind = "bubble" | "star" | "heart";

interface BurstParticle {
  kind: BurstKind;
  x: number;
  y: number;
  vx: number;
  vy: number;
  radius: number;
  rotation: number;
  spin: number;
  color: string;
  alpha: number;
  decay: number;
}

interface Shockwave {
  x: number;
  y: number;
  radius: number;
  maxRadius: number;
  alpha: number;
}

const BUBBLE_COLORS = ["#6f9948", "#77a659", "#b9d9a3", "#4cc970"] as const;
/**
 * Give the Caper a quick, playful peek before bursting into the live demo.
 */
const MIN_INTRO_MS = 1_400;
/** Brief breathing room while hovering directly over the Caper. */
const HOVER_GRACE_MS = 700;
/** Short extra playtime when poking/squishing, always bounded by MAX_INTRO_MS. */
const PLAY_GRACE_MS = 1_100;
/** Hard cap on hover/click grace extensions once /demo is ready. */
const MAX_INTRO_MS = 4_000;
/** Absolute ceiling even if a pointer is still held down so the demo always reveals. */
const HARD_MAX_INTRO_MS = 5_000;
/** Anticipation crouch before the Caper pops open into the live window. */
const POP_ANTICIPATION_MS = 180;
/** Ceiling so the demo reveals even if the frame message is never delivered. */
const READY_FALLBACK_MS = 4_000;
/** Remove the overlay and particle canvas once the burst settles. */
const FX_CLEANUP_MS = 820;
/** Brief buffer after the demo reveals before the Join pill pops up and accepts clicks. */
const ACTIVATOR_DELAY_MS = 400;

function drawStar(ctx: CanvasRenderingContext2D, r: number) {
  ctx.beginPath();
  for (let i = 0; i < 8; i++) {
    const rad = i % 2 === 0 ? r * 1.2 : r * 0.48;
    const a = (i * Math.PI) / 4 - Math.PI / 2;
    const x = Math.cos(a) * rad;
    const y = Math.sin(a) * rad;
    if (i === 0) ctx.moveTo(x, y);
    else ctx.lineTo(x, y);
  }
  ctx.closePath();
  ctx.fill();
}

function drawHeart(ctx: CanvasRenderingContext2D, r: number) {
  ctx.beginPath();
  ctx.moveTo(0, r * 0.78);
  ctx.bezierCurveTo(-r * 1.2, 0, -r * 0.85, -r * 0.95, 0, -r * 0.24);
  ctx.bezierCurveTo(r * 0.85, -r * 0.95, r * 1.2, 0, 0, r * 0.78);
  ctx.closePath();
  ctx.fill();
}

/**
 * The homepage's window onto Caper: the real app (the /demo route) running
 * against an in-browser demo server with fictional people. While `/demo` boots
 * quietly behind it, an interactive Squishy Caper watches your mouse, sneaks a
 * left-right look around, lets you squish/stretch/fling it with bloops, stars,
 * hearts, and blushing, and then bursts open into the live 3D window.
 */
export default function LiveWindow({ joinTo }: { joinTo: "/login" | "/profile" | "/spaces" }) {
  const navigate = useNavigate();
  const stageRef = useRef<HTMLDivElement>(null);
  const sceneRef = useRef<HTMLDivElement>(null);
  const frameRef = useRef<HTMLIFrameElement>(null);
  const fxCanvasRef = useRef<HTMLCanvasElement>(null);
  const squishyRef = useRef<SquishyCaperHandle>(null);

  const [phase, setPhase] = useState<DemoPhase>("loading");
  const [fxVisible, setFxVisible] = useState(true);
  const [activatorReady, setActivatorReady] = useState(false);
  const phaseRef = useRef<DemoPhase>("loading");
  phaseRef.current = phase;
  const activatorReadyRef = useRef(false);
  activatorReadyRef.current = activatorReady;
  const joinToRef = useRef(joinTo);
  joinToRef.current = joinTo;

  const burstRef = useRef<() => void>(() => undefined);
  const scheduleRevealRef = useRef<() => void>(() => undefined);
  const interactionRef = useRef({
    demoReady: false,
    mountedAt: 0,
    earliestRevealAt: 0,
    pressed: false,
    hovering: false,
  });

  useLayoutEffect(() => {
    const stage = stageRef.current;
    const scene = sceneRef.current;
    if (!stage || !scene) return;
    const attached = attachLiveMotion(stage, scene, {
      bounds: () => stage.closest<HTMLElement>("[data-live-bounds]"),
      activate: () => {
        if (activatorReadyRef.current) void navigate({ to: joinToRef.current });
      },
      deactivate: () => undefined,
      interacted: () => undefined,
    });
    stage.dataset.ready = "";
    return () => attached.detach();
  }, [navigate]);

  useEffect(() => {
    const stage = stageRef.current;
    const frame = frameRef.current;
    if (!stage || !frame) return;
    // The demo's clock stops while it is off screen, and resumes where it was.
    const observer = new IntersectionObserver(([entry]) => {
      frame.contentWindow?.postMessage(
        { type: "caper-demo-visibility", visible: entry?.isIntersecting ?? true },
        window.location.origin,
      );
    });
    observer.observe(stage);
    return () => observer.disconnect();
  }, []);

  // Wait for /demo to paint AND let the sneaky peek + brief squishing finish before bursting open.
  useEffect(() => {
    const frame = frameRef.current;
    const now = performance.now();
    interactionRef.current = {
      demoReady: false,
      mountedAt: now,
      earliestRevealAt: now + MIN_INTRO_MS,
      pressed: false,
      hovering: false,
    };

    let poppingStarted = false;
    let delayTimer = 0;
    let popTimer = 0;
    let cleanupTimer = 0;

    const beginPop = () => {
      if (poppingStarted) return;
      poppingStarted = true;
      window.clearTimeout(fallbackTimer);
      window.clearTimeout(hardMaxTimer);
      window.clearTimeout(delayTimer);

      const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
      if (reduced) {
        phaseRef.current = "revealed";
        setPhase("revealed");
        setFxVisible(false);
        return;
      }

      phaseRef.current = "popping";
      setPhase("popping");
      squishyRef.current?.crouch();

      popTimer = window.setTimeout(() => {
        burstRef.current();
        phaseRef.current = "revealed";
        setPhase("revealed");
        cleanupTimer = window.setTimeout(() => setFxVisible(false), FX_CLEANUP_MS);
      }, POP_ANTICIPATION_MS);
    };

    const scheduleReveal = () => {
      if (poppingStarted) return;
      const state = interactionRef.current;
      if (!state.demoReady) return;
      window.clearTimeout(delayTimer);

      const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
      if (reduced) {
        beginPop();
        return;
      }

      const hardDeadline = state.mountedAt + HARD_MAX_INTRO_MS;
      const nowMs = performance.now();
      // While the user is actively holding down the mascot, wait until release — up to HARD_MAX_INTRO_MS.
      if (state.pressed && nowMs < hardDeadline) {
        delayTimer = window.setTimeout(
          () => {
            beginPop();
          },
          Math.max(0, hardDeadline - nowMs),
        );
        return;
      }

      const cappedTarget = Math.min(state.earliestRevealAt, state.mountedAt + MAX_INTRO_MS);
      const wait = Math.max(0, cappedTarget - nowMs);
      delayTimer = window.setTimeout(() => {
        const current = interactionRef.current;
        const currentNow = performance.now();
        if (current.pressed && currentNow < hardDeadline) {
          scheduleReveal();
          return;
        }
        const remaining = Math.min(current.earliestRevealAt, current.mountedAt + MAX_INTRO_MS) - currentNow;
        if (remaining > 16) {
          scheduleReveal();
          return;
        }
        beginPop();
      }, wait);
    };

    scheduleRevealRef.current = scheduleReveal;

    const markReady = () => {
      if (interactionRef.current.demoReady) return;
      interactionRef.current.demoReady = true;
      window.clearTimeout(fallbackTimer);
      scheduleReveal();
    };

    const ping = () => {
      frame?.contentWindow?.postMessage({ type: "caper-demo-ping" }, window.location.origin);
    };

    const onMessage = (event: MessageEvent) => {
      if (event.origin !== window.location.origin) return;
      const data = event.data as { type?: unknown } | null;
      if (data?.type === "caper-demo-ready") markReady();
    };

    window.addEventListener("message", onMessage);
    frame?.addEventListener("load", ping);
    ping();
    const fallbackTimer = window.setTimeout(markReady, READY_FALLBACK_MS);
    const hardMaxTimer = window.setTimeout(() => {
      interactionRef.current.demoReady = true;
      beginPop();
    }, HARD_MAX_INTRO_MS);

    return () => {
      scheduleRevealRef.current = () => undefined;
      window.removeEventListener("message", onMessage);
      frame?.removeEventListener("load", ping);
      window.clearTimeout(fallbackTimer);
      window.clearTimeout(hardMaxTimer);
      window.clearTimeout(delayTimer);
      window.clearTimeout(popTimer);
      window.clearTimeout(cleanupTimer);
    };
  }, []);

  const handleInteraction = useCallback((event: SquishyInteractionEvent) => {
    if (phaseRef.current !== "loading") return;
    const state = interactionRef.current;
    const now = performance.now();
    const cap = state.mountedAt + MAX_INTRO_MS;
    switch (event.type) {
      case "hover":
        state.hovering = true;
        state.earliestRevealAt = Math.min(cap, Math.max(state.earliestRevealAt, now + HOVER_GRACE_MS));
        scheduleRevealRef.current();
        break;
      case "leave":
        state.hovering = false;
        scheduleRevealRef.current();
        break;
      case "press":
        state.pressed = true;
        state.earliestRevealAt = Math.min(cap, Math.max(state.earliestRevealAt, now + PLAY_GRACE_MS));
        scheduleRevealRef.current();
        break;
      case "release":
        state.pressed = false;
        state.earliestRevealAt = Math.min(cap, Math.max(state.earliestRevealAt, now + PLAY_GRACE_MS));
        scheduleRevealRef.current();
        break;
      case "poke":
        state.earliestRevealAt = Math.min(cap, Math.max(state.earliestRevealAt, now + PLAY_GRACE_MS));
        scheduleRevealRef.current();
        break;
    }
  }, []);

  // Celebratory burst canvas (stars, hearts, green bubbles, and shockwave ring) when popping into the 3D window.
  useEffect(() => {
    if (!fxVisible) return;
    const stage = stageRef.current;
    const canvas = fxCanvasRef.current;
    if (!stage || !canvas) return;
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)");
    if (reduced.matches) return;

    const ctx = canvas.getContext("2d");
    const particles: BurstParticle[] = [];
    const waves: Shockwave[] = [];
    let frameId = 0;

    const sizeCanvas = () => {
      const rect = stage.getBoundingClientRect();
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      canvas.width = Math.max(1, Math.round(rect.width * dpr));
      canvas.height = Math.max(1, Math.round(rect.height * dpr));
      ctx?.setTransform(dpr, 0, 0, dpr, 0, 0);
    };
    sizeCanvas();
    const resizeObserver = new ResizeObserver(sizeCanvas);
    resizeObserver.observe(stage);

    const draw = () => {
      frameId = 0;
      if (ctx) {
        const rect = stage.getBoundingClientRect();
        ctx.clearRect(0, 0, rect.width, rect.height);
        for (let i = waves.length - 1; i >= 0; i--) {
          const wave = waves[i]!;
          wave.radius += (wave.maxRadius - wave.radius) * 0.16;
          wave.alpha *= 0.9;
          if (wave.alpha <= 0.02) {
            waves.splice(i, 1);
            continue;
          }
          ctx.globalAlpha = wave.alpha;
          ctx.strokeStyle = "#77a659";
          ctx.lineWidth = 2;
          ctx.beginPath();
          ctx.arc(wave.x, wave.y, wave.radius, 0, Math.PI * 2);
          ctx.stroke();
        }
        for (let i = particles.length - 1; i >= 0; i--) {
          const p = particles[i]!;
          p.x += p.vx;
          p.y += p.vy;
          p.vy += 0.14;
          p.vx *= 0.96;
          p.rotation += p.spin;
          p.alpha -= p.decay;
          if (p.alpha <= 0) {
            particles.splice(i, 1);
            continue;
          }
          ctx.save();
          ctx.globalAlpha = p.alpha;
          ctx.translate(p.x, p.y);
          ctx.rotate(p.rotation);
          ctx.fillStyle = p.color;
          if (p.kind === "star") {
            drawStar(ctx, p.radius);
          } else if (p.kind === "heart") {
            drawHeart(ctx, p.radius);
          } else {
            ctx.beginPath();
            ctx.arc(0, 0, p.radius, 0, Math.PI * 2);
            ctx.fill();
          }
          ctx.restore();
        }
        ctx.globalAlpha = 1;
      }

      if (particles.length > 0 || waves.length > 0) {
        frameId = requestAnimationFrame(draw);
      }
    };

    burstRef.current = () => {
      const rect = stage.getBoundingClientRect();
      const cx = rect.width / 2;
      const cy = rect.height / 2;
      const kinds: BurstKind[] = ["bubble", "star", "bubble", "heart", "star"];
      const count = 30;
      for (let i = 0; i < count; i++) {
        const kind = kinds[i % kinds.length] ?? "bubble";
        const angle = (Math.PI * 2 * i) / count + (Math.random() - 0.5) * 0.38;
        const speed = 3.2 + Math.random() * 6.4;
        const color =
          kind === "star" ? "#e2c36b" : kind === "heart" ? "#eb8090" : BUBBLE_COLORS[i % BUBBLE_COLORS.length]!;
        particles.push({
          kind,
          x: cx + (Math.random() - 0.5) * 18,
          y: cy + (Math.random() - 0.5) * 18,
          vx: Math.cos(angle) * speed,
          vy: Math.sin(angle) * speed - 1.5,
          radius: (kind === "bubble" ? 3.2 : 5.2) + Math.random() * 4.2,
          rotation: Math.random() * Math.PI * 2,
          spin: (Math.random() - 0.5) * 0.16,
          color,
          alpha: 1,
          decay: 0.019 + Math.random() * 0.014,
        });
      }
      waves.push({
        x: cx,
        y: cy,
        radius: 40,
        maxRadius: Math.min(rect.width, rect.height) * 0.45,
        alpha: 0.55,
      });
      if (!frameId) {
        frameId = requestAnimationFrame(draw);
      }
    };

    return () => {
      cancelAnimationFrame(frameId);
      resizeObserver.disconnect();
      burstRef.current = () => undefined;
    };
  }, [fxVisible]);

  // Brief buffer after the demo reveals before the Join pill accepts clicks,
  // so fast clicking on the intro Squishy Caper never clicks straight through.
  useEffect(() => {
    if (phase !== "revealed") {
      setActivatorReady(false);
      return;
    }
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      setActivatorReady(true);
      return;
    }
    const timer = window.setTimeout(() => setActivatorReady(true), ACTIVATOR_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [phase]);

  return (
    <div
      className="live-stage"
      data-demo-state={phase}
      data-activator-ready={activatorReady ? "true" : "false"}
      ref={stageRef}
      suppressHydrationWarning
    >
      <div className="live-scene" ref={sceneRef} suppressHydrationWarning>
        <div className="live-shadow" aria-hidden="true" />
        <div className="live-chassis" aria-hidden="true">
          <span data-side="top" />
          <span data-side="right" />
          <span data-side="bottom" />
          <span data-side="left" />
          {["top-left", "top-right", "bottom-right", "bottom-left"].map((corner) => (
            <span className="live-chassis-corner" data-corner={corner} key={corner}>
              <span />
              <span />
              <span />
            </span>
          ))}
        </div>
        <div className="live-window">
          <iframe
            ref={frameRef}
            className="live-frame"
            src="/demo"
            title="Caper demo: a simulated conversation with fictional people"
            tabIndex={-1}
            aria-hidden="true"
          />
        </div>
        <Link
          className="live-activator"
          data-live-activator
          data-live-control
          to={joinTo}
          preload={joinTo === "/spaces" ? "intent" : false}
          aria-label={joinTo === "/spaces" ? "Open Caper" : joinTo === "/profile" ? "Finish setup" : "Join Caper"}
          aria-hidden={!activatorReady}
          tabIndex={activatorReady ? 0 : -1}
          draggable={false}
          onClick={(event) => {
            if (!activatorReady) event.preventDefault();
          }}
        >
          <span className="live-invite">
            <span className="live-invite-fine">
              {joinTo === "/spaces" ? "Click to open" : joinTo === "/profile" ? "Finish setup" : "Click to join"}
            </span>
            <span className="live-invite-coarse">
              {joinTo === "/spaces" ? "Tap to open" : joinTo === "/profile" ? "Finish setup" : "Tap to join"}
            </span>
          </span>
        </Link>
      </div>
      <p className="live-caption">Simulated conversation</p>
      {fxVisible && (
        <>
          <div className="live-loader" data-live-control aria-hidden={phase === "revealed"}>
            <div className="live-loader-caper" data-live-control>
              <span className="live-loader-ring" aria-hidden="true" />
              <span className="live-loader-ring live-loader-ring-outer" aria-hidden="true" />
              <SquishyCaper
                size={168}
                reportClient="web"
                trackWindowPointer
                handleRef={squishyRef}
                onInteraction={handleInteraction}
                className="live-loader-squishy"
              />
            </div>
          </div>
          <canvas className="live-fx" ref={fxCanvasRef} aria-hidden="true" />
        </>
      )}
    </div>
  );
}
