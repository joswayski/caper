// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { computeMobileViewportState, observeMobileViewport } from "./mobile-viewport.ts";

describe("computeMobileViewportState", () => {
  it("treats an unshrunk visual viewport as keyboard closed", () => {
    expect(
      computeMobileViewportState({
        layoutHeight: 844,
        visualHeight: 844,
        offsetTop: 0,
        scale: 1,
      }),
    ).toEqual({ keyboardOpen: false });
  });

  it("ignores minor browser toolbar drift within the 80px threshold", () => {
    expect(
      computeMobileViewportState({
        layoutHeight: 844,
        visualHeight: 770,
        offsetTop: 0,
        scale: 1,
      }),
    ).toEqual({ keyboardOpen: false });
  });

  it("tracks an overlay soft keyboard with and without visual viewport offset", () => {
    expect(
      computeMobileViewportState({
        layoutHeight: 844,
        visualHeight: 468.4,
        offsetTop: 260.2,
        scale: 1,
      }),
    ).toEqual({ keyboardOpen: true, height: 468, top: 260 });

    expect(
      computeMobileViewportState({
        layoutHeight: 844,
        visualHeight: 468,
        offsetTop: 0,
        scale: 1,
      }),
    ).toEqual({ keyboardOpen: true, height: 468, top: 0 });
  });

  it("clamps overscrolled visual viewport offsets inside the layout viewport", () => {
    expect(
      computeMobileViewportState({
        layoutHeight: 844,
        visualHeight: 468,
        offsetTop: -30,
        scale: 1,
      }),
    ).toEqual({ keyboardOpen: true, height: 468, top: 0 });

    expect(
      computeMobileViewportState({
        layoutHeight: 844,
        visualHeight: 468,
        offsetTop: 500,
        scale: 1,
      }),
    ).toEqual({ keyboardOpen: true, height: 468, top: 376 });
  });

  it("never shrinks layout when the user pinch-zoomed in", () => {
    expect(
      computeMobileViewportState({
        layoutHeight: 844,
        visualHeight: 422,
        offsetTop: 120,
        scale: 2,
      }),
    ).toEqual({ keyboardOpen: false });
  });
});

describe("observeMobileViewport", () => {
  const originalVisualViewport = Object.getOwnPropertyDescriptor(window, "visualViewport");
  const originalInnerHeight = Object.getOwnPropertyDescriptor(window, "innerHeight");

  afterEach(() => {
    if (originalVisualViewport) Object.defineProperty(window, "visualViewport", originalVisualViewport);
    else delete (window as unknown as { visualViewport?: unknown }).visualViewport;
    if (originalInnerHeight) Object.defineProperty(window, "innerHeight", originalInnerHeight);
    delete document.documentElement.dataset.keyboardOpen;
    document.documentElement.style.removeProperty("--visual-viewport-height");
    document.documentElement.style.removeProperty("--visual-viewport-top");
  });

  it("publishes and clears root CSS variables as the iOS keyboard opens, scrolls, and closes", () => {
    const state = { height: 844, offsetTop: 0, scale: 1 };
    const viewport = new EventTarget();
    Object.defineProperties(viewport, {
      height: { configurable: true, get: () => state.height },
      offsetTop: { configurable: true, get: () => state.offsetTop },
      scale: { configurable: true, get: () => state.scale },
    });
    Object.defineProperty(window, "innerHeight", { configurable: true, get: () => 844 });
    Object.defineProperty(window, "visualViewport", { configurable: true, value: viewport });

    const stop = observeMobileViewport();
    expect(document.documentElement.dataset.keyboardOpen).toBeUndefined();

    state.height = 472;
    state.offsetTop = 240;
    viewport.dispatchEvent(new Event("resize"));
    expect(document.documentElement.dataset.keyboardOpen).toBe("true");
    expect(document.documentElement.style.getPropertyValue("--visual-viewport-height")).toBe("472px");
    expect(document.documentElement.style.getPropertyValue("--visual-viewport-top")).toBe("240px");

    state.offsetTop = 0;
    viewport.dispatchEvent(new Event("scroll"));
    expect(document.documentElement.style.getPropertyValue("--visual-viewport-top")).toBe("0px");

    // User pinch-zooms: release the keyboard viewport lock so zoom/pan works normally.
    state.scale = 1.5;
    viewport.dispatchEvent(new Event("resize"));
    expect(document.documentElement.dataset.keyboardOpen).toBeUndefined();
    expect(document.documentElement.style.getPropertyValue("--visual-viewport-height")).toBe("");
    expect(document.documentElement.style.getPropertyValue("--visual-viewport-top")).toBe("");

    // Return to 1x with keyboard still open, then dismiss keyboard.
    state.scale = 1;
    viewport.dispatchEvent(new Event("resize"));
    expect(document.documentElement.dataset.keyboardOpen).toBe("true");

    state.height = 844;
    viewport.dispatchEvent(new Event("resize"));
    expect(document.documentElement.dataset.keyboardOpen).toBeUndefined();

    stop();
  });
});
