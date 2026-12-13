import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { motionMs } from "./useTimelineMotion.ts";

type Place = { tile: HTMLElement; left: number; top: number; width: number; height: number };

const moving = () =>
  typeof window !== "undefined" &&
  typeof window.matchMedia === "function" &&
  !window.matchMedia("(prefers-reduced-motion: reduce)").matches &&
  typeof Element.prototype.animate === "function";

/**
 * Staged files arrive, leave and move instead of jumping, as on iPhone and
 * Android. The tray eases to each new height, so the composer and the
 * conversation above it follow (see useComposerOverlap); a removed tile fades
 * out where it was while the others glide into their new places; and after the
 * last file the tray stays `shown` a moment longer to fold away.
 *
 * `tray` holds one measured child, the notice and tiles; `ghosts` is an empty
 * list over it where removed tiles fade. `layout` changes whenever a tile
 * arrives or leaves, or the notice above them changes.
 */
export function useDraftTrayMotion(count: number, layout: string) {
  const tray = useRef<HTMLDivElement>(null);
  const ghosts = useRef<HTMLUListElement>(null);
  const [previous, setPrevious] = useState(count);
  const [closing, setClosing] = useState(false);
  if (count !== previous) {
    setPrevious(count);
    setClosing(count === 0 && previous > 0 && moving());
  }
  useEffect(() => {
    if (!closing) return;
    const element = tray.current;
    const timer = setTimeout(
      () => setClosing(false),
      element ? motionMs(getComputedStyle(element), "--motion-slow", 260) : 0,
    );
    return () => clearTimeout(timer);
  }, [closing]);

  // The tray opens from nothing, then eases to each new height its content
  // takes. A render starts the glide before the browser lays out the frame, so
  // the composer's own observer only ever sees the eased height.
  const shown = count > 0 || closing;
  const fit = useRef<() => void>(undefined);
  useLayoutEffect(() => {
    const element = tray.current;
    const content = element?.firstElementChild;
    if (!element || !content || typeof ResizeObserver === "undefined" || !moving()) return;
    let height = 0;
    let glide: Animation | undefined;
    fit.current = () => {
      const next = content.getBoundingClientRect().height;
      if (Math.abs(next - height) < 0.5) return;
      // From where it is now, also partway through the last glide.
      const from = glide ? element.getBoundingClientRect().height : height;
      glide?.cancel();
      height = next;
      const style = getComputedStyle(element);
      element.dataset.moving = "true";
      glide = element.animate([{ height: `${from}px` }, { height: `${next}px` }], {
        duration: motionMs(style, "--motion-base", 200),
        easing: style.getPropertyValue("--ease-out").trim() || "cubic-bezier(0.16, 1, 0.3, 1)",
      });
      const current = glide;
      current.onfinish = () => {
        if (glide !== current) return;
        glide = undefined;
        delete element.dataset.moving;
      };
    };
    fit.current();
    // Other size changes, such as a narrower window or a longer notice.
    const observer = new ResizeObserver(() => fit.current?.());
    observer.observe(content);
    return () => {
      observer.disconnect();
      glide?.cancel();
      fit.current = undefined;
    };
  }, [shown]);

  // Tiles glide from where they were; a removed one fades out in its old place.
  const places = useRef(new Map<string, Place>());
  useLayoutEffect(() => {
    const element = tray.current;
    if (!element) return;
    const next = new Map<string, Place>();
    for (const tile of element.querySelectorAll<HTMLElement>(".chat-drafts > li[data-key]")) {
      const list = tile.parentElement!;
      next.set(tile.dataset.key!, {
        tile,
        // Layout offsets, unaffected by a tile's own entrance or glide.
        left: tile.offsetLeft - list.scrollLeft,
        top: tile.offsetTop - list.scrollTop,
        width: tile.offsetWidth,
        height: tile.offsetHeight,
      });
    }
    const before = places.current;
    places.current = next;
    fit.current?.();
    if (!moving()) return;
    const style = getComputedStyle(element);
    const easing = style.getPropertyValue("--ease-out").trim() || "cubic-bezier(0.16, 1, 0.3, 1)";
    for (const [key, place] of before) {
      const now = next.get(key);
      if (now) {
        const dx = place.left - now.left;
        const dy = place.top - now.top;
        if (Math.abs(dx) >= 1 || Math.abs(dy) >= 1)
          now.tile.animate([{ translate: `${dx}px ${dy}px` }, { translate: "0 0" }], {
            duration: motionMs(style, "--motion-base", 200),
            easing,
          });
        continue;
      }
      const ghost = place.tile;
      if (ghost.isConnected || !ghosts.current) continue;
      ghost.inert = true;
      Object.assign(ghost.style, {
        position: "absolute",
        left: `${place.left}px`,
        top: `${place.top}px`,
        width: `${place.width}px`,
        height: `${place.height}px`,
        margin: "0",
      });
      ghosts.current.append(ghost);
      ghost
        .animate(
          [
            { opacity: 1, scale: 1 },
            { opacity: 0, scale: 0.94 },
          ],
          {
            duration: motionMs(style, "--motion-fast", 140),
            easing: "ease-in",
            fill: "forwards",
          },
        )
        .finished.then(
          () => ghost.remove(),
          () => ghost.remove(),
        );
    }
  }, [layout]);

  return { tray, ghosts, shown };
}
