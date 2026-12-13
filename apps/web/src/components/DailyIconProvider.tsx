import { createContext, useEffect, useState, type ReactNode } from "react";
import { dailyIcon, type DailyIcon } from "./daily-icon";

export const DailyIconContext = createContext<number | null>(null);

const STORAGE_KEY = "caper.daily-icon.v1";

/** Daily illustrations rotate; browser tabs and installed icons keep the fixed Caper identity. */
export default function DailyIconProvider({ children }: { children: ReactNode }) {
  const [index, setIndex] = useState<number | null>(null);
  useEffect(() => {
    let saved: DailyIcon | null = null;
    let timer: number | undefined;

    const clearTimer = () => {
      if (timer !== undefined) {
        window.clearTimeout(timer);
        timer = undefined;
      }
    };

    const scheduleMidnight = () => {
      clearTimer();
      if (document.hidden) return;
      const now = new Date();
      const nextMidnight = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1, 0, 0, 1).getTime();
      const delay = Math.max(1_000, Math.min(nextMidnight - now.getTime(), 24 * 60 * 60 * 1_000));
      timer = window.setTimeout(refresh, delay);
    };

    const refresh = () => {
      let storedRaw: string | null = null;
      try {
        storedRaw = localStorage.getItem(STORAGE_KEY);
        if (storedRaw) saved = JSON.parse(storedRaw);
      } catch {
        /* Storage may be unavailable; retain this tab's choice. */
      }
      const next = dailyIcon(saved, Date.now());
      saved = next;
      const serialized = JSON.stringify(next);
      if (serialized !== storedRaw) {
        try {
          localStorage.setItem(STORAGE_KEY, serialized);
        } catch {
          /* Rotation still works in this tab. */
        }
      }
      setIndex(next.index);
      scheduleMidnight();
    };

    const onStorage = (event: StorageEvent) => {
      if (event.key != null && event.key !== STORAGE_KEY) return;
      refresh();
    };

    const onVisibility = () => {
      if (document.hidden) clearTimer();
      else refresh();
    };

    refresh();
    window.addEventListener("focus", refresh);
    window.addEventListener("storage", onStorage);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      clearTimer();
      window.removeEventListener("focus", refresh);
      window.removeEventListener("storage", onStorage);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, []);
  return <DailyIconContext.Provider value={index}>{children}</DailyIconContext.Provider>;
}
