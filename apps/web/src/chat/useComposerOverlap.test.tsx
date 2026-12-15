// @vitest-environment happy-dom
import { act, useRef } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, test } from "vitest";
import { useComposerOverlap, useTimelineViewportResize } from "./useComposerOverlap.ts";

class StubResizeObserver {
  static instances: StubResizeObserver[] = [];
  callback: ResizeObserverCallback;
  target?: Element;
  constructor(callback: ResizeObserverCallback) {
    this.callback = callback;
    StubResizeObserver.instances.push(this);
  }
  observe(target: Element) {
    this.target = target;
  }
  unobserve() {}
  disconnect() {}
  trigger(blockSize?: number) {
    const entry = blockSize === undefined ? [] : [{ borderBoxSize: [{ blockSize }], target: this.target }];
    this.callback(entry as unknown as ResizeObserverEntry[], this as unknown as ResizeObserver);
  }
}

const originalResizeObserver = globalThis.ResizeObserver;

afterEach(() => {
  StubResizeObserver.instances = [];
  globalThis.ResizeObserver = originalResizeObserver;
  document.body.innerHTML = "";
});

function makeScroller(initial: { width: number; height: number; scrollHeight: number; scrollTop: number }) {
  const scroller = document.createElement("div");
  const state = { ...initial };
  Object.defineProperties(scroller, {
    clientWidth: { get: () => state.width },
    clientHeight: { get: () => state.height },
    scrollHeight: { get: () => state.scrollHeight },
    scrollTop: {
      get: () => state.scrollTop,
      set: (value: number) => {
        const max = Math.max(0, state.scrollHeight - state.height);
        state.scrollTop = Math.max(0, Math.min(max, value));
      },
    },
  });
  return { scroller, state };
}

test("useTimelineViewportResize pushes scrolled messages clear of a shrinking viewport and restores on grow", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  globalThis.ResizeObserver = StubResizeObserver as unknown as typeof ResizeObserver;

  const { scroller, state } = makeScroller({ width: 390, height: 700, scrollHeight: 2000, scrollTop: 800 });
  function Harness() {
    const allowFollow = useRef(true);
    useTimelineViewportResize(scroller, allowFollow);
    return null;
  }
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  await act(async () => root.render(<Harness />));
  const observer = StubResizeObserver.instances[0]!;

  // Soft keyboard shrinks viewport by 300px: messages push up by 300px instead of being covered.
  state.height = 400;
  await act(async () => observer.trigger());
  expect(state.scrollTop).toBe(1100);

  // Reader scrolls closer to end while keyboard is open, still >80px from maxTop (1600).
  state.scrollTop = 1480;
  await act(async () => scroller.dispatchEvent(new Event("scroll")));

  // Keyboard closes: browser pre-clamps scrollTop to new maxTop (1300) and fires scroll before ResizeObserver.
  state.height = 700;
  state.scrollTop = 1300;
  await act(async () => scroller.dispatchEvent(new Event("scroll")));
  await act(async () => observer.trigger());
  // Uses pre-clamp 1480 - 300 = 1180 rather than double-subtracting to 1000.
  expect(state.scrollTop).toBe(1180);

  // Width change (rotation) does not apply a vertical delta when scrolled up.
  state.width = 844;
  state.height = 320;
  await act(async () => observer.trigger());
  expect(state.scrollTop).toBe(1180);

  await act(async () => root.unmount());
});

test("useTimelineViewportResize keeps readers at the live end pinned when viewport shrinks", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  globalThis.ResizeObserver = StubResizeObserver as unknown as typeof ResizeObserver;

  const { scroller, state } = makeScroller({ width: 390, height: 700, scrollHeight: 2000, scrollTop: 1300 });
  function Harness() {
    const allowFollow = useRef(true);
    useTimelineViewportResize(scroller, allowFollow);
    return null;
  }
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  await act(async () => root.render(<Harness />));
  const observer = StubResizeObserver.instances[0]!;

  state.height = 400;
  await act(async () => observer.trigger());
  expect(state.scrollTop).toBe(1600);

  await act(async () => root.unmount());
});

test("useComposerOverlap shifts scrolled messages by composer height delta", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  globalThis.ResizeObserver = StubResizeObserver as unknown as typeof ResizeObserver;

  const panel = document.createElement("div");
  const composer = document.createElement("div");
  panel.append(composer);
  document.body.append(panel);
  const { scroller, state } = makeScroller({ width: 390, height: 400, scrollHeight: 2000, scrollTop: 900 });

  function Harness() {
    const follow = useRef(true);
    useComposerOverlap(composer, scroller, follow);
    return null;
  }
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  await act(async () => root.render(<Harness />));
  const observer = StubResizeObserver.instances[0]!;

  // Initial measurement does not shift scrollTop.
  await act(async () => observer.trigger(58));
  expect(panel.style.getPropertyValue("--composer-height")).toBe("58px");
  expect(state.scrollTop).toBe(900);

  // Composer grows by 40px: messages shift up by 40px.
  state.scrollHeight = 2040;
  await act(async () => observer.trigger(98));
  expect(state.scrollTop).toBe(940);

  // Composer shrinks back by 40px: messages return to 900.
  state.scrollHeight = 2000;
  await act(async () => observer.trigger(58));
  expect(state.scrollTop).toBe(900);

  await act(async () => root.unmount());
});
