import { useEffect, useLayoutEffect, type RefObject } from "react";

/**
 * The composer floats over the end of its conversation on a fading backdrop
 * (see .chat-composer in chat.css). Publish its height to the panel as
 * --composer-height, which the list reserves at its end, and keep visible
 * messages clear of the composer as it grows or shrinks.
 */
export function useComposerOverlap(
  composer: HTMLElement | null,
  scroller: HTMLElement | null,
  follow: RefObject<boolean>,
) {
  useLayoutEffect(() => {
    const panel = composer?.parentElement;
    if (!composer || !panel) return;
    let previousHeight: number | undefined;
    const observer = new ResizeObserver(([entry]) => {
      const nextHeight = entry.borderBoxSize[0].blockSize;
      const delta = previousHeight === undefined ? 0 : nextHeight - previousHeight;
      previousHeight = nextHeight;
      // Before the list grows: the reader's position against the old height.
      const atBottom = !!scroller && scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight <= 80;
      // Layout size, unaffected by the homepage window's transform scale.
      panel.style.setProperty("--composer-height", `${nextHeight}px`);
      if (!scroller) return;
      if (atBottom && follow.current) scroller.scrollTop = scroller.scrollHeight;
      else if (delta !== 0) {
        const maxTop = Math.max(0, scroller.scrollHeight - scroller.clientHeight);
        scroller.scrollTop = Math.max(0, Math.min(maxTop, scroller.scrollTop + delta));
      }
    });
    observer.observe(composer);
    return () => observer.disconnect();
  }, [composer, scroller, follow]);
}

/**
 * Keeps visible messages clear of a shrinking viewport (soft keyboard, panel
 * resize) and slides them back down when the viewport grows again.
 * Readers within 80px of the bottom stay pinned to the live end; readers
 * scrolled up in history shift by the exact height delta at a steady width.
 */
export function useTimelineViewportResize(scroller: HTMLElement | null, allowFollow: RefObject<boolean>) {
  useEffect(() => {
    if (!scroller) return;
    const gap = () => scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight;
    let width = scroller.clientWidth;
    let height = scroller.clientHeight;
    let scrollTop = scroller.scrollTop;
    let atBottom = gap() <= 80;
    let frame = 0;
    let scrollFrame = 0;
    const scrolled = () => {
      if (scrollFrame) return;
      scrollFrame = requestAnimationFrame(() => {
        scrollFrame = 0;
        if (scroller.clientWidth === width && scroller.clientHeight === height) {
          scrollTop = scroller.scrollTop;
          atBottom = gap() <= 80;
        }
      });
    };
    const observer = new ResizeObserver(() => {
      const nextWidth = scroller.clientWidth;
      const nextHeight = scroller.clientHeight;
      if (nextWidth === width && nextHeight === height) return;
      const widthChanged = nextWidth !== width;
      const delta = height - nextHeight;
      width = nextWidth;
      height = nextHeight;
      if (atBottom && allowFollow.current) {
        scroller.scrollTop = scroller.scrollHeight;
        scrollTop = scroller.scrollTop;
        // Rewrapped rows are re-measured after this callback.
        cancelAnimationFrame(frame);
        frame = requestAnimationFrame(() => {
          if (atBottom) {
            scroller.scrollTop = scroller.scrollHeight;
            scrollTop = scroller.scrollTop;
          }
        });
        return;
      }
      if (!widthChanged && delta !== 0) {
        const maxTop = Math.max(0, scroller.scrollHeight - nextHeight);
        scroller.scrollTop = Math.max(0, Math.min(maxTop, scrollTop + delta));
        scrollTop = scroller.scrollTop;
        atBottom = gap() <= 80;
      }
    });
    scroller.addEventListener("scroll", scrolled, { passive: true });
    observer.observe(scroller);
    return () => {
      cancelAnimationFrame(frame);
      cancelAnimationFrame(scrollFrame);
      observer.disconnect();
      scroller.removeEventListener("scroll", scrolled);
    };
  }, [scroller, allowFollow]);
}
