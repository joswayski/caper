import { useEffect, useLayoutEffect, useRef } from "react";
import { Link } from "@tanstack/react-router";
import { attachLiveMotion } from "./liveMotion";
import "./live-window.css";

/**
 * The homepage's window onto Caper: the real app (the /demo route) running
 * against an in-browser demo server with fictional people. It is a picture
 * only: its pill takes visitors to sign-in (or into Caper).
 */
export default function LiveWindow({ joinTo }: { joinTo: "/login" | "/profile" | "/spaces" }) {
  const stageRef = useRef<HTMLDivElement>(null);
  const sceneRef = useRef<HTMLDivElement>(null);
  const frameRef = useRef<HTMLIFrameElement>(null);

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
    </div>
  );
}
