import { useCallback, useEffect, useId, useRef, useState } from "react";
import { ExternalLink } from "lucide-react";
import {
  loadReleaseHighlights,
  releaseLabel,
  sourceRevisionValid,
  unreadReleaseHighlights,
  type ReleaseHighlights,
} from "./whats-new";
import "./whats-new.css";

const storageKey = "caper:whats-new:web:v1";

export default function WhatsNew({
  ready,
  blocked,
  manualOpen,
  onManualClose,
}: {
  ready: boolean;
  blocked: boolean;
  manualOpen: boolean;
  onManualClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  // Whether the current press began on the backdrop, so a text selection
  // dragged out of the dialog doesn't count as a click outside.
  const pressedBackdrop = useRef(false);
  const titleId = useId();
  const acknowledged = useRef<number | undefined>(undefined);
  const initialized = useRef(false);
  const lastAttempt = useRef(0);
  const inFlight = useRef(false);
  const alive = useRef(true);
  const [feed, setFeed] = useState<ReleaseHighlights>();
  const [error, setError] = useState<string>();
  const [loading, setLoading] = useState(false);
  const [automaticOpen, setAutomaticOpen] = useState(false);
  const open = manualOpen || automaticOpen;
  const revision = __SOURCE_REVISION__;
  const save = useCallback((sequence: number) => {
    acknowledged.current = Math.max(sequence, acknowledged.current ?? 0);
    try {
      localStorage.setItem(storageKey, String(acknowledged.current));
    } catch {
      /* Optional local preference. */
    }
  }, []);

  const load = useCallback(
    async (force = false) => {
      if (
        feed ||
        !sourceRevisionValid(revision) ||
        inFlight.current ||
        (!force && Date.now() - lastAttempt.current < 60_000)
      )
        return;
      if (!initialized.current) {
        initialized.current = true;
        try {
          const stored = Number(localStorage.getItem(storageKey));
          if (Number.isSafeInteger(stored) && stored > 0) acknowledged.current = stored;
        } catch {
          /* Keep an in-memory acknowledgement when storage is unavailable. */
        }
      }
      lastAttempt.current = Date.now();
      inFlight.current = true;
      setLoading(true);
      setError(undefined);
      try {
        const result = await loadReleaseHighlights(revision);
        if (!alive.current) return;
        if (!unreadReleaseHighlights(result, acknowledged.current).length) save(result.sequence);
        setFeed(result);
      } catch (reason) {
        if (alive.current)
          setError(reason instanceof Error ? reason.message : "Release highlights aren’t available yet.");
      } finally {
        inFlight.current = false;
        if (alive.current) setLoading(false);
      }
    },
    [revision, save, feed],
  );

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  useEffect(() => {
    if (!ready || feed || !sourceRevisionValid(revision)) return;
    let timer: ReturnType<typeof setInterval> | undefined;
    const refresh = () => {
      if (!document.hidden) void load();
    };
    const sync = () => {
      if (document.hidden) {
        if (timer !== undefined) {
          clearInterval(timer);
          timer = undefined;
        }
        return;
      }
      refresh();
      timer ??= setInterval(refresh, 60_000);
    };
    sync();
    window.addEventListener("focus", refresh);
    document.addEventListener("visibilitychange", sync);
    return () => {
      if (timer !== undefined) clearInterval(timer);
      window.removeEventListener("focus", refresh);
      document.removeEventListener("visibilitychange", sync);
    };
  }, [ready, load, feed, revision]);
  useEffect(() => {
    const synchronize = (event: StorageEvent) => {
      if (event.key !== storageKey) return;
      const sequence = Number(event.newValue);
      if (Number.isSafeInteger(sequence) && sequence > 0) {
        acknowledged.current = Math.max(sequence, acknowledged.current ?? 0);
        if (feed && sequence >= feed.sequence) setAutomaticOpen(false);
      }
    };
    window.addEventListener("storage", synchronize);
    return () => window.removeEventListener("storage", synchronize);
  }, [feed]);
  useEffect(() => {
    if (manualOpen) void load(true);
  }, [manualOpen, load]);
  useEffect(() => {
    if (!ready || blocked || open || !feed || !unreadReleaseHighlights(feed, acknowledged.current).length) return;
    let timer: number | undefined;
    const stop = () => {
      if (timer !== undefined) {
        clearInterval(timer);
        timer = undefined;
      }
    };
    const present = () => {
      if (
        !document.hidden &&
        unreadReleaseHighlights(feed, acknowledged.current).length &&
        !document.querySelector("dialog[open]")
      ) {
        stop();
        setAutomaticOpen(true);
      }
    };
    const sync = () => {
      if (document.hidden) {
        stop();
      } else {
        present();
        if (timer === undefined) timer = window.setInterval(present, 1000);
      }
    };
    sync();
    document.addEventListener("visibilitychange", sync);
    return () => {
      stop();
      document.removeEventListener("visibilitychange", sync);
    };
  }, [ready, blocked, open, feed]);
  useEffect(() => {
    if (!open) return;
    const element = dialog.current!;
    const opener = document.activeElement as HTMLElement | null;
    element.showModal();
    element.querySelector<HTMLElement>("[data-initial-focus]")?.focus();
    return () => {
      element.close();
      if (opener?.isConnected && opener !== document.body) opener.focus();
      else {
        const settings = document.querySelector<HTMLElement>('button[aria-label="User Settings"]');
        (settings?.getClientRects().length
          ? settings
          : document.querySelector<HTMLElement>('button[aria-label="Back to Browse"]')
        )?.focus();
      }
    };
  }, [open]);

  const close = () => {
    if (feed) save(feed.sequence);
    setAutomaticOpen(false);
    onManualClose();
  };
  // Like the apps: opening it from the menu shows the retained history, the automatic popup only what's unread.
  const releases = feed
    ? manualOpen
      ? feed.releases.filter((release) => release.highlights.length).reverse()
      : unreadReleaseHighlights(feed, acknowledged.current)
    : [];
  // Like the apps: the header names this build by version once the feed says it.
  const current = feed?.releases.at(-1);
  return open ? (
    <dialog
      ref={dialog}
      className="audio-dialog whats-new-dialog"
      aria-labelledby={titleId}
      onCancel={(event) => {
        event.preventDefault();
        close();
      }}
      // A click on the backdrop closes it; the dialog's own box has no padding,
      // so only the backdrop targets the dialog element itself.
      onPointerDown={(event) => {
        pressedBackdrop.current = event.target === event.currentTarget;
      }}
      onClick={(event) => {
        if (pressedBackdrop.current && event.target === event.currentTarget) close();
        pressedBackdrop.current = false;
      }}
    >
      {/* Like the apps: the face, the title, then this build's version right under it. */}
      <header className="audio-dialog-heading whats-new-heading">
        <div className="whats-new-title">
          <img className="whats-new-face" src="/caper-face.svg" alt="" width={36} height={36} />
          <h2 id={titleId}>What’s new</h2>
          {sourceRevisionValid(revision) && (
            <a
              className="whats-new-build"
              href={`https://github.com/joswayski/caper/commit/${revision}`}
              target="_blank"
              rel="noreferrer"
              title="View this version on GitHub"
            >
              {current ? releaseLabel(current) : `Web build ${revision.slice(0, 7)}`}
              <ExternalLink size={12} aria-hidden="true" />
            </a>
          )}
        </div>
      </header>
      <div className="audio-dialog-body">
        {loading && !feed && <p role="status">Loading release highlights…</p>}
        {!sourceRevisionValid(revision) && <p>Release highlights are available in published builds.</p>}
        {error && (
          <div role="alert">
            <p>{error}</p>
            <button type="button" className="secondary" disabled={loading} onClick={() => void load(true)}>
              Try again
            </button>
          </div>
        )}
        {!loading && !error && feed && !releases.length && (
          <>
            <p className="whats-new-empty">No release highlights for this version yet.</p>
            {/* For anyone curious what changed: every commit up to this build. */}
            {sourceRevisionValid(revision) && (
              <a
                className="whats-new-build whats-new-changes"
                href={`https://github.com/joswayski/caper/commits/${revision}`}
                target="_blank"
                rel="noreferrer"
                title="Open this version’s changes on GitHub"
              >
                See what changed on GitHub
                <ExternalLink size={12} aria-hidden="true" />
              </a>
            )}
          </>
        )}
        {/* Like captures: one list under the header's build link; only older releases name their build. */}
        {releases.map((release) => (
          <section className="whats-new-release" key={release.sequence}>
            {release.revision !== feed?.revision && (
              <a
                className="whats-new-build"
                href={`https://github.com/joswayski/caper/commit/${release.revision}`}
                target="_blank"
                rel="noreferrer"
                title="View this version on GitHub"
              >
                {releaseLabel(release)}
                <ExternalLink size={12} aria-hidden="true" />
              </a>
            )}
            {release.highlights.map((highlight, index) => (
              <article key={index}>
                <h3>{highlight.title}</h3>
                <p>{highlight.body}</p>
              </article>
            ))}
          </section>
        ))}
      </div>
      <footer className="whats-new-footer">
        <button type="button" className="primary" data-initial-focus onClick={close}>
          {manualOpen ? "Done" : "Got it"}
        </button>
      </footer>
    </dialog>
  ) : null;
}
