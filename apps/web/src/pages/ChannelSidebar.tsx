import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { SIDEBAR_DEFAULT_WIDTH, SIDEBAR_MAX_WIDTH, SIDEBAR_MIN_WIDTH, SIDEBAR_STORAGE_KEY } from "../layout-scripts";

export default function ChannelSidebar({ children }: { children: ReactNode }) {
  const panel = useRef<HTMLElement>(null);
  const drag = useRef<
    { x: number; width: number; last?: number; frame?: number; cursor: string; userSelect: string } | undefined
  >(undefined);
  const [preference, setPreference] = useState<number>();
  const [maximum, setMaximum] = useState(SIDEBAR_MAX_WIDTH);
  const width = preference === undefined ? undefined : Math.min(preference, maximum);

  useLayoutEffect(() => {
    try {
      const saved = Number(localStorage.getItem(SIDEBAR_STORAGE_KEY));
      if (saved >= SIDEBAR_MIN_WIDTH && saved <= SIDEBAR_MAX_WIDTH) setPreference(saved);
    } catch {
      /* Storage may be unavailable in private browsing. */
    }
    const room = panel.current!.parentElement!;
    const measure = () => {
      if (window.innerWidth <= 760 || !room.clientWidth) return;
      const rail = room.querySelector(".space-rail")?.getBoundingClientRect().width ?? 0;
      const max = Math.max(SIDEBAR_MIN_WIDTH, Math.min(SIDEBAR_MAX_WIDTH, room.clientWidth - rail - 320));
      setMaximum(max);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(room);
    return () => {
      observer.disconnect();
      if (drag.current) {
        if (drag.current.frame) cancelAnimationFrame(drag.current.frame);
        document.documentElement.style.cursor = drag.current.cursor;
        document.documentElement.style.userSelect = drag.current.userSelect;
        drag.current = undefined;
      }
    };
  }, []);

  const save = (value: number) => {
    try {
      localStorage.setItem(SIDEBAR_STORAGE_KEY, String(value));
    } catch {
      /* Optional preference. */
    }
  };
  // A drag saves once on release: synchronous storage writes on every pointer
  // move can drop frames while the sidebar follows the pointer.
  // The root custom property restyles the whole document, so a drag publishes
  // it once on release; the panel's own width follows the pointer meanwhile.
  const publish = (value: number) => {
    document.documentElement.style.setProperty("--channel-sidebar-width", `${value}px`);
    save(value);
  };
  const clamp = (value: number) => Math.round(Math.max(SIDEBAR_MIN_WIDTH, Math.min(maximum, value)));
  const resize = (value: number, persist = true) => {
    const next = clamp(value);
    setPreference(next);
    if (persist) publish(next);
    return next;
  };
  const endDrag = () => {
    const current = drag.current;
    if (!current) return;
    if (current.frame) cancelAnimationFrame(current.frame);
    if (current.last !== undefined) {
      if (panel.current) panel.current.style.width = `${current.last}px`;
      setPreference(current.last);
      publish(current.last);
    }
    document.documentElement.style.cursor = current.cursor;
    document.documentElement.style.userSelect = current.userSelect;
    drag.current = undefined;
  };

  return (
    <aside
      ref={panel}
      className="people-panel"
      style={{ width: width ?? `var(--channel-sidebar-width, ${SIDEBAR_DEFAULT_WIDTH}px)` }}
    >
      <canvas className="nav-glow-sidebar" aria-hidden="true" />
      {children}
      <div
        className="channel-sidebar-resize"
        role="separator"
        aria-label="Channel sidebar width"
        aria-orientation="vertical"
        aria-valuemin={SIDEBAR_MIN_WIDTH}
        aria-valuemax={maximum}
        aria-valuenow={width ?? SIDEBAR_DEFAULT_WIDTH}
        aria-valuetext={`${width ?? SIDEBAR_DEFAULT_WIDTH} pixels`}
        tabIndex={0}
        title="Drag to resize. Arrow keys to adjust. Double-click to reset."
        onPointerDown={(event) => {
          if (event.button !== 0 || !event.isPrimary) return;
          event.preventDefault();
          drag.current = {
            x: event.clientX,
            width: panel.current!.getBoundingClientRect().width,
            cursor: document.documentElement.style.cursor,
            userSelect: document.documentElement.style.userSelect,
          };
          document.documentElement.style.cursor = "col-resize";
          document.documentElement.style.userSelect = "none";
          event.currentTarget.setPointerCapture(event.pointerId);
        }}
        onPointerMove={(event) => {
          const current = drag.current;
          if (!current) return;
          current.last = clamp(current.width + event.clientX - current.x);
          if (!current.frame) {
            current.frame = requestAnimationFrame(() => {
              if (!drag.current) return;
              drag.current.frame = 0;
              if (panel.current && drag.current.last !== undefined)
                panel.current.style.width = `${drag.current.last}px`;
            });
          }
        }}
        onPointerUp={(event) => {
          endDrag();
          if (event.currentTarget.hasPointerCapture(event.pointerId))
            event.currentTarget.releasePointerCapture(event.pointerId);
        }}
        onPointerCancel={endDrag}
        onLostPointerCapture={endDrag}
        onDoubleClick={() => resize(SIDEBAR_DEFAULT_WIDTH)}
        onKeyDown={(event) => {
          const sizes: Record<string, number> = {
            ArrowLeft: (width ?? SIDEBAR_DEFAULT_WIDTH) - 10,
            ArrowRight: (width ?? SIDEBAR_DEFAULT_WIDTH) + 10,
            Home: SIDEBAR_MIN_WIDTH,
            End: maximum,
          };
          const next = sizes[event.key];
          if (next === undefined) return;
          event.preventDefault();
          resize(next);
        }}
      />
    </aside>
  );
}
