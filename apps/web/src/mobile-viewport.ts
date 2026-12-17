/**
 * Tracks the visual viewport when an overlay soft keyboard shrinks the visible
 * area without resizing the layout viewport. iOS Safari and WKWebView browsers
 * (Brave, Chrome on iOS) ignore `interactive-widget=resizes-content`, leaving
 * `100dvh` at full screen height behind the keyboard while `visualViewport`
 * reflects the actual visible area above it.
 *
 * Publishes `--visual-viewport-height`, `--visual-viewport-top`, and
 * `data-keyboard-open="true"` on `document.documentElement` while an unzoomed
 * visual viewport is shrunk below `window.innerHeight`. Leaves user pinch-zoom
 * untouched (`scale > 1.02`) and clears everything when the keyboard closes.
 */

const KEYBOARD_MIN_SHRINK_PX = 80;
const MAX_UNZOOMED_SCALE = 1.02;

export interface VisualViewportMetrics {
  layoutHeight: number;
  visualHeight: number;
  offsetTop: number;
  scale: number;
}

export interface MobileViewportState {
  keyboardOpen: boolean;
  height?: number;
  top?: number;
}

export function computeMobileViewportState(metrics: VisualViewportMetrics): MobileViewportState {
  const { layoutHeight, visualHeight, offsetTop, scale } = metrics;
  if (
    !Number.isFinite(layoutHeight) ||
    !Number.isFinite(visualHeight) ||
    layoutHeight <= 0 ||
    visualHeight <= 0 ||
    scale > MAX_UNZOOMED_SCALE
  ) {
    return { keyboardOpen: false };
  }
  const shrink = layoutHeight - visualHeight;
  if (shrink <= KEYBOARD_MIN_SHRINK_PX) {
    return { keyboardOpen: false };
  }
  const maxTop = Math.max(0, shrink);
  const safeTop = Number.isFinite(offsetTop) ? offsetTop : 0;
  return {
    keyboardOpen: true,
    height: Math.round(visualHeight),
    top: Math.round(Math.max(0, Math.min(safeTop, maxTop))),
  };
}

export function observeMobileViewport(): () => void {
  if (typeof window === "undefined" || typeof document === "undefined" || !window.visualViewport) {
    return () => {};
  }
  const viewport = window.visualViewport;
  const root = document.documentElement;
  let lastOpen = false;
  let lastHeight: number | undefined;
  let lastTop: number | undefined;

  const clear = () => {
    if (!lastOpen && lastHeight === undefined && lastTop === undefined) return;
    lastOpen = false;
    lastHeight = undefined;
    lastTop = undefined;
    delete root.dataset.keyboardOpen;
    root.style.removeProperty("--visual-viewport-height");
    root.style.removeProperty("--visual-viewport-top");
  };

  const sync = () => {
    const next = computeMobileViewportState({
      layoutHeight: window.innerHeight,
      visualHeight: viewport.height,
      offsetTop: viewport.offsetTop,
      scale: viewport.scale ?? 1,
    });
    if (!next.keyboardOpen) {
      clear();
      return;
    }
    if (!lastOpen) {
      root.dataset.keyboardOpen = "true";
      lastOpen = true;
    }
    if (next.height !== lastHeight) {
      root.style.setProperty("--visual-viewport-height", `${next.height}px`);
      lastHeight = next.height;
    }
    if (next.top !== lastTop) {
      root.style.setProperty("--visual-viewport-top", `${next.top}px`);
      lastTop = next.top;
    }
  };

  sync();
  viewport.addEventListener("resize", sync);
  viewport.addEventListener("scroll", sync);
  window.addEventListener("resize", sync);
  return () => {
    viewport.removeEventListener("resize", sync);
    viewport.removeEventListener("scroll", sync);
    window.removeEventListener("resize", sync);
    clear();
  };
}
