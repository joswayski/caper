import { useLayoutEffect, useRef, useState, type ReactNode } from "react";

const DEFAULT_WIDTH = 280;
const MIN_WIDTH = 220;
const MAX_WIDTH = 440;
const STORAGE_KEY = "caper:channel-sidebar-width";

// Runs in the document head so server-rendered loading and hydrated content
// use the same saved width, without waiting for React to mount.
export const sidebarWidthScript = `try{const w=Number(localStorage.getItem('${STORAGE_KEY}'));if(w>=${MIN_WIDTH}&&w<=${MAX_WIDTH})document.documentElement.style.setProperty('--channel-sidebar-width',w+'px')}catch{}`;

export default function ChannelSidebar({ children }: { children: ReactNode }) {
  const panel = useRef<HTMLElement>(null);
  const drag = useRef<{ x: number; width: number; last?: number; cursor: string; userSelect: string } | undefined>(
    undefined,
  );
  const [preference, setPreference] = useState<number>();
  const [maximum, setMaximum] = useState(MAX_WIDTH);
  const width = preference === undefined ? undefined : Math.min(preference, maximum);

  useLayoutEffect(() => {
    try {
      const saved = Number(localStorage.getItem(STORAGE_KEY));
      if (saved >= MIN_WIDTH && saved <= MAX_WIDTH) setPreference(saved);
    } catch {
      /* Storage may be unavailable in private browsing. */
    }
    const room = panel.current!.parentElement!;
    const measure = () => {
      if (window.innerWidth <= 760 || !room.clientWidth) return;
      const rail = room.querySelector(".space-rail")?.getBoundingClientRect().width ?? 0;
      const max = Math.max(MIN_WIDTH, Math.min(MAX_WIDTH, room.clientWidth - rail - 320));
      setMaximum(max);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(room);
    return () => {
      observer.disconnect();
      if (drag.current) {
        document.documentElement.style.cursor = drag.current.cursor;
        document.documentElement.style.userSelect = drag.current.userSelect;
        drag.current = undefined;
      }
    };
  }, []);

  const save = (value: number) => {
    try {
      localStorage.setItem(STORAGE_KEY, String(value));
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
  const resize = (value: number, persist = true) => {
    const next = Math.round(Math.max(MIN_WIDTH, Math.min(maximum, value)));
    setPreference(next);
    if (persist) publish(next);
    return next;
  };
  const endDrag = () => {
    if (!drag.current) return;
    if (drag.current.last !== undefined) publish(drag.current.last);
    document.documentElement.style.cursor = drag.current.cursor;
    document.documentElement.style.userSelect = drag.current.userSelect;
    drag.current = undefined;
  };

  return (
    <aside
      ref={panel}
      className="people-panel"
      style={{ width: width ?? `var(--channel-sidebar-width, ${DEFAULT_WIDTH}px)` }}
    >
      <canvas className="nav-glow-sidebar" aria-hidden="true" />
      {children}
      <div
        className="channel-sidebar-resize"
        role="separator"
        aria-label="Channel sidebar width"
        aria-orientation="vertical"
        aria-valuemin={MIN_WIDTH}
        aria-valuemax={maximum}
        aria-valuenow={width ?? DEFAULT_WIDTH}
        aria-valuetext={`${width ?? DEFAULT_WIDTH} pixels`}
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
          if (drag.current) drag.current.last = resize(drag.current.width + event.clientX - drag.current.x, false);
        }}
        onPointerUp={(event) => {
          endDrag();
          if (event.currentTarget.hasPointerCapture(event.pointerId))
            event.currentTarget.releasePointerCapture(event.pointerId);
        }}
        onPointerCancel={endDrag}
        onLostPointerCapture={endDrag}
        onDoubleClick={() => resize(DEFAULT_WIDTH)}
        onKeyDown={(event) => {
          const sizes: Record<string, number> = {
            ArrowLeft: (width ?? DEFAULT_WIDTH) - 10,
            ArrowRight: (width ?? DEFAULT_WIDTH) + 10,
            Home: MIN_WIDTH,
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
