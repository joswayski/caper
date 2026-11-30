import { createFileRoute } from "@tanstack/react-router";
import { useEffect, useRef, useState } from "react";
import SquishyCaper, { type SquishyCaperHandle, type SquishyTelemetry } from "../components/SquishyCaper";
import Wordmark from "../components/Wordmark";
import SpacesLoading from "../spaces/SpacesLoading";
import "./loader-preview.css";

export const Route = createFileRoute("/loader-preview")({
  ssr: false,
  component: LoaderPreviewPage,
});

type ScenarioId = "infinite" | "instant" | "fast" | "normal" | "slow" | "error";
type FrameMode = "phone" | "desktop" | "web-skeleton";

const SCENARIOS: { id: ScenarioId; label: string; ms: number | null; note: string }[] = [
  { id: "infinite", label: "Playground (∞)", ms: null, note: "Poke, drag, stretch, and fling as much as you want." },
  {
    id: "instant",
    label: "Instant (80ms)",
    ms: 80,
    note: "Inside the 220ms calm window — zero bounce jump or hint flash.",
  },
  { id: "fast", label: "Fast (280ms)", ms: 280, note: "Just barely begins ramping in before handing off to chat." },
  { id: "normal", label: "Normal (1.6s)", ms: 1600, note: "Gentle bouncy hop without hint clutter." },
  { id: "slow", label: "Slow (8s)", ms: 8000, note: "Fades in 'psst — squish me' at 2.0s and waiting quips at 2.6s." },
  {
    id: "error",
    label: "Load failed",
    ms: null,
    note: "Switches to a calm worried caper with sweatdrop so errors stay clear.",
  },
];

function LoaderPreviewPage() {
  const [scenario, setScenario] = useState<ScenarioId>("infinite");
  const [frame, setFrame] = useState<FrameMode>("phone");
  const [lightTheme, setLightTheme] = useState(false);
  const [reducedMotion, setReducedMotion] = useState(false);
  const [muted, setMuted] = useState(false);
  const [runId, setRunId] = useState(1);
  const [loaded, setLoaded] = useState(false);
  const [telemetry, setTelemetry] = useState<SquishyTelemetry>({
    elapsed: 0,
    pokes: 0,
    mood: "idle",
    squish: 0,
    pullMag: 0,
    spinDeg: 0,
    particles: 0,
  });

  const handleRef = useRef<SquishyCaperHandle | null>(null);
  const activeScenario = SCENARIOS.find((s) => s.id === scenario) ?? SCENARIOS[0]!;

  useEffect(() => {
    setLoaded(false);
    if (activeScenario.ms === null) return;
    const timer = window.setTimeout(() => setLoaded(true), activeScenario.ms);
    return () => window.clearTimeout(timer);
  }, [activeScenario.ms, runId, scenario]);

  const replay = (nextScenario = scenario) => {
    setScenario(nextScenario);
    setLoaded(false);
    setRunId((n) => n + 1);
  };

  return (
    <main className="loader-preview-page" data-appearance={lightTheme ? "light" : "dark"}>
      <header className="loader-preview-bar">
        <div className="loader-preview-title">
          <Wordmark />
          <span className="loader-preview-badge">Loader Playground</span>
        </div>
        <div className="loader-preview-toggles">
          <button
            type="button"
            className={`loader-pill${frame === "phone" ? " is-active" : ""}`}
            onClick={() => setFrame("phone")}
          >
            Phone splash
          </button>
          <button
            type="button"
            className={`loader-pill${frame === "desktop" ? " is-active" : ""}`}
            onClick={() => setFrame("desktop")}
          >
            Desktop splash
          </button>
          <button
            type="button"
            className={`loader-pill${frame === "web-skeleton" ? " is-active" : ""}`}
            onClick={() => setFrame("web-skeleton")}
          >
            Web skeleton
          </button>
          <button
            type="button"
            className={`loader-pill${lightTheme ? " is-active" : ""}`}
            onClick={() => setLightTheme((v) => !v)}
          >
            {lightTheme ? "Paper (Light)" : "Obsidian (Dark)"}
          </button>
          <button
            type="button"
            className={`loader-pill${reducedMotion ? " is-active" : ""}`}
            onClick={() => setReducedMotion((v) => !v)}
          >
            {reducedMotion ? "Reduced motion: ON" : "Reduced motion: OFF"}
          </button>
          <button
            type="button"
            className={`loader-pill${!muted ? " is-active" : ""}`}
            onClick={() => setMuted((v) => !v)}
          >
            {muted ? "Sound: OFF" : "Sound: ON"}
          </button>
        </div>
      </header>

      <section className="loader-preview-controls">
        <div className="loader-preview-scenarios">
          {SCENARIOS.map((item) => (
            <button
              key={item.id}
              type="button"
              className={`loader-pill${scenario === item.id ? " is-active" : ""}`}
              onClick={() => replay(item.id)}
            >
              {item.label}
            </button>
          ))}
        </div>
        <p className="loader-preview-note">{activeScenario.note}</p>
        <div className="loader-preview-actions">
          <button type="button" className="loader-action-btn" onClick={() => replay()}>
            Replay load
          </button>
          <button type="button" className="loader-action-btn" onClick={() => handleRef.current?.poke()}>
            Poke
          </button>
          <button type="button" className="loader-action-btn" onClick={() => handleRef.current?.fling()}>
            Mega fling
          </button>
          <button
            type="button"
            className="loader-action-btn"
            onClick={() => {
              handleRef.current?.reset();
              setTelemetry({
                elapsed: 0,
                pokes: 0,
                mood: scenario === "error" ? "worried" : "idle",
                squish: 0,
                pullMag: 0,
                spinDeg: 0,
                particles: 0,
              });
            }}
          >
            Reset count
          </button>
        </div>
      </section>

      <section className="loader-preview-stage-area">
        <div className={`loader-frame loader-frame--${frame}`}>
          {loaded ? (
            <div className="loader-mock-ready">
              <div className="loader-mock-ready-header"># general</div>
              <div className="loader-mock-ready-body">
                <p>Workspace ready in {activeScenario.ms}ms — zero artificial delay.</p>
                <button type="button" className="loader-action-btn" onClick={() => replay()}>
                  Run {activeScenario.label} again
                </button>
              </div>
            </div>
          ) : frame === "web-skeleton" ? (
            <div key={runId} className="loader-web-embed">
              <SpacesLoading />
            </div>
          ) : (
            <div key={runId} className="loader-native-splash">
              <Wordmark />
              <SquishyCaper
                size={frame === "phone" ? 156 : 172}
                reducedMotion={reducedMotion}
                error={scenario === "error"}
                muted={muted}
                handleRef={handleRef}
                onTelemetry={setTelemetry}
              />
              <p className={`loader-splash-status${scenario === "error" ? " is-error" : ""}`}>
                {scenario === "error" ? "Could not reach Caper right now." : "Loading your spaces…"}
              </p>
            </div>
          )}
        </div>
      </section>

      <footer className="loader-preview-telemetry">
        <span>elapsed: {telemetry.elapsed.toFixed(2)}s</span>
        <span>mood: {telemetry.mood}</span>
        <span>pokes: {telemetry.pokes}</span>
        <span>squish: {telemetry.squish.toFixed(2)}</span>
        <span>pull: {telemetry.pullMag.toFixed(2)}</span>
        <span>spin: {telemetry.spinDeg.toFixed(0)}°</span>
      </footer>
    </main>
  );
}
