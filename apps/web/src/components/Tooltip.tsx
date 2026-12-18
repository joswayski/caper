import {
  cloneElement,
  useEffect,
  useId,
  useRef,
  type FocusEvent,
  type KeyboardEvent,
  type MouseEvent,
  type ReactElement,
  type ReactNode,
} from "react";
import "./tooltip.css";

// Pointers wait briefly before a tooltip appears, so sweeping across a row of
// controls doesn't flash each label. Once one is showing (or just was), the
// next opens at once, without replaying its entrance. Only one is visible at a time.
const SHOW_DELAY_MS = 300;
const WARM_MS = 300;
let closeOpenTooltip: (() => void) | undefined;
let lastHiddenAt = -Infinity;
let lastTouchPointer = false;
let pointerTrackerAttached = false;

function ensurePointerTracker() {
  if (pointerTrackerAttached || typeof document === "undefined") return;
  pointerTrackerAttached = true;
  document.addEventListener(
    "pointerdown",
    (event) => {
      lastTouchPointer = event.pointerType === "touch";
    },
    true,
  );
  document.addEventListener("keydown", () => {
    lastTouchPointer = false;
  });
}

/** Points the caret at the anchor's centre, on the side facing it, even when the tooltip is clamped. */
export function placeCaret(tooltip: HTMLElement, anchor: DOMRect, left: number, width: number, below: boolean) {
  const inset = Math.min(12, width / 2);
  const caret = Math.max(inset, Math.min(anchor.left + anchor.width / 2 - left, width - inset));
  tooltip.style.setProperty("--tooltip-caret-x", `${caret}px`);
  tooltip.dataset.side = below ? "bottom" : "top";
}

type TriggerProps = {
  "aria-describedby"?: string;
  onClick?: (event: MouseEvent<HTMLElement>) => void;
  onBlur?: (event: FocusEvent<HTMLElement>) => void;
  onFocus?: (event: FocusEvent<HTMLElement>) => void;
  onKeyDown?: (event: KeyboardEvent<HTMLElement>) => void;
  onMouseEnter?: (event: MouseEvent<HTMLElement>) => void;
  onMouseLeave?: (event: MouseEvent<HTMLElement>) => void;
};

export default function Tooltip({
  children,
  content,
  id,
  placement = "top",
  touch = false,
}: {
  children: ReactElement<TriggerProps>;
  content?: ReactNode;
  id?: string;
  placement?: "top" | "bottom";
  touch?: boolean;
}) {
  const generatedId = useId();
  const tooltipId = id ?? `tooltip-${generatedId.replace(/:/g, "")}`;
  const tooltipRef = useRef<HTMLSpanElement>(null);
  const anchorRef = useRef<HTMLElement | null>(null);
  const focusedRef = useRef(false);
  const hoveredRef = useRef(false);
  const hideTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const showTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const followCleanup = useRef<(() => void) | undefined>(undefined);
  // Stable identity for the module-level "currently open" slot.
  const hideRef = useRef<() => void>(() => {});
  const close = useRef(() => hideRef.current()).current;

  const stopFollowing = () => {
    followCleanup.current?.();
    followCleanup.current = undefined;
  };

  const hide = () => {
    clearTimeout(hideTimer.current);
    clearTimeout(showTimer.current);
    stopFollowing();
    if (closeOpenTooltip === close) closeOpenTooltip = undefined;
    const tooltip = tooltipRef.current;
    if (tooltip?.matches(":popover-open")) {
      tooltip.hidePopover();
      lastHiddenAt = performance.now();
    }
  };
  hideRef.current = hide;
  const position = () => {
    const tooltip = tooltipRef.current;
    const anchor = anchorRef.current;
    if (!tooltip || !anchor) return;
    const gap = 8;
    const edge = 8;
    const viewport = window.visualViewport;
    const x = viewport?.offsetLeft ?? 0;
    const y = viewport?.offsetTop ?? 0;
    const width = viewport?.width ?? window.innerWidth;
    const height = viewport?.height ?? window.innerHeight;
    tooltip.style.maxWidth = `${Math.min(280, width - edge * 2)}px`;
    tooltip.style.maxHeight = `${height - edge * 2}px`;
    const anchorBounds = anchor.getBoundingClientRect();
    // offsetWidth/Height ignore the entrance animation's translate and scale.
    const tooltipBounds = { width: tooltip.offsetWidth, height: tooltip.offsetHeight };
    const left = Math.max(
      x + edge,
      Math.min(
        anchorBounds.left + (anchorBounds.width - tooltipBounds.width) / 2,
        x + width - tooltipBounds.width - edge,
      ),
    );
    const fitsAbove = anchorBounds.top - y >= tooltipBounds.height + gap + edge;
    const below = placement === "bottom" || !fitsAbove;
    const top = below
      ? Math.min(anchorBounds.bottom + gap, y + height - tooltipBounds.height - edge)
      : anchorBounds.top - tooltipBounds.height - gap;
    tooltip.style.left = `${left}px`;
    tooltip.style.top = `${Math.max(y + edge, top)}px`;
    placeCaret(tooltip, anchorBounds, left, tooltipBounds.width, below);
  };
  const show = (anchor: HTMLElement) => {
    clearTimeout(hideTimer.current);
    clearTimeout(showTimer.current);
    if (content == null) return;
    anchorRef.current = anchor;
    const tooltip = tooltipRef.current;
    if (!tooltip) return;
    if (!tooltip.matches(":popover-open")) {
      const warm = !!closeOpenTooltip || performance.now() - lastHiddenAt < WARM_MS;
      tooltip.toggleAttribute("data-instant", warm);
    }
    if (closeOpenTooltip !== close) closeOpenTooltip?.();
    closeOpenTooltip = close;
    if (!tooltip.matches(":popover-open")) tooltip.showPopover();
    position();
    // Attach global dismiss/reposition listeners and layout tracking only while open.
    stopFollowing();
    let last = "";
    let syncFrame = 0;
    const sync = () => {
      if (!tooltip.matches(":popover-open")) return stopFollowing();
      if (!anchor.isConnected) return hide();
      const bounds = anchor.getBoundingClientRect();
      const key = `${bounds.left},${bounds.top},${bounds.width},${bounds.height}`;
      if (last && key !== last) position();
      last = key;
    };
    const scheduleSync = () => {
      if (!anchor.isConnected) return hide();
      if (syncFrame) return;
      syncFrame = requestAnimationFrame(() => {
        syncFrame = 0;
        sync();
      });
    };
    const onResize = () => tooltip.matches(":popover-open") && position();
    const onScroll = () => hide();
    const onPointerDown = (event: PointerEvent) => {
      if (!anchor.contains(event.target as Node) && !tooltip.contains(event.target as Node)) hide();
    };
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape" && tooltip.matches(":popover-open")) {
        event.preventDefault();
        event.stopPropagation();
        hide();
      }
    };
    const onVisibility = () => {
      if (document.hidden) hide();
    };
    const observer = typeof ResizeObserver !== "undefined" ? new ResizeObserver(sync) : undefined;
    observer?.observe(anchor);
    if (anchor.parentElement) observer?.observe(anchor.parentElement);
    const mutationObserver =
      typeof MutationObserver !== "undefined" && document.body ? new MutationObserver(scheduleSync) : undefined;
    mutationObserver?.observe(anchor.parentElement ?? document.body, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ["hidden", "style", "class"],
    });
    window.addEventListener("resize", onResize);
    window.addEventListener("blur", hide);
    document.addEventListener("visibilitychange", onVisibility);
    window.visualViewport?.addEventListener("resize", onResize);
    window.visualViewport?.addEventListener("scroll", onScroll);
    document.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("scroll", onScroll, true);
    document.addEventListener("keydown", onKeyDown);
    followCleanup.current = () => {
      if (syncFrame) {
        cancelAnimationFrame(syncFrame);
        syncFrame = 0;
      }
      observer?.disconnect();
      mutationObserver?.disconnect();
      window.removeEventListener("resize", onResize);
      window.removeEventListener("blur", hide);
      document.removeEventListener("visibilitychange", onVisibility);
      window.visualViewport?.removeEventListener("resize", onResize);
      window.visualViewport?.removeEventListener("scroll", onScroll);
      document.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("scroll", onScroll, true);
      document.removeEventListener("keydown", onKeyDown);
    };
  };
  const showAfterDelay = (anchor: HTMLElement) => {
    clearTimeout(hideTimer.current);
    clearTimeout(showTimer.current);
    const warm = !!closeOpenTooltip || performance.now() - lastHiddenAt < WARM_MS;
    if (warm || tooltipRef.current?.matches(":popover-open")) show(anchor);
    else
      showTimer.current = setTimeout(() => {
        if (hoveredRef.current) show(anchor);
      }, SHOW_DELAY_MS);
  };

  useEffect(() => {
    ensurePointerTracker();
    return () => {
      clearTimeout(hideTimer.current);
      clearTimeout(showTimer.current);
      stopFollowing();
      if (closeOpenTooltip === close) closeOpenTooltip = undefined;
    };
  }, []);
  useEffect(() => hide, [content]);

  const trigger = cloneElement(children, {
    "aria-describedby": content == null ? children.props["aria-describedby"] : tooltipId,
    onClick: (event) => {
      children.props.onClick?.(event);
      if (!touch) {
        hide();
        return;
      }
      if (lastTouchPointer && tooltipRef.current?.matches(":popover-open")) hide();
      else show(event.currentTarget);
    },
    onMouseEnter: (event) => {
      children.props.onMouseEnter?.(event);
      if (matchMedia("(hover: none)").matches) return;
      hoveredRef.current = true;
      showAfterDelay(event.currentTarget);
    },
    onMouseLeave: (event) => {
      children.props.onMouseLeave?.(event);
      hoveredRef.current = false;
      clearTimeout(showTimer.current);
      if (!focusedRef.current)
        hideTimer.current = setTimeout(() => {
          if (!hoveredRef.current && !focusedRef.current) hide();
        }, 100);
    },
    onFocus: (event) => {
      children.props.onFocus?.(event);
      // Visible (keyboard) focus only: not touch, clicks, or focus a script restores after pointer use.
      if (lastTouchPointer || !event.currentTarget.matches(":focus-visible")) return;
      focusedRef.current = true;
      show(event.currentTarget);
    },
    onBlur: (event) => {
      children.props.onBlur?.(event);
      focusedRef.current = false;
      if (!hoveredRef.current) hide();
    },
    onKeyDown: (event) => {
      children.props.onKeyDown?.(event);
      if (event.key === "Escape" && tooltipRef.current?.matches(":popover-open")) {
        event.preventDefault();
        event.stopPropagation();
        hide();
      }
    },
  });

  return (
    <>
      {trigger}
      {content != null && (
        <span
          ref={tooltipRef}
          className="top-layer-tooltip"
          id={tooltipId}
          role="tooltip"
          popover="manual"
          onMouseEnter={() => {
            clearTimeout(hideTimer.current);
            hoveredRef.current = true;
          }}
          onMouseLeave={() => {
            hoveredRef.current = false;
            if (!focusedRef.current) hide();
          }}
        >
          {content}
        </span>
      )}
    </>
  );
}
