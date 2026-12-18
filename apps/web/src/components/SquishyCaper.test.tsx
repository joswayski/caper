// @vitest-environment happy-dom
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import SquishyCaper from "./SquishyCaper";
import {
  buildCaperBodyPath,
  createSquishyState,
  deformCaperPoint,
  FAST_LOAD_CALM_SEC,
  HINT_DELAY_SEC,
  IDLE_REST_SEC,
  idleMotionRamp,
  leaveSquishy,
  moveSquishy,
  pokeSquishy,
  pressSquishy,
  QUIP_DELAY_SEC,
  releaseSquishy,
  setSquishyOptions,
  squishyAtRest,
  squishyBlushOpacity,
  squishyDizzyRecovery,
  squishyHintOpacity,
  squishySubCaption,
  stepSquishy,
} from "./squishy-caper";
import { pitchMultiplierForPoke, playSquishySound } from "./squishy-sounds";

test("ultra-fast loads stay completely calm with no hint or quip flash", () => {
  const state = createSquishyState();
  for (let i = 0; i < 10; i++) {
    stepSquishy(state, 0.016); // 160ms total (< 220ms calm threshold)
  }
  expect(state.elapsed).toBeLessThan(FAST_LOAD_CALM_SEC);
  expect(idleMotionRamp(state.elapsed)).toBe(0);
  expect(state.hopY).toBe(0);
  expect(state.idleSquish).toBe(0);
  expect(squishyHintOpacity(state)).toBe(0);
  expect(squishySubCaption(state)).toBeNull();
});

test("idle bounce ramps smoothly after the fast-load window and hints wait for slow loads", () => {
  const state = createSquishyState();
  for (let i = 0; i < 60; i++) {
    stepSquishy(state, 0.016); // ~960ms
  }
  expect(idleMotionRamp(state.elapsed)).toBe(1);
  expect(squishyHintOpacity(state)).toBe(0);
  expect(squishySubCaption(state)).toBeNull();

  // Advance past 2.6s slow-load threshold
  for (let i = 0; i < 120; i++) {
    stepSquishy(state, 0.02); // +2.4s => ~3.36s
  }
  expect(state.elapsed).toBeGreaterThan(HINT_DELAY_SEC);
  expect(state.elapsed).toBeGreaterThan(QUIP_DELAY_SEC);
  expect(squishyHintOpacity(state)).toBeGreaterThan(0.95);
  expect(squishySubCaption(state)).not.toBeNull();

  // Poking hides the "psst — squish me" hint immediately
  pokeSquishy(state);
  expect(squishyHintOpacity(state)).toBe(0);
});

test("pulling stretches the caper malleably and releasing springs back into a goofy reaction", () => {
  const state = createSquishyState();
  pressSquishy(state, 0.2, 0.1);
  expect(state.mood).toBe("squished");

  // Pull far up-right like soft putty
  moveSquishy(state, 1.3, -0.7);
  for (let i = 0; i < 20; i++) {
    stepSquishy(state, 0.016);
  }
  expect(state.mood).toBe("stretched");
  const rightEdge = deformCaperPoint(state, 1, 0);
  const leftEdge = deformCaperPoint(state, -1, 0);
  // Pulled right edge extends farther right than rest
  expect(rightEdge.x).toBeGreaterThan(1.1);
  expect(leftEdge.x).toBeGreaterThan(-1.0);

  // Release flings into dizzy spin with celebratory particles
  const release = releaseSquishy(state);
  expect(release.flung).toBe(true);
  expect(release.power).toBeGreaterThan(0.8);
  expect(state.mood).toBe("dizzy");
  expect(state.particles.length).toBeGreaterThan(0);
  expect(state.callout?.text).toBe("wheee!");

  // Springs settle cleanly back near rest without exploding
  for (let i = 0; i < 240; i++) {
    stepSquishy(state, 0.016);
  }
  expect(Math.abs(state.pullX)).toBeLessThan(0.02);
  expect(Math.abs(state.pullY)).toBeLessThan(0.02);
  expect(Math.abs(state.spin)).toBeLessThan(0.08);
  expect(state.mood).toBe("idle");
});

test("large frame stalls clamp safely and never produce NaN or unbounded springs", () => {
  const state = createSquishyState();
  pokeSquishy(state, true);
  stepSquishy(state, 5.0);
  stepSquishy(state, Number.POSITIVE_INFINITY);
  stepSquishy(state, Number.NaN);
  expect(Number.isFinite(state.pullX)).toBe(true);
  expect(Number.isFinite(state.pullY)).toBe(true);
  expect(Number.isFinite(state.squish)).toBe(true);
  expect(Number.isFinite(state.spin)).toBe(true);
  const path = buildCaperBodyPath(state, 100, 100, 50);
  expect(path).not.toContain("NaN");
});

/** Seconds of 60 Hz frames until the caper rests, or null by `limit`. */
function secondsUntilRest(state: ReturnType<typeof createSquishyState>, limit: number): number | null {
  const start = state.elapsed;
  while (state.elapsed - start < limit) {
    if (squishyAtRest(state)) return state.elapsed - start;
    stepSquishy(state, 1 / 60);
  }
  return null;
}

test("idle play rests after quiet seconds until touched, but loaders keep playing", () => {
  const state = createSquishyState();
  const rested = secondsUntilRest(state, 20);
  expect(rested).toBeGreaterThanOrEqual(IDLE_REST_SEC);
  expect(rested).toBeLessThan(IDLE_REST_SEC + 2);

  // Hovering wakes it before any frame; it rests again only after the pointer has been gone a while.
  moveSquishy(state, 0.5, -0.2);
  expect(squishyAtRest(state)).toBe(false);
  stepSquishy(state, 1 / 60);
  leaveSquishy(state);
  expect(secondsUntilRest(state, 20)).toBeGreaterThanOrEqual(IDLE_REST_SEC);

  // So does a squish, counting from when its reaction ends.
  pokeSquishy(state);
  expect(squishyAtRest(state)).toBe(false);
  expect(secondsUntilRest(state, 30)).toBeGreaterThan(IDLE_REST_SEC);

  const loader = createSquishyState({ restsWhenIdle: false });
  expect(secondsUntilRest(loader, 30)).toBeNull();
  let lowest = 0;
  for (let i = 0; i < 60; i++) {
    stepSquishy(loader, 1 / 60);
    lowest = Math.min(lowest, loader.hopY);
  }
  expect(lowest).toBeLessThan(-0.1);
});

test("reduced motion disables bounce and wobble while still swapping faces on poke", () => {
  const state = createSquishyState({ reducedMotion: true });
  for (let i = 0; i < 60; i++) {
    stepSquishy(state, 0.016);
  }
  expect(state.hopY).toBe(0);
  expect(state.idleSquish).toBe(0);

  pokeSquishy(state, true);
  expect(state.pokes).toBe(1);
  expect(state.mood).toBe("happy");
  expect(state.pullX).toBe(0);
  expect(state.spin).toBe(0);
  expect(state.particles.length).toBe(0);
});

test("error state switches to a calm worried face and hides waiting quips", () => {
  const state = createSquishyState();
  setSquishyOptions(state, { error: true });
  for (let i = 0; i < 180; i++) {
    stepSquishy(state, 0.02);
  }
  expect(state.mood).toBe("worried");
  expect(state.hopY).toBe(0);
  expect(squishyHintOpacity(state)).toBe(0);
  expect(squishySubCaption(state)).toBeNull();
});

test("SquishyCaper SSR markup is accessible and contains no button elements", () => {
  const markup = renderToStaticMarkup(<SquishyCaper size={156} />);
  expect(markup).toContain('role="img"');
  expect(markup).toContain("squishy-caper-body");
  expect(markup).not.toContain("<button");
});

test("subtle interaction sound helpers vary pitch gently and fail safely without AudioContext", () => {
  const pitches = [0, 1, 2, 3, 4].map((i) => pitchMultiplierForPoke(i));
  expect(new Set(pitches).size).toBe(5);
  expect(pitchMultiplierForPoke(-1)).toBeGreaterThan(0.8);
  expect(() => playSquishySound("squish", 0, false)).not.toThrow();
  expect(() => playSquishySound("dizzy", 7, true)).not.toThrow();
});

test("StatsPage renders aggregate Caper squishes and dizzy flings and tolerates legacy payloads", async () => {
  const { default: StatsPage } = await import("../pages/Stats");
  const base = {
    accounts: 12,
    spaces: 4,
    channels: 9,
    messages: 345,
    reactions: 67,
    voiceMessages: 8,
    attachments: 19,
    voiceMinutes: 42,
    voiceCalls: 3,
    topReactions: [],
    updatedAt: "2026-11-30T00:00:00Z",
  };
  const withSquishes = renderToStaticMarkup(
    <StatsPage
      initial={{
        ...base,
        caperSquishes: 1234,
        caperFlings: 56,
        caperMoods: [
          { mood: "love", count: 42 },
          { mood: "starry", count: 19 },
        ],
      }}
    />,
  );
  expect(withSquishes).toContain("Caper squishes");
  expect(withSquishes).toContain("1,234");
  expect(withSquishes).not.toContain("dizzy fling");
  expect(withSquishes).not.toContain("Caper moods");
  expect(withSquishes).not.toContain("lovestruck blushes");

  const legacy = renderToStaticMarkup(<StatsPage initial={base} />);
  expect(legacy).not.toContain("Caper squishes");
  expect(legacy).not.toContain("lovestruck blushes");
});

test("empty-state SquishyCaper omits loading captions and reports squishes to /api/squishes on poke", async () => {
  const emptyMarkup = renderToStaticMarkup(<SquishyCaper size={148} showCaption={false} reportClient="web" />);
  expect(emptyMarkup).toContain("squishy-caper-body");
  expect(emptyMarkup).not.toContain("squishy-caper-meta");
  expect(emptyMarkup).not.toContain("psst — squish me");

  const { act } = await import("react");
  const { createRoot } = await import("react-dom/client");
  const { vi } = await import("vitest");
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const fetchSpy = vi.spyOn(globalThis, "fetch").mockResolvedValue(new Response(null, { status: 204 }));
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  try {
    await act(async () => {
      root.render(<SquishyCaper size={144} showCaption={false} reportClient="web" muted />);
    });
    const stage = container.querySelector<HTMLDivElement>(".squishy-caper-stage");
    expect(stage).not.toBeNull();
    await act(async () => {
      stage!.dispatchEvent(new KeyboardEvent("keydown", { key: " ", bubbles: true }));
      stage!.dispatchEvent(new KeyboardEvent("keydown", { key: " ", shiftKey: true, bubbles: true }));
    });
    await act(async () => {
      root.unmount();
    });
    const squishCalls = fetchSpy.mock.calls.filter(([url]) => url === "/api/squishes");
    expect(squishCalls).toHaveLength(1);
    const [, init] = squishCalls[0];
    expect(init?.method).toBe("POST");
    expect(init?.credentials).toBe("include");
    expect(JSON.parse(String(init?.body))).toEqual({
      squishes: 2,
      flings: 1,
      client: "web",
      moods: { happy: 1, dizzy: 1 },
    });
  } finally {
    container.remove();
    fetchSpy.mockRestore();
  }
});

test("a pointer squish counts when it is let go, not when it is pressed", async () => {
  const { act } = await import("react");
  const { createRoot } = await import("react-dom/client");
  const { vi } = await import("vitest");
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const fetchSpy = vi.spyOn(globalThis, "fetch").mockResolvedValue(new Response(null, { status: 204 }));
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  const squishCalls = () => fetchSpy.mock.calls.filter(([url]) => url === "/api/squishes");
  try {
    await act(async () => {
      root.render(<SquishyCaper size={144} showCaption={false} reportClient="web" muted />);
    });
    const stage = container.querySelector<HTMLDivElement>(".squishy-caper-stage")!;
    const down = (pointerId: number) =>
      stage.dispatchEvent(
        new PointerEvent("pointerdown", { bubbles: true, button: 0, buttons: 1, pointerId, pointerType: "mouse" }),
      );
    const up = (pointerId: number) =>
      window.dispatchEvent(new PointerEvent("pointerup", { bubbles: true, pointerId, pointerType: "mouse" }));

    // Two full press-and-release squishes, then one still held.
    await act(async () => {
      down(1);
      up(1);
      down(2);
      up(2);
      down(3);
    });
    await act(async () => {
      root.unmount();
    });
    expect(squishCalls()).toHaveLength(1);
    expect(JSON.parse(String(squishCalls()[0][1]?.body)).squishes).toBe(2);
  } finally {
    container.remove();
    fetchSpy.mockRestore();
  }
});

test("idle Caper sneaks a left-right look around, blushes softly, and spawns gentle ambient sparkles", async () => {
  const { sneakyPeekGaze, squishyBlushOpacity } = await import("./squishy-caper");
  expect(sneakyPeekGaze(0.1).lookX).toBe(0);
  expect(sneakyPeekGaze(0.55).lookX).toBeLessThan(-0.9); // peek left
  expect(sneakyPeekGaze(1.1).lookX).toBeGreaterThan(0.9); // peek right
  expect(sneakyPeekGaze(1.65).lookX).toBeLessThan(-0.7); // quick re-check left
  expect(sneakyPeekGaze(2.0).lookX).toBe(0); // coast is clear

  const state = createSquishyState();
  for (let i = 0; i < 90; i++) {
    stepSquishy(state, 0.016); // ~1.44s
  }
  expect(squishyBlushOpacity(state)).toBeGreaterThan(0.2);
  expect(state.particles.length).toBeGreaterThan(0);
});

test("rapid clicking cycles through diverse emotions instead of spamming dizzy/whoaaa!", () => {
  const state = createSquishyState();
  const seenMoods = new Set<string>();
  const seenCallouts = new Set<string>();
  let dizzyCount = 0;

  for (let i = 0; i < 14; i++) {
    stepSquishy(state, 0.1);
    pokeSquishy(state, false);
    seenMoods.add(state.mood);
    if (state.callout?.text) seenCallouts.add(state.callout.text);
    if (state.mood === "dizzy") dizzyCount += 1;
  }

  expect(dizzyCount).toBe(1);
  expect(seenMoods.size).toBeGreaterThanOrEqual(8);
  expect(seenCallouts.size).toBeGreaterThanOrEqual(8);
});

test("medium pulls cycle new faces instead of always flinging into dizzy", () => {
  const state = createSquishyState();
  const seen = new Set<string>();
  for (let i = 0; i < 5; i++) {
    stepSquishy(state, 1); // spaced out, so no rapid-poke burst
    pressSquishy(state, 0, 0);
    // About 0.9 radii: a fling before, an ordinary finger drag on a small mobile caper.
    moveSquishy(state, 0.75, -0.5);
    for (let step = 0; step < 20; step++) stepSquishy(state, 0.016);
    expect(releaseSquishy(state).flung).toBe(false);
    seen.add(state.mood);
  }
  expect(seen.has("dizzy")).toBe(false);
  expect([...seen].sort()).toEqual(["cool", "giggle", "starry", "wink", "yay"]);
});

test("drag release recovers cleanly via window pointerup, blur, lostpointercapture, and buttons===0", async () => {
  const { act } = await import("react");
  const { createRoot } = await import("react-dom/client");
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

  const events: string[] = [];
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  try {
    await act(async () => {
      root.render(
        <SquishyCaper size={144} showCaption={false} muted onInteraction={(event) => events.push(event.type)} />,
      );
    });
    const stage = container.querySelector<HTMLDivElement>(".squishy-caper-stage")!;
    expect(stage).not.toBeNull();

    // 1. Released outside the element on window pointerup
    await act(async () => {
      stage.dispatchEvent(
        new PointerEvent("pointerdown", { bubbles: true, button: 0, buttons: 1, pointerId: 1, pointerType: "mouse" }),
      );
    });
    expect(stage.classList.contains("is-pressed")).toBe(true);
    await act(async () => {
      window.dispatchEvent(new PointerEvent("pointerup", { bubbles: true, pointerId: 1, pointerType: "mouse" }));
    });
    expect(stage.classList.contains("is-pressed")).toBe(false);

    // 2. Released when mouse button bitmask drops to 0 during pointermove (missed pointerup outside viewport)
    await act(async () => {
      stage.dispatchEvent(
        new PointerEvent("pointerdown", { bubbles: true, button: 0, buttons: 1, pointerId: 2, pointerType: "mouse" }),
      );
    });
    expect(stage.classList.contains("is-pressed")).toBe(true);
    await act(async () => {
      window.dispatchEvent(
        new PointerEvent("pointermove", { bubbles: true, buttons: 0, pointerId: 2, pointerType: "mouse" }),
      );
    });
    expect(stage.classList.contains("is-pressed")).toBe(false);

    // 3. Released on window blur
    await act(async () => {
      stage.dispatchEvent(
        new PointerEvent("pointerdown", { bubbles: true, button: 0, buttons: 1, pointerId: 3, pointerType: "mouse" }),
      );
    });
    expect(stage.classList.contains("is-pressed")).toBe(true);
    await act(async () => {
      window.dispatchEvent(new Event("blur"));
    });
    expect(stage.classList.contains("is-pressed")).toBe(false);

    // 4. Released on lostpointercapture
    await act(async () => {
      stage.dispatchEvent(
        new PointerEvent("pointerdown", { bubbles: true, button: 0, buttons: 1, pointerId: 4, pointerType: "mouse" }),
      );
    });
    expect(stage.classList.contains("is-pressed")).toBe(true);
    await act(async () => {
      stage.dispatchEvent(
        new PointerEvent("lostpointercapture", { bubbles: true, pointerId: 4, pointerType: "mouse" }),
      );
    });
    expect(stage.classList.contains("is-pressed")).toBe(false);

    expect(events.filter((e) => e === "press")).toHaveLength(4);
    expect(events.filter((e) => e === "release")).toHaveLength(4);

    await act(async () => {
      root.unmount();
    });
  } finally {
    container.remove();
  }
});

test("squish power grows with how far and how long a squish is held", () => {
  const squish = (move: [number, number] | null, holdSec: number) => {
    const state = createSquishyState();
    pressSquishy(state, 0, 0);
    if (move) moveSquishy(state, ...move);
    for (let t = 0; t < holdSec; t += 0.016) stepSquishy(state, 0.016);
    return releaseSquishy(state).power;
  };
  expect(squish(null, 0.1)).toBe(0);
  const smallPull = squish([0.3, 0], 0.1);
  const biggerPull = squish([0.6, 0], 0.1);
  expect(smallPull).toBeGreaterThan(0);
  expect(biggerPull).toBeGreaterThan(smallPull);
  expect(squish(null, 1.2)).toBeGreaterThan(0.4);
  expect(squish(null, 2.5)).toBe(1);
});

test("dizzy recovery blends smoothly back into idle instead of snapping", () => {
  const state = createSquishyState();
  pokeSquishy(state, true);
  expect(state.mood).toBe("dizzy");
  expect(squishyDizzyRecovery(state)).toBe(0);

  // Advance past the full-spin portion into early recovery
  let earlySpinStep = 0;
  let prevSpin = state.dizzySpin;
  for (let i = 0; i < 60; i++) {
    stepSquishy(state, 0.016);
    if (i === 5) earlySpinStep = (state.dizzySpin - prevSpin + 360) % 360;
    prevSpin = state.dizzySpin;
  }
  expect(state.mood).toBe("dizzy");
  expect(squishyDizzyRecovery(state)).toBe(0);

  // Step through the recovery tail and verify smooth monotonic recovery + decelerating spin
  let lastRecover = 0;
  let lateSpinStep = earlySpinStep;
  while (state.mood === "dizzy") {
    const beforeSpin = state.dizzySpin;
    stepSquishy(state, 0.016);
    if (state.mood === "dizzy") {
      const r = squishyDizzyRecovery(state);
      expect(r).toBeGreaterThanOrEqual(lastRecover);
      if (r > 0.7) {
        lateSpinStep = (state.dizzySpin - beforeSpin + 360) % 360;
      }
      lastRecover = r;
    }
  }
  expect(lastRecover).toBeGreaterThan(0.9);
  expect(lateSpinStep).toBeLessThan(earlySpinStep);
  expect(state.mood).toBe("idle");
  // Blush at idle matches the blended end of recovery without a large jump
  const idleBlush = squishyBlushOpacity(state);
  expect(idleBlush).toBeLessThan(0.45);
});

test("trackWindowPointer animates and tracks pointer even when document.hasFocus() is false", async () => {
  const { act } = await import("react");
  const { createRoot } = await import("react-dom/client");
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

  const origHasFocus = document.hasFocus;
  const origRaf = window.requestAnimationFrame;
  const scheduled: FrameRequestCallback[] = [];
  document.hasFocus = () => false;
  window.requestAnimationFrame = (cb) => {
    scheduled.push(cb);
    return scheduled.length;
  };

  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  try {
    await act(async () => {
      root.render(<SquishyCaper size={168} trackWindowPointer muted />);
    });
    expect(scheduled.length).toBeGreaterThan(0);
    await act(async () => {
      root.unmount();
    });
  } finally {
    document.hasFocus = origHasFocus;
    window.requestAnimationFrame = origRaf;
    container.remove();
  }
});
