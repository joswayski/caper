import { Copy } from "lucide-react";
import { useEffect, useState } from "react";
import type { PublicCallClient } from "../media/client";
import { playbackDiagnostics } from "../media/audio-context";

export default function AudioDiagnostics({ client }: { client: PublicCallClient | undefined }) {
  const [snapshot, setSnapshot] = useState(() => client?.getAudioDiagnostics());
  const [copyStatus, setCopyStatus] = useState("");
  useEffect(() => {
    let timer: ReturnType<typeof setInterval> | undefined;
    const update = () => {
      if (!document.hidden) setSnapshot(client?.getAudioDiagnostics());
    };
    const sync = () => {
      if (document.hidden) {
        if (timer !== undefined) {
          clearInterval(timer);
          timer = undefined;
        }
      } else {
        update();
        timer ??= setInterval(update, 1000);
      }
    };
    sync();
    document.addEventListener("visibilitychange", sync);
    return () => {
      if (timer !== undefined) clearInterval(timer);
      document.removeEventListener("visibilitychange", sync);
    };
  }, [client]);
  const report = JSON.stringify(
    {
      browser: navigator.userAgent,
      logicalProcessors: navigator.hardwareConcurrency,
      ...snapshot,
      playback: snapshot && playbackDiagnostics(),
    },
    null,
    2,
  );
  return (
    <section className="audio-debug" aria-label="Audio diagnostics">
      <p>
        Local diagnostics only — nothing is uploaded, and no audio, device IDs, or credentials are included. Refresh
        resets the counters.
      </p>
      {!snapshot?.captures.length && (
        <p role="status">
          {snapshot?.captureAttempt === "failed"
            ? `Capture failed: ${snapshot.captureError}`
            : snapshot?.captureAttempt === "opening"
              ? "Opening microphone…"
              : snapshot?.captureAttempt === "opened"
                ? "Microphone capture has ended."
                : "No microphone capture started. Start an audio test or join a voice call first."}
        </p>
      )}
      <button
        type="button"
        className="voice-button"
        onClick={() =>
          void navigator.clipboard.writeText(report).then(
            () => setCopyStatus("Copied diagnostics"),
            () => setCopyStatus("Copy failed; select the report below."),
          )
        }
      >
        <Copy aria-hidden="true" />
        Copy diagnostics
      </button>
      <span role="status">{copyStatus}</span>
      <pre>{report}</pre>
    </section>
  );
}
