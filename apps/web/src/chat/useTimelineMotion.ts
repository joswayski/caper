import { useCallback, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { ARRIVAL_MS } from "./arrivals.ts";

/** A `--motion-*` token in milliseconds. Production CSS minification serializes
 * `200ms` as `.2s`, so the unit must be read, not assumed. */
export function motionMs(style: CSSStyleDeclaration, token: string, fallback: number): number {
  const value = style.getPropertyValue(token).trim();
  const amount = parseFloat(value);
  if (!Number.isFinite(amount)) return fallback;
  return value.endsWith("ms") ? amount : value.endsWith("s") ? amount * 1000 : fallback;
}

/** Keep live-end layout corrections instant, but carry the painted rows from
 * their previous positions. This also covers short, bottom-aligned histories,
 * where scrollTop never changes. User scrolling and history loads stay instant.
 * Link preview cards that load into a row count as arrivals too. Returns
 * `carry`: call it as a change outside the list resizes it, before layout (the
 * composer's preview card), so the rows glide instead of jumping. */
export function useTimelineMotion(
  ref: RefObject<HTMLElement | null>,
  identity: string | undefined,
  live: boolean,
  mounted?: HTMLElement | null,
) {
  const carryRef = useRef<() => void>(undefined);
  const [motionKey, setMotionKey] = useState(0);
  useLayoutEffect(() => {
    const scroller = ref.current;
    if (!scroller || !live) return;
    const reduced = matchMedia("(prefers-reduced-motion: reduce)");
    if (reduced.matches) {
      const onChange = () => {
        if (!reduced.matches) setMotionKey((value) => value + 1);
      };
      reduced.addEventListener("change", onChange);
      return () => reduced.removeEventListener("change", onChange);
    }
    const tokens = getComputedStyle(scroller);
    const duration = motionMs(tokens, "--motion-base", 200);
    const easing = tokens.getPropertyValue("--ease-out").trim() || "cubic-bezier(0.16, 1, 0.3, 1)";
    let positions = new Map<string, number>();
    const seen = new Set<string>();
    const cards = new WeakSet<Element>();
    const animations = new Map<HTMLElement, Animation>();
    let until = 0;
    let watchUntil = 0;
    let pinUntil = 0;
    let scrollFrame = 0;
    let near = true;
    // Away from the live end nothing can glide, so disconnect observers and skip
    // per-row layout reads as soon as the reader scrolls clear of the bottom.
    const FAR_DISTANCE = 160;
    let far = false;
    const observed = new Set<HTMLElement>();
    const rows = () => [...scroller.querySelectorAll<HTMLElement>("[data-motion-key]")];
    const shift = (row: HTMLElement) => {
      if (!animations.has(row)) return 0;
      const transform = getComputedStyle(row).transform;
      return transform === "none" ? 0 : new DOMMatrixReadOnly(transform).m42;
    };
    const stop = () => {
      until = 0;
      watchUntil = 0;
      clearTimeout(cleanupTimer);
      cleanupTimer = undefined;
      cancelAnimationFrame(scrollFrame);
      scrollFrame = 0;
      for (const animation of animations.values()) animation.cancel();
      animations.clear();
    };
    let cleanupTimer: ReturnType<typeof setTimeout> | undefined;
    const measure = (knownRows?: HTMLElement[]) => {
      if (far) return;
      const now = performance.now();
      // Hold the live end before reading rows, so a carried resize glides from
      // where the rows were painted rather than first jumping to the end.
      if (now < pinUntil && near) scroller.scrollTop = scroller.scrollHeight;
      const current = knownRows ?? rows();
      const bounds = scroller.getBoundingClientRect();
      const scale = bounds.height / scroller.offsetHeight || 1;
      const next = new Map<string, number>();
      let delta: number | undefined;
      let carried = 0;
      let arriving = false;
      for (const row of current) {
        const key = row.dataset.motionKey!;
        const offset = shift(row);
        const top = (row.getBoundingClientRect().top - bounds.top) / scale - offset;
        next.set(key, top);
        if (!seen.has(key) && (row.dataset.motionArrive !== undefined || row.querySelector(".chat-message-arrive")))
          arriving = true;
        seen.add(key);
        // Use a retained row, never the incoming row's independent entrance.
        if (delta === undefined && positions.has(key)) {
          delta = positions.get(key)! - top;
          carried = offset;
        }
      }
      for (const card of scroller.querySelectorAll(".chat-embed[data-arrive]"))
        if (!cards.has(card)) {
          cards.add(card);
          arriving = true;
        }
      if (arriving && near && !reduced.matches) {
        until = now + duration;
        // Confirmation can remeasure a pending row after its entrance ends.
        // Keep observing it without running animation frames while at rest.
        watchUntil =
          now +
          (current.some((row) => row.dataset.motionPending !== undefined || row.querySelector(".chat-message-pending"))
            ? ARRIVAL_MS
            : duration);
      }
      if (now < watchUntil && delta !== undefined && Math.abs(delta) > 0.25) {
        const from = carried + delta;
        for (const row of current) {
          animations.get(row)?.cancel();
          animations.set(
            row,
            row.animate([{ transform: `translateY(${from}px)` }, { transform: "translateY(0)" }], { duration, easing }),
          );
        }
        until = now + duration;
      }
      positions = next;
      if (seen.size > 256) {
        for (const key of seen) {
          if (!next.has(key)) seen.delete(key);
        }
      }
      near = scroller.scrollHeight - scroller.clientHeight - scroller.scrollTop <= 80;
      clearTimeout(cleanupTimer);
      cleanupTimer = undefined;
      if (now < until && animations.size) {
        cleanupTimer = setTimeout(
          () => {
            cleanupTimer = undefined;
            for (const animation of animations.values()) animation.cancel();
            animations.clear();
          },
          Math.max(0, until - now) + 16,
        );
      } else if (now >= until) {
        for (const animation of animations.values()) animation.cancel();
        animations.clear();
      }
    };
    // Observe only DOM/layout changes: idle timelines do no per-frame work.
    const resize = new ResizeObserver(() => measure());
    resize.observe(scroller);
    const syncObserved = () => {
      const list = rows();
      const current = new Set(list);
      const added: HTMLElement[] = [];
      for (const row of observed) {
        if (!current.has(row)) {
          resize.unobserve(row);
          observed.delete(row);
        }
      }
      for (const row of list) {
        if (!observed.has(row)) {
          resize.observe(row);
          observed.add(row);
          added.push(row);
        }
      }
      return { current: list, added };
    };
    const changed = (records?: MutationRecord[]) => {
      if (far) return;
      // Hovering a row mounts quick-reaction buttons inside .chat-message-tools
      // or top-layer tooltips; those never shift row vertical positions, so skip
      // re-observing and measuring.
      if (
        records &&
        records.every((record) => {
          if (
            record.target instanceof Element &&
            record.target.closest(".chat-message-tools, .chat-reactions-menu, .caper-picture, .chat-code-pre") !== null
          )
            return true;
          const isTooltipNode = (node: Node) => node instanceof Element && node.classList.contains("top-layer-tooltip");
          return (
            (record.addedNodes.length > 0 || record.removedNodes.length > 0) &&
            Array.from(record.addedNodes).every(isTooltipNode) &&
            Array.from(record.removedNodes).every(isTooltipNode)
          );
        })
      )
        return;
      const { current, added } = syncObserved();
      // Newly observed rows trigger ResizeObserver before paint; avoid a duplicate
      // synchronous measure() while scrolling unless an arrival or carry is active.
      if (added.length && records) {
        const now = performance.now();
        const active =
          now < watchUntil ||
          now < pinUntil ||
          animations.size > 0 ||
          added.some(
            (row) =>
              !seen.has(row.dataset.motionKey!) &&
              (row.dataset.motionArrive !== undefined || !!row.querySelector(".chat-message-arrive")),
          ) ||
          Array.from(scroller.querySelectorAll(".chat-embed[data-arrive]")).some((card) => !cards.has(card));
        if (!active) return;
      }
      measure(current);
    };
    const mutations = new MutationObserver(changed);
    changed();
    carryRef.current = () => {
      if (!near || reduced.matches) return;
      const now = performance.now();
      watchUntil = Math.max(watchUntil, now + duration);
      // Only the resize this call announces, which is measured within a frame.
      pinUntil = now + 50;
    };
    mutations.observe(scroller, { childList: true, subtree: true });
    const interrupt = () => {
      if (!animations.size && !until && !watchUntil && !pinUntil) return;
      stop();
      measure();
    };
    // A click must keep its painted target; cancelling on pointerdown would
    // move that target away before pointerup. Scrollbars are hidden here.
    const inputs = ["wheel", "touchmove", "keydown"] as const;
    for (const input of inputs) scroller.addEventListener(input, interrupt, { passive: true });
    const scrolled = () => {
      const distance = scroller.scrollHeight - scroller.clientHeight - scroller.scrollTop;
      const wasFar = far;
      far = distance > FAR_DISTANCE;
      if (far && !wasFar) {
        // Coming back measures afresh, so the scroll itself never glides.
        stop();
        for (const row of observed) resize.unobserve(row);
        observed.clear();
        positions = new Map();
        near = false;
      } else if (!far) {
        const wasNear = near;
        near = distance <= 80;
        if (wasFar || (near && !wasNear)) changed();
        else if (!scrollFrame && (animations.size || until || watchUntil || pinUntil)) {
          scrollFrame = requestAnimationFrame(() => {
            scrollFrame = 0;
            measure();
          });
        }
      }
    };
    const onReducedChange = () => {
      if (reduced.matches) setMotionKey((value) => value + 1);
      else interrupt();
    };
    scroller.addEventListener("scroll", scrolled, { passive: true });
    reduced.addEventListener("change", onReducedChange);
    return () => {
      carryRef.current = undefined;
      stop();
      resize.disconnect();
      observed.clear();
      mutations.disconnect();
      for (const input of inputs) scroller.removeEventListener(input, interrupt);
      scroller.removeEventListener("scroll", scrolled);
      reduced.removeEventListener("change", onReducedChange);
    };
  }, [ref, identity, live, mounted, motionKey]);
  return useCallback(() => carryRef.current?.(), []);
}
