/**
 * Geometry and motion for the homepage's 3D window.
 *
 * The illustration always uses a desktop-sized layout box. A transform shrinks
 * and tilts it into the stage, beside the hero copy on wide screens and below
 * the tagline on narrower screens. The controller writes CSS custom properties;
 * React never re-renders for motion.
 */

export type LiveMode = "expand" | "sheet";

interface MotionOptions {
  /** Element the expanded window fills on wide screens (the hero). */
  bounds: () => HTMLElement | null;
  activate: () => void;
  deactivate: () => void;
  interacted: () => void;
}

const LIMIT = 16;
const HOVER = 2.4;
const IDLE = { x: 0.9, y: 1.4, z: 0.5, lift: 7 };
/** Opening and closing run for a fixed time and ease to a stop. */
const OPEN_MS = 650;
const easeOut = (t: number) => 1 - (1 - t) ** 4;

/**
 * Measures the stage, sizes the scene and puts it in its resting pose. It has
 * no outside references, so the homepage also inlines it (liveRestScript) to
 * paint the window from the server's HTML before the app hydrates.
 */
export function layoutLiveScene(stage: HTMLElement, scene: HTMLElement) {
  const stageBox = stage.getBoundingClientRect();
  if (!stageBox.width || !stageBox.height) return null;
  const viewportWidth = document.documentElement.clientWidth;
  // innerWidth matches CSS media queries, which include the scrollbar.
  const mode: LiveMode = window.innerWidth >= 1024 ? "expand" : "sheet";
  let geometry: { width: number; height: number; left: number; top: number; scale: number; dx: number; dy: number };
  if (mode === "expand") {
    const bounds = stage.closest("[data-live-bounds]")?.getBoundingClientRect() ?? stageBox;
    const width = Math.round(Math.min(bounds.width, 1240));
    const height = Math.round(Math.max(560, Math.min(bounds.height - 24, 780)));
    const left = bounds.left - stageBox.left + (bounds.width - width) / 2;
    const top = bounds.top - stageBox.top + (bounds.height - height) / 2;
    geometry = {
      width,
      height,
      left,
      top,
      scale: Math.min((stageBox.width * 0.92) / width, (stageBox.height * 0.9) / height),
      dx: stageBox.width / 2 - (left + width / 2),
      dy: stageBox.height / 2 - (top + height / 2),
    };
  } else {
    // Show the desktop illustration on phones too. Scale the complete window
    // into the stage instead of squeezing its sidebar and chat to phone width.
    const width = Math.max(960, viewportWidth);
    const height = Math.round((width * stageBox.height) / stageBox.width);
    geometry = {
      width,
      height,
      left: (stageBox.width - width) / 2,
      top: (stageBox.height - height) / 2,
      scale: Math.min((stageBox.width * 0.93) / width, (stageBox.height * 0.93) / height),
      dx: 0,
      dy: 0,
    };
  }
  // The window intentionally turns toward the hero copy; compensate for the
  // resulting projected bounds below so the visible card remains centered.
  const rest = mode === "expand" ? { x: 6.6, y: 16.8, z: -0.96 } : { x: 4, y: 14, z: -0.4 };
  scene.dataset.mode = mode;
  scene.dataset.size = geometry.width >= 700 ? "wide" : "narrow";
  scene.style.setProperty("--scene-width", `${geometry.width}px`);
  scene.style.setProperty("--scene-height", `${geometry.height}px`);
  scene.style.setProperty("--scene-left", `${geometry.left}px`);
  scene.style.setProperty("--scene-top", `${geometry.top}px`);
  // Lets resting-state labels stay a readable size on the shrunken window.
  scene.style.setProperty("--counter-scale", (1 / geometry.scale).toFixed(4));
  scene.style.setProperty("--depth", "1");
  const applyRestTransform = () => {
    scene.style.transform =
      `translate3d(${geometry.dx.toFixed(2)}px, ${geometry.dy.toFixed(2)}px, 0) ` +
      `scale3d(${geometry.scale.toFixed(4)}, ${geometry.scale.toFixed(4)}, ${geometry.scale.toFixed(4)}) ` +
      `rotateX(${rest.x.toFixed(3)}deg) rotateY(${rest.y.toFixed(3)}deg) rotateZ(${rest.z.toFixed(3)}deg)`;
  };
  applyRestTransform();
  // The homepage's arrival animation temporarily translates and scales the whole
  // scene. Exclude those transient properties from the resting measurement
  // during React hydration or resize, then restore them before paint.
  const inlineTranslate = scene.style.getPropertyValue("translate");
  const inlineTranslatePriority = scene.style.getPropertyPriority("translate");
  const inlineScale = scene.style.getPropertyValue("scale");
  const inlineScalePriority = scene.style.getPropertyPriority("scale");
  scene.style.setProperty("translate", "none", "important");
  scene.style.setProperty("scale", "none", "important");
  let projected: DOMRect;
  try {
    projected = scene.getBoundingClientRect();
  } finally {
    if (inlineTranslate) scene.style.setProperty("translate", inlineTranslate, inlineTranslatePriority);
    else scene.style.removeProperty("translate");
    if (inlineScale) scene.style.setProperty("scale", inlineScale, inlineScalePriority);
    else scene.style.removeProperty("scale");
  }
  geometry.dx += stageBox.left + stageBox.width / 2 - (projected.left + projected.width / 2);
  geometry.dy += stageBox.top + stageBox.height / 2 - (projected.top + projected.height / 2);
  applyRestTransform();
  return { mode, geometry, rest };
}

/**
 * Inline script for the server's HTML: lays out and shows the resting window
 * at first paint instead of leaving its space empty until hydration.
 */
export const liveRestScript = `try{const s=document.querySelector(".live-stage"),c=s&&s.querySelector(".live-scene");if(c&&(${layoutLiveScene.toString()})(s,c))s.dataset.ready=""}catch{}`;

const clamp = (value: number, limit = LIMIT) => Math.max(-limit, Math.min(limit, value));

export function attachLiveMotion(stage: HTMLElement, scene: HTMLElement, options: MotionOptions) {
  const motion = window.matchMedia("(prefers-reduced-motion: reduce)");
  let frame = 0;
  let visible = true;
  let previous = 0;
  const start = performance.now();
  let mode: LiveMode = "expand";
  let active = false;
  /** 0 at rest, 1 fully open. */
  let open = 0;
  let tween = { from: 0, to: 0, start: 0 };
  let geometry = { width: 0, height: 0, left: 0, top: 0, scale: 1, dx: 0, dy: 0 };
  let rest = { x: 0, y: 0, z: 0 };
  const tilt = { x: 0, y: 0 };
  const target = { x: 0, y: 0 };
  const hover = { x: 0, y: 0, tx: 0, ty: 0 };
  let press: { id: number; x: number; y: number; tiltX: number; tiltY: number; dragging: boolean } | null = null;

  const layout = () => {
    const pose = layoutLiveScene(stage, scene);
    if (!pose) return;
    ({ mode, geometry, rest } = pose);
    apply(performance.now());
  };

  const apply = (time: number) => {
    const reduced = motion.matches;
    const step = Math.min(time - previous, 64);
    previous = time;
    const blend = reduced ? 1 : 1 - Math.exp(-step / 90);
    tilt.x += (target.x - tilt.x) * blend;
    tilt.y += (target.y - tilt.y) * blend;
    hover.x += (hover.tx - hover.x) * blend * 0.6;
    hover.y += (hover.ty - hover.y) * blend * 0.6;
    const goal = active && mode === "expand" ? 1 : 0;
    // Opening and closing are timed eases that come to rest exactly on the
    // goal, so the window is still and centered before it becomes flat layout.
    if (goal !== tween.to) tween = { from: open, to: goal, start: time };
    const progress = reduced ? 1 : Math.min(1, Math.max(0, (time - tween.start) / OPEN_MS));
    open = progress === 1 ? goal : tween.from + (goal - tween.from) * easeOut(progress);
    const closed = 1 - open;
    const elapsed = reduced ? 0 : time - start;
    const idle = reduced ? 0 : closed;
    // Keep drag, hover and idle motion as restrained as the smaller-screen pose.
    const motionScale = mode === "sheet" ? 0.5 : 1;
    const x =
      (rest.x + (tilt.x + hover.x) * motionScale) * closed + Math.sin(elapsed * 0.00027) * IDLE.x * idle * motionScale;
    const y =
      (rest.y + (tilt.y + hover.y) * motionScale) * closed + Math.sin(elapsed * 0.00035) * IDLE.y * idle * motionScale;
    const z = rest.z * closed + Math.sin(elapsed * 0.00022) * IDLE.z * idle * motionScale;
    const lift = Math.sin(elapsed * 0.0007) * IDLE.lift * idle * motionScale;
    const scale = geometry.scale + (1 - geometry.scale) * open;
    scene.style.setProperty("--depth", closed.toFixed(4));
    if (open === 1 || (active && mode === "sheet")) {
      // Fully open: plain layout, so text is crisp and the app behaves normally.
      scene.style.transform = "none";
      scene.dataset.settled = "";
    } else {
      delete scene.dataset.settled;
      scene.style.transform =
        `translate3d(${(geometry.dx * closed).toFixed(2)}px, ${(geometry.dy * closed + lift).toFixed(2)}px, 0) ` +
        `scale3d(${scale.toFixed(4)}, ${scale.toFixed(4)}, ${scale.toFixed(4)}) ` +
        `rotateX(${x.toFixed(3)}deg) rotateY(${y.toFixed(3)}deg) rotateZ(${z.toFixed(3)}deg)`;
    }
  };

  const settled = () =>
    Math.abs(target.x - tilt.x) < 0.01 &&
    Math.abs(target.y - tilt.y) < 0.01 &&
    Math.abs(hover.tx - hover.x) < 0.01 &&
    Math.abs(hover.ty - hover.y) < 0.01 &&
    open === (active && mode === "expand" ? 1 : 0);
  const loop = (time: number) => {
    apply(time);
    frame = 0;
    if (!visible || document.hidden) return;
    // The idle float needs frames only at rest; an open window stops animating.
    if ((!motion.matches && !active) || !settled()) frame = requestAnimationFrame(loop);
  };
  const wake = () => {
    if (frame || document.hidden || (!visible && !active)) return;
    previous = performance.now();
    frame = requestAnimationFrame(loop);
  };

  // Presses on the demo's working controls (a spoiler, Jump to latest) stay clicks, not tilts.
  const interactive = (target: EventTarget | null) =>
    (target as Element | null)?.closest?.("[data-live-control], button, [role='button']");
  const pointerDown = (event: PointerEvent) => {
    if (active || press || !event.isPrimary || (event.pointerType === "mouse" && event.button !== 0)) return;
    if (stage.dataset.demoState && stage.dataset.demoState !== "revealed") return;
    if (interactive(event.target)) return;
    options.interacted();
    press = { id: event.pointerId, x: event.clientX, y: event.clientY, tiltX: tilt.x, tiltY: tilt.y, dragging: false };
    try {
      stage.setPointerCapture(event.pointerId);
    } catch {
      /* Synthetic pointers cannot be captured. */
    }
  };
  const pointerMove = (event: PointerEvent) => {
    if (active) return;
    const { left, top, width, height } = stage.getBoundingClientRect();
    if (press?.id === event.pointerId) {
      const dx = event.clientX - press.x;
      const dy = event.clientY - press.y;
      if (!press.dragging && Math.hypot(dx, dy) > 6) {
        press.dragging = true;
        stage.dataset.dragging = "";
      }
      if (!press.dragging) return;
      target.y = clamp(press.tiltY + (dx / width) * 70);
      target.x = clamp(press.tiltX - (dy / height) * 50);
      wake();
    } else if (event.pointerType === "mouse" && !motion.matches) {
      hover.ty = ((event.clientX - left) / width - 0.5) * 2 * HOVER;
      hover.tx = -((event.clientY - top) / height - 0.5) * 2 * HOVER;
      wake();
    }
  };
  const release = (event?: PointerEvent) => {
    if (!press || (event && press.id !== event.pointerId)) return;
    const clicked = event?.type === "pointerup" && !press.dragging;
    if (stage.hasPointerCapture(press.id)) stage.releasePointerCapture(press.id);
    press = null;
    delete stage.dataset.dragging;
    target.x = target.y = 0;
    wake();
    if (clicked) options.activate();
  };
  const pointerLeave = () => {
    hover.tx = hover.ty = 0;
    wake();
  };
  const cancel = () => release();
  const keyDown = (event: KeyboardEvent) => {
    if (active || !(event.target as Element | null)?.matches?.("[data-live-activator]")) return;
    const step = 3;
    if (event.key === "ArrowUp") target.x = clamp(target.x + step);
    else if (event.key === "ArrowDown") target.x = clamp(target.x - step);
    else if (event.key === "ArrowLeft") target.y = clamp(target.y - step);
    else if (event.key === "ArrowRight") target.y = clamp(target.y + step);
    else return;
    event.preventDefault();
    options.interacted();
    wake();
  };
  // Close on Escape unless an in-app menu or dialog handles it first, or on a
  // press outside the expanded window.
  const documentKey = (event: KeyboardEvent) => {
    if (!active || event.key !== "Escape" || event.defaultPrevented) return;
    const from = event.target as Element | null;
    if (
      from?.closest?.("dialog, details[open], [popover]") ||
      scene.querySelector('details[open], dialog[open], [role="dialog"]')
    )
      return;
    options.deactivate();
  };
  const documentPress = (event: PointerEvent) => {
    if (!active || mode !== "expand" || scene.contains(event.target as Node)) return;
    options.deactivate();
  };

  stage.addEventListener("pointerdown", pointerDown);
  stage.addEventListener("pointermove", pointerMove);
  stage.addEventListener("pointerup", release);
  stage.addEventListener("pointercancel", release);
  stage.addEventListener("lostpointercapture", release);
  stage.addEventListener("pointerleave", pointerLeave);
  stage.addEventListener("keydown", keyDown);
  document.addEventListener("keydown", documentKey);
  document.addEventListener("pointerdown", documentPress);
  window.addEventListener("blur", cancel);
  window.addEventListener("resize", layout);
  const observer = new ResizeObserver(layout);
  observer.observe(stage);
  const boundsElement = options.bounds();
  if (boundsElement) observer.observe(boundsElement);
  const visibility = new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting;
    wake();
  });
  visibility.observe(stage);
  motion.addEventListener("change", wake);
  document.addEventListener("visibilitychange", wake);
  layout();
  wake();

  return {
    get mode() {
      return mode;
    },
    setActive(next: boolean) {
      if (active === next) return;
      active = next;
      hover.tx = hover.ty = 0;
      target.x = target.y = 0;
      layout();
      wake();
    },
    detach() {
      cancelAnimationFrame(frame);
      observer.disconnect();
      visibility.disconnect();
      motion.removeEventListener("change", wake);
      document.removeEventListener("visibilitychange", wake);
      stage.removeEventListener("pointerdown", pointerDown);
      stage.removeEventListener("pointermove", pointerMove);
      stage.removeEventListener("pointerup", release);
      stage.removeEventListener("pointercancel", release);
      stage.removeEventListener("lostpointercapture", release);
      stage.removeEventListener("pointerleave", pointerLeave);
      stage.removeEventListener("keydown", keyDown);
      document.removeEventListener("keydown", documentKey);
      document.removeEventListener("pointerdown", documentPress);
      window.removeEventListener("blur", cancel);
      window.removeEventListener("resize", layout);
    },
  };
}
