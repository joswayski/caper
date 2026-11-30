import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Link } from "@tanstack/react-router";
import { dropPlan, dropPose } from "../chat/drop";
import { attachLiveMotion } from "./liveMotion";
import "./live-window.css";

type DemoPhase = "loading" | "popping" | "revealed";

interface Spark {
  x: number;
  y: number;
  vx: number;
  vy: number;
  radius: number;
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

const SPARK_COLORS = ["#6f9948", "#77a659", "#b9d9a3", "#4cc970", "#f4f4f6"] as const;
/** Brief floor so an instant cached iframe load still feels intentional rather than a blip. */
const MIN_INTRO_MS = 320;
/** Anticipation crouch before the Caper pops open into the live window. */
const POP_ANTICIPATION_MS = 140;
/** Ceiling so the demo reveals even if the frame message is never delivered. */
const READY_FALLBACK_MS = 4500;
/** Remove the overlay and particle canvas once the burst settles. */
const FX_CLEANUP_MS = 720;

/**
 * The homepage's window onto Caper: the real app (the /demo route) running
 * against an in-browser demo server with fictional people. While `/demo` boots
 * quietly behind it, a hopping, squishable Caper character fills the stage and
 * bursts automatically into the live 3D window once the conversation paints.
 */
export default function LiveWindow({ joinTo }: { joinTo: "/login" | "/profile" | "/spaces" }) {
  const stageRef = useRef<HTMLDivElement>(null);
  const sceneRef = useRef<HTMLDivElement>(null);
  const frameRef = useRef<HTMLIFrameElement>(null);
  const caperFaceRef = useRef<HTMLImageElement>(null);
  const caperShadowRef = useRef<HTMLSpanElement>(null);
  const fxCanvasRef = useRef<HTMLCanvasElement>(null);
  const [phase, setPhase] = useState<DemoPhase>("loading");
  const [fxVisible, setFxVisible] = useState(true);
  const phaseRef = useRef<DemoPhase>("loading");
  phaseRef.current = phase;

  const squishRef = useRef({
    pressed: false,
    sx: 1,
    sy: 1,
    vx: 0,
    vy: 0,
    tx: 1,
    ty: 1,
    y: 0,
    vyPos: 0,
    tyPos: 0,
    rot: 0,
    vRot: 0,
    tRot: 0,
  });
  const burstRef = useRef<(big: boolean) => void>(() => undefined);

  useLayoutEffect(() => {
    const stage = stageRef.current;
    const scene = sceneRef.current;
    if (!stage || !scene) return;
    const attached = attachLiveMotion(stage, scene, {
      bounds: () => stage.closest<HTMLElement>("[data-live-bounds]"),
      activate: () => undefined,
      deactivate: () => undefined,
      interacted: () => undefined,
    });
    stage.dataset.ready = "";
    return () => attached.detach();
  }, []);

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

  // Wait for /demo to paint its first messages, then automatically pop into the 3D window.
  useEffect(() => {
    const frame = frameRef.current;
    const mountedAt = performance.now();
    let triggered = false;
    let delayTimer = 0;
    let popTimer = 0;
    let cleanupTimer = 0;

    const triggerReveal = () => {
      if (triggered) return;
      triggered = true;
      window.clearTimeout(fallbackTimer);

      const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
      if (reduced) {
        phaseRef.current = "revealed";
        setPhase("revealed");
        setFxVisible(false);
        return;
      }

      const wait = Math.max(0, MIN_INTRO_MS - (performance.now() - mountedAt));
      delayTimer = window.setTimeout(() => {
        phaseRef.current = "popping";
        setPhase("popping");
        const spring = squishRef.current;
        spring.pressed = false;
        spring.tx = 1.38;
        spring.ty = 0.64;
        spring.tyPos = 12;
        spring.tRot = 0;

        popTimer = window.setTimeout(() => {
          burstRef.current(true);
          phaseRef.current = "revealed";
          setPhase("revealed");
          cleanupTimer = window.setTimeout(() => setFxVisible(false), FX_CLEANUP_MS);
        }, POP_ANTICIPATION_MS);
      }, wait);
    };

    const ping = () => {
      frame?.contentWindow?.postMessage({ type: "caper-demo-ping" }, window.location.origin);
    };

    const onMessage = (event: MessageEvent) => {
      if (event.origin !== window.location.origin) return;
      const data = event.data as { type?: unknown } | null;
      if (data?.type === "caper-demo-ready") triggerReveal();
    };

    window.addEventListener("message", onMessage);
    frame?.addEventListener("load", ping);
    ping();
    const fallbackTimer = window.setTimeout(triggerReveal, READY_FALLBACK_MS);

    return () => {
      window.removeEventListener("message", onMessage);
      frame?.removeEventListener("load", ping);
      window.clearTimeout(fallbackTimer);
      window.clearTimeout(delayTimer);
      window.clearTimeout(popTimer);
      window.clearTimeout(cleanupTimer);
    };
  }, []);

  // Drive the loading Caper with drop.ts squash-and-stretch hops plus interactive squish sparks.
  useEffect(() => {
    if (!fxVisible) return;
    const stage = stageRef.current;
    const canvas = fxCanvasRef.current;
    if (!stage || !canvas) return;
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)");
    if (reduced.matches) return;

    const ctx = canvas.getContext("2d");
    const plan = dropPlan(Math.floor(Math.random() * 2 ** 32));
    const started = performance.now();
    const sparks: Spark[] = [];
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

    burstRef.current = (big) => {
      const rect = stage.getBoundingClientRect();
      const cx = rect.width / 2;
      const cy = rect.height / 2;
      const count = big ? 26 : 9;
      for (let i = 0; i < count; i++) {
        const angle = (Math.PI * 2 * i) / count + (Math.random() - 0.5) * 0.4;
        const speed = (big ? 3.2 : 1.7) + Math.random() * (big ? 6.2 : 2.8);
        sparks.push({
          x: cx + (Math.random() - 0.5) * 16,
          y: cy + (Math.random() - 0.5) * 16,
          vx: Math.cos(angle) * speed,
          vy: Math.sin(angle) * speed - (big ? 1.4 : 0.9),
          radius: (big ? 3.2 : 2.1) + Math.random() * (big ? 4.4 : 2.2),
          color: SPARK_COLORS[i % SPARK_COLORS.length],
          alpha: 1,
          decay: (big ? 0.021 : 0.036) + Math.random() * 0.014,
        });
      }
      if (big) {
        waves.push({
          x: cx,
          y: cy,
          radius: 36,
          maxRadius: Math.min(rect.width, rect.height) * 0.44,
          alpha: 0.55,
        });
      }
    };

    const draw = (now: number) => {
      frameId = 0;
      const current = phaseRef.current;
      const spring = squishRef.current;

      // Damped harmonic spring for pointer squish and anticipation crouch.
      spring.vx = (spring.vx + (spring.tx - spring.sx) * 0.24) * 0.72;
      spring.vy = (spring.vy + (spring.ty - spring.sy) * 0.24) * 0.72;
      spring.sx += spring.vx;
      spring.sy += spring.vy;
      spring.vyPos = (spring.vyPos + (spring.tyPos - spring.y) * 0.22) * 0.74;
      spring.y += spring.vyPos;
      spring.vRot = (spring.vRot + (spring.tRot - spring.rot) * 0.2) * 0.76;
      spring.rot += spring.vRot;

      if (current !== "revealed" && caperFaceRef.current) {
        // Offset elapsed slightly so the first hop arrives right away instead of after a pause.
        const elapsed = (now - started) / 1000 + 0.55;
        const hop = current === "loading" && !spring.pressed ? dropPose(plan, elapsed, false).character : null;
        const liftY = (hop ? Math.min(0, hop.y) : 0) + spring.y;
        const scaleX = (hop ? hop.scaleX : 1) * spring.sx;
        const scaleY = (hop ? hop.scaleY : 1) * spring.sy;
        const turn = (hop ? hop.turn : 0) + spring.rot;
        caperFaceRef.current.style.transform = `translate3d(0, ${liftY.toFixed(2)}px, 0) rotate(${turn.toFixed(2)}deg) scale(${scaleX.toFixed(3)}, ${scaleY.toFixed(3)})`;
        if (caperShadowRef.current) {
          const shadowScale = Math.max(0.62, 1 - Math.max(0, -liftY) * 0.022) * scaleX;
          caperShadowRef.current.style.transform = `scale(${shadowScale.toFixed(3)}, 1)`;
        }
      }

      if (ctx) {
        const rect = stage.getBoundingClientRect();
        ctx.clearRect(0, 0, rect.width, rect.height);
        for (let i = waves.length - 1; i >= 0; i--) {
          const wave = waves[i];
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
        for (let i = sparks.length - 1; i >= 0; i--) {
          const spark = sparks[i];
          spark.x += spark.vx;
          spark.y += spark.vy;
          spark.vy += 0.15;
          spark.vx *= 0.96;
          spark.alpha -= spark.decay;
          if (spark.alpha <= 0) {
            sparks.splice(i, 1);
            continue;
          }
          ctx.globalAlpha = spark.alpha;
          ctx.fillStyle = spark.color;
          ctx.beginPath();
          ctx.arc(spark.x, spark.y, spark.radius, 0, Math.PI * 2);
          ctx.fill();
        }
        ctx.globalAlpha = 1;
      }

      if (current !== "revealed" || sparks.length > 0 || waves.length > 0) {
        frameId = requestAnimationFrame(draw);
      }
    };

    const releaseSquish = () => {
      const spring = squishRef.current;
      if (!spring.pressed) return;
      spring.pressed = false;
      spring.tx = 1;
      spring.ty = 1;
      spring.tyPos = 0;
      spring.tRot = 0;
      spring.vx -= 0.16;
      spring.vy += 0.24;
      spring.vyPos -= 5.2;
      burstRef.current(false);
    };

    window.addEventListener("pointerup", releaseSquish);
    window.addEventListener("pointercancel", releaseSquish);
    frameId = requestAnimationFrame(draw);

    return () => {
      cancelAnimationFrame(frameId);
      resizeObserver.disconnect();
      window.removeEventListener("pointerup", releaseSquish);
      window.removeEventListener("pointercancel", releaseSquish);
      burstRef.current = () => undefined;
    };
  }, [fxVisible]);

  const onCaperPress = () => {
    if (phaseRef.current !== "loading") return;
    const spring = squishRef.current;
    spring.pressed = true;
    spring.tx = 1.32;
    spring.ty = 0.7;
    spring.tyPos = 9;
    spring.tRot = (Math.random() - 0.5) * 14;
  };

  return (
    <div className="live-stage" data-demo-state={phase} ref={stageRef} suppressHydrationWarning>
      <div className="live-glow" aria-hidden="true" />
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
          draggable={false}
        >
          <span className="live-invite">
            <i aria-hidden="true" />
            <span className="live-invite-fine">
              {joinTo === "/spaces" ? "Click to open" : joinTo === "/profile" ? "Finish setup" : "Click to join"}
            </span>
            <span className="live-invite-coarse">
              {joinTo === "/spaces" ? "Tap to open" : joinTo === "/profile" ? "Finish setup" : "Tap to join"}
            </span>
          </span>
        </Link>
      </div>
      {fxVisible && (
        <>
          <div className="live-loader" data-live-control aria-hidden={phase === "revealed"}>
            <button
              type="button"
              className="live-loader-caper"
              data-live-control
              aria-label="Loading Caper demo"
              tabIndex={phase === "revealed" ? -1 : 0}
              onPointerDown={onCaperPress}
            >
              <span className="live-loader-ring" aria-hidden="true" />
              <span className="live-loader-ring live-loader-ring-outer" aria-hidden="true" />
              <span className="live-loader-shadow" ref={caperShadowRef} aria-hidden="true" />
              <img
                ref={caperFaceRef}
                className="live-loader-face"
                src="/caper-face.svg?v=4"
                alt=""
                width="112"
                height="112"
                draggable={false}
                decoding="sync"
                fetchPriority="high"
              />
            </button>
          </div>
          <canvas className="live-fx" ref={fxCanvasRef} aria-hidden="true" />
        </>
      )}
    </div>
  );
}
