import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Link } from "@tanstack/react-router";
import { X } from "lucide-react";
import { attachLiveMotion } from "./liveMotion";
import "./live-window.css";

type Motion = ReturnType<typeof attachLiveMotion>;

/**
 * The homepage's window onto Caper: the real app (the /demo route) running
 * against an in-browser demo server with fictional people. At rest it is a
 * tilted picture; opening it on wide screens makes it the usable app.
 */
export default function LiveWindow({ joinTo }: { joinTo: "/login" | "/profile" | "/spaces" }) {
  const stageRef = useRef<HTMLDivElement>(null);
  const sceneRef = useRef<HTMLDivElement>(null);
  const frameRef = useRef<HTMLIFrameElement>(null);
  const motion = useRef<Motion>(undefined);
  const [active, setActive] = useState(false);

  useLayoutEffect(() => {
    const stage = stageRef.current;
    const scene = sceneRef.current;
    if (!stage || !scene) return;
    const attached = attachLiveMotion(stage, scene, {
      bounds: () => stage.closest<HTMLElement>("[data-live-bounds]"),
      // Phones keep the window as a picture; its pill leads to sign-in.
      activate: () => setActive(attached.mode === "expand"),
      deactivate: () => setActive(false),
      interacted: () => undefined,
    });
    motion.current = attached;
    stage.dataset.ready = "";
    return () => attached.detach();
  }, []);

  useEffect(() => {
    motion.current?.setActive(active);
    const stage = stageRef.current;
    stage?.toggleAttribute("data-active", active);
    stage?.closest("[data-live-bounds]")?.toggleAttribute("data-live-open", active);
    if (active) frameRef.current?.focus();
  }, [active]);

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
    // Escape inside the frame, when nothing in the app handled it, closes the window.
    const message = (event: MessageEvent) => {
      if (event.origin === window.location.origin && event.source === frame.contentWindow) {
        if ((event.data as { type?: unknown } | null)?.type === "caper-demo-escape") setActive(false);
      }
    };
    window.addEventListener("message", message);
    return () => {
      observer.disconnect();
      window.removeEventListener("message", message);
    };
  }, []);

  return (
    <div className="live-stage" ref={stageRef} suppressHydrationWarning>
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
            tabIndex={active ? 0 : -1}
            aria-hidden={active ? undefined : true}
          />
        </div>
        <button className="live-close" type="button" data-live-control onClick={() => setActive(false)}>
          <X size={14} aria-hidden="true" />
          Close demo
        </button>
        <Link
          className="live-activator"
          data-live-activator
          data-live-control
          to={joinTo}
          preload={joinTo === "/spaces" ? "intent" : false}
          aria-label="Try the Caper demo"
          draggable={false}
          onClick={(event) => {
            if (motion.current?.mode !== "expand") return;
            event.preventDefault();
            setActive(true);
          }}
        >
          <span className="live-invite">
            <i aria-hidden="true" />
            <span className="live-invite-fine">Click to try it</span>
            <span className="live-invite-coarse">
              {joinTo === "/spaces" ? "Tap to open" : joinTo === "/profile" ? "Finish setup" : "Tap to join"}
            </span>
          </span>
        </Link>
      </div>
    </div>
  );
}
