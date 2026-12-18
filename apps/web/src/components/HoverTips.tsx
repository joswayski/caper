import { useEffect, useRef } from "react";
import { placeCaret } from "./Tooltip.tsx";
import "./tooltip.css";

// One shared tooltip for every titled control (reply, react, more, header and
// composer buttons…), so message rows don't each carry tooltip listeners. On
// first hover or keyboard focus a control's `title` moves to `data-tip`, which
// keeps the browser's slow native tooltip from doubling this one. Controls
// whose `title` is their only accessible name keep it. Timing matches Tooltip.
const SHOW_DELAY_MS = 300;
const WARM_MS = 300;
const CONTROL = "button, summary, a, [role='button'], [data-tip]";

function tipFor(element: Element | null): HTMLElement | undefined {
  const control = element?.closest<HTMLElement>(CONTROL);
  if (!control) return undefined;
  const title = control.getAttribute("title");
  if (title && (control.hasAttribute("aria-label") || control.textContent?.trim())) {
    control.dataset.tip = title;
    control.removeAttribute("title");
  }
  return control.dataset.tip ? control : undefined;
}

export default function HoverTips() {
  const tooltipRef = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    const tooltip = tooltipRef.current;
    if (!tooltip) return;
    let anchor: HTMLElement | undefined;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let targetObserver: ResizeObserver | undefined;
    let tipObserver: MutationObserver | undefined;
    let disconnectObserver: MutationObserver | undefined;
    let verifyFrame = 0;
    let hiddenAt = -Infinity;
    const open = () => tooltip.matches(":popover-open");

    const position = (target: HTMLElement) => {
      const gap = 8;
      const edge = 8;
      const bounds = target.getBoundingClientRect();
      // offsetWidth/Height ignore the entrance animation's translate and scale.
      const size = { width: tooltip.offsetWidth, height: tooltip.offsetHeight };
      const left = Math.max(
        edge,
        Math.min(bounds.left + (bounds.width - size.width) / 2, window.innerWidth - size.width - edge),
      );
      const below = bounds.top < size.height + gap + edge;
      const top = below
        ? Math.min(bounds.bottom + gap, window.innerHeight - size.height - edge)
        : bounds.top - size.height - gap;
      tooltip.style.left = `${left}px`;
      tooltip.style.top = `${Math.max(edge, top)}px`;
      placeCaret(tooltip, bounds, left, size.width, below);
    };
    const stopWatching = () => {
      targetObserver?.disconnect();
      targetObserver = undefined;
      tipObserver?.disconnect();
      tipObserver = undefined;
      disconnectObserver?.disconnect();
      disconnectObserver = undefined;
      if (verifyFrame) {
        cancelAnimationFrame(verifyFrame);
        verifyFrame = 0;
      }
    };
    const hide = () => {
      if (!anchor && timer === undefined) return;
      clearTimeout(timer);
      timer = undefined;
      stopWatching();
      anchor = undefined;
      if (open()) {
        tooltip.hidePopover();
        hiddenAt = performance.now();
      }
    };
    const show = (target: HTMLElement) => {
      anchor = target;
      tooltip.textContent = target.dataset.tip ?? "";
      if (!open()) {
        tooltip.toggleAttribute("data-instant", performance.now() - hiddenAt < WARM_MS);
        tooltip.showPopover();
      }
      position(target);
      // Leave with the control: rows re-render and toolbars hide under a moving pointer.
      stopWatching();
      if (typeof ResizeObserver !== "undefined") {
        targetObserver = new ResizeObserver((entries) => {
          if (anchor !== target) return;
          const box = entries[entries.length - 1]?.contentRect;
          if (!target.isConnected || !target.dataset.tip || (box && box.width === 0 && box.height === 0)) hide();
        });
        targetObserver.observe(target);
      }
      if (typeof MutationObserver !== "undefined") {
        tipObserver = new MutationObserver(() => {
          if (anchor !== target) return;
          if (!target.isConnected || !target.dataset.tip || target.getClientRects().length === 0) hide();
          else {
            tooltip.textContent = target.dataset.tip;
            position(target);
          }
        });
        tipObserver.observe(target, { attributes: true, attributeFilter: ["data-tip"] });
        if (document.body) {
          disconnectObserver = new MutationObserver((records) => {
            if (anchor !== target) return;
            if (!target.isConnected) {
              hide();
              return;
            }
            // Avoid forcing synchronous layout on every unrelated DOM addition
            // (typing dots, incoming messages, Virtuoso recycling). ResizeObserver
            // already catches box collapses; only check rects once per frame when
            // nodes were actually removed.
            if (!verifyFrame && records.some((record) => record.removedNodes.length > 0)) {
              verifyFrame = requestAnimationFrame(() => {
                verifyFrame = 0;
                if (anchor === target && (!target.isConnected || target.getClientRects().length === 0)) hide();
              });
            }
          });
          disconnectObserver.observe(document.body, { childList: true, subtree: true });
        }
      }
    };
    const showSoon = (target: HTMLElement) => {
      clearTimeout(timer);
      if (open() || performance.now() - hiddenAt < WARM_MS) show(target);
      else timer = setTimeout(() => show(target), SHOW_DELAY_MS);
      anchor = target;
    };

    const onPointerOver = (event: PointerEvent) => {
      if (event.pointerType === "touch") return;
      const target = tipFor(event.target as Element);
      if (target === anchor) return;
      if (target) showSoon(target);
      else if (anchor && !anchor.contains(event.target as Node)) hide();
    };
    const onPointerOut = (event: PointerEvent) => {
      if (anchor && !anchor.contains(event.relatedTarget as Node | null)) hide();
    };
    const onFocusIn = (event: FocusEvent) => {
      const element = event.target as HTMLElement;
      if (!element.matches?.(":focus-visible")) return;
      const target = tipFor(element);
      if (target) show(target);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && open()) hide();
    };
    const onVisibility = () => {
      if (document.hidden) hide();
    };
    document.addEventListener("pointerover", onPointerOver);
    document.addEventListener("pointerout", onPointerOut);
    document.addEventListener("pointerdown", hide, true);
    document.addEventListener("focusin", onFocusIn);
    document.addEventListener("focusout", hide);
    document.addEventListener("keydown", onKeyDown);
    document.addEventListener("visibilitychange", onVisibility);
    window.addEventListener("blur", hide);
    window.addEventListener("scroll", hide, { capture: true, passive: true });
    window.addEventListener("resize", hide);
    return () => {
      hide();
      document.removeEventListener("pointerover", onPointerOver);
      document.removeEventListener("pointerout", onPointerOut);
      document.removeEventListener("pointerdown", hide, true);
      document.removeEventListener("focusin", onFocusIn);
      document.removeEventListener("focusout", hide);
      document.removeEventListener("keydown", onKeyDown);
      document.removeEventListener("visibilitychange", onVisibility);
      window.removeEventListener("blur", hide);
      window.removeEventListener("scroll", hide, true);
      window.removeEventListener("resize", hide);
    };
  }, []);
  return <span ref={tooltipRef} className="top-layer-tooltip" role="tooltip" popover="manual" />;
}
