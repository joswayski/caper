import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { ArrowUp, Check, CircleAlert, Mic, Pause, Play, RotateCcw, Square, Trash2, X } from "lucide-react";
import { haptics } from "../haptics.ts";
import { callAudio } from "../media/call-audio.ts";
import type { ComposerInput } from "./MentionTextarea.tsx";
import { drawPreviewWaveform, type StrataSeed, StrataWave } from "./strata.ts";
import {
  claimVoicePlayback,
  decodeWaveform,
  dictationInsert,
  dictationText,
  formatVoiceDuration,
  loudness,
  MAX_VOICE_MS,
  openLiveDictation,
  releaseVoicePlayback,
  resampleWaveform,
  startVoiceRecording,
  stopVoicePlayback,
  transcribeVoice,
  VoiceRecordingError,
  type LiveDictation,
  type VoiceRecorder,
  type VoiceRecording,
} from "./voice.ts";

/** What a conversation offers a composer for dictation and voice notes. */
export interface VoiceComposer {
  /** Stages or sends a finished voice recording (legacy fallback). */
  onRecorded: (recording: VoiceRecording, options?: { broadcast?: boolean }) => void;
  /** Sends a voice note directly from the inline preview pill. */
  onSendVoice?: (recording: VoiceRecording, options?: { broadcast?: boolean }) => void;
  /** Whether stopping sends (legacy preference). */
  sendOnStop?: boolean;
  /** Why a voice note can't be recorded right now. */
  blockedReason?: string;
  /** A voice note is uploading or being handed to send. */
  sending?: boolean;
  /** Its upload failed; Retry sends the same recording again. */
  error?: string;
  onRetry?: () => void;
  onDiscard?: () => void;
}

const HINT_MS = 2_500;
/** Delay before showing "Starting mic…" so fast opens never flash for a frame. */
const STARTING_DELAY_MS = 350;
/** Delay before spinning the clicked Stop/Send button so fast finishes never flash. */
const FINISHING_DELAY_MS = 250;
/** Show a quiet remaining-time warning only in the final 30 s of the 10-minute cap. */
const CAP_WARN_MS = MAX_VOICE_MS - 30_000;

const reducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

type Flow =
  | { kind: "idle" }
  | { kind: "dictate"; phase: "starting" | "recording" | "finishing"; finishAction?: "draft" | "send" }
  | { kind: "voice-note"; phase: "starting" | "recording" }
  | { kind: "voice-note-preview"; recording: VoiceRecording; url: string };

type FailedDictation = { recording: VoiceRecording; error: string; sendAfter?: boolean };

/**
 * Composer microphone and full-width voice note controller.
 *
 * - Clicking the microphone dictates across the full composer pill with
 *   `×` Cancel, a live prismatic Multi-strata waveform, `■` Stop (insert into draft),
 *   and `↑` Send (finish and send immediately).
 * - Choosing `+ → Voice note` replaces the composer pill at full width with a
 *   botanical-tinted recording pill (`×`, wide live waveform, `■` Stop to preview,
 *   `↑` Send immediately). Stopping opens the clean preview pill (`×`, `▶/❚❚`,
 *   wide scrubbable waveform, `↑` Send) with no timer or redundant buttons.
 */
export function useVoiceRecorder({
  voice,
  disabled,
  hasDraft = false,
  returnFocus,
  onSendText,
}: {
  voice: VoiceComposer | undefined;
  disabled: boolean;
  /** Whether the composer currently has non-empty draft text. */
  hasDraft?: boolean;
  /** The draft: focus returns here and dictated words are inserted at its caret. */
  returnFocus?: RefObject<ComposerInput | null>;
  /** Called by ↑ (Finish and send) after inserting the dictated words into the draft. */
  onSendText?: (text: string) => void;
}): {
  button: ReactNode;
  inline: ReactNode;
  voicePill: ReactNode;
  notice: ReactNode;
  /** Non-undefined while dictating inline inside `<form>`. */
  dictating: "empty" | "draft" | undefined;
  /** True while either dictation or voice-note capture/preview is open. */
  active: boolean;
  /** Opens the iMessage-style voice note recorder (invoked from `+` Attach menu). */
  startVoiceNote: (() => void) | undefined;
} {
  const [flow, setFlow] = useState<Flow>({ kind: "idle" });
  const [failed, setFailed] = useState<FailedDictation>();
  const [error, setError] = useState<string>();
  const [hint, setHint] = useState<string>();
  const [elapsed, setElapsed] = useState(0);
  const [slowStarting, setSlowStarting] = useState(false);
  const [slowFinishing, setSlowFinishing] = useState(false);

  const flowRef = useRef(flow);
  flowRef.current = flow;
  const session = useRef(0);
  const recorder = useRef<VoiceRecorder>(undefined);
  const live = useRef<LiveDictation>(undefined);
  const transcribing = useRef<AbortController>(undefined);
  const strata = useRef<StrataWave | undefined>(undefined);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const onSendTextRef = useRef(onSendText);
  onSendTextRef.current = onSendText;
  const voiceRef = useRef(voice);
  voiceRef.current = voice;

  // Revoke local object URL whenever a preview recording is replaced or unmounted.
  const previewUrlRef = useRef<string | undefined>(undefined);
  const setFlowSafe = useCallback((next: Flow) => {
    const prevUrl = previewUrlRef.current;
    const nextUrl = next.kind === "voice-note-preview" ? next.url : undefined;
    if (prevUrl && prevUrl !== nextUrl) URL.revokeObjectURL(prevUrl);
    previewUrlRef.current = nextUrl;
    setFlow(next);
  }, []);

  useEffect(() => {
    if (!hint) return;
    const timer = setTimeout(() => setHint(undefined), HINT_MS);
    return () => clearTimeout(timer);
  }, [hint]);

  // Delay "Starting mic…" so quick opens (<350 ms) never flash.
  const isStarting = (flow.kind === "dictate" || flow.kind === "voice-note") && flow.phase === "starting";
  useEffect(() => {
    if (!isStarting) {
      setSlowStarting(false);
      return;
    }
    const timer = setTimeout(() => setSlowStarting(true), STARTING_DELAY_MS);
    return () => clearTimeout(timer);
  }, [isStarting]);

  // Delay finishing spinner so quick live-dictation completions (<250 ms) never flash.
  const isFinishing = flow.kind === "dictate" && flow.phase === "finishing";
  useEffect(() => {
    if (!isFinishing) {
      setSlowFinishing(false);
      return;
    }
    const timer = setTimeout(() => setSlowFinishing(true), FINISHING_DELAY_MS);
    return () => clearTimeout(timer);
  }, [isFinishing]);

  const resetAll = useCallback(
    (focus: boolean) => {
      session.current++;
      recorder.current?.cancel();
      recorder.current = undefined;
      live.current?.close();
      live.current = undefined;
      transcribing.current?.abort();
      transcribing.current = undefined;
      setElapsed(0);
      setFlowSafe({ kind: "idle" });
      if (focus) requestAnimationFrame(() => returnFocus?.current?.focus());
    },
    [returnFocus, setFlowSafe],
  );

  const nudgeComposer = useCallback(() => {
    haptics.refuse();
    const form = returnFocus?.current?.closest("form");
    if (!form) return;
    form.removeAttribute("data-nudge");
    void form.offsetWidth;
    form.setAttribute("data-nudge", "");
    form.addEventListener("animationend", () => form.removeAttribute("data-nudge"), { once: true });
  }, [returnFocus]);

  const applyDictationText = useCallback(
    (recording: VoiceRecording, text: string, sendAfter: boolean) => {
      const input = returnFocus?.current;
      if (!text) {
        setFlowSafe({ kind: "idle" });
        setFailed(undefined);
        nudgeComposer();
        return;
      }
      if (!input) {
        setFlowSafe({ kind: "idle" });
        setFailed({ recording, error: "Could not insert text into the composer.", sendAfter });
        return;
      }
      const start = input.selectionStart;
      const end = input.selectionEnd;
      const inserted = dictationText(input.value.slice(0, start), input.value.slice(end), text);
      const nextFull = `${input.value.slice(0, start)}${inserted}${input.value.slice(end)}`;
      if (!dictationInsert(input, text)) {
        setFlowSafe({ kind: "idle" });
        setFailed({ recording, error: "Messages must be 4,000 characters or fewer.", sendAfter });
        return;
      }
      setFailed(undefined);
      setFlowSafe({ kind: "idle" });
      if (sendAfter && onSendTextRef.current) {
        onSendTextRef.current(nextFull);
      } else {
        requestAnimationFrame(() => input.focus());
      }
    },
    [nudgeComposer, returnFocus, setFlowSafe],
  );

  const transcribeAndApply = useCallback(
    async (recording: VoiceRecording, spoken: Promise<string | undefined> | undefined, sendAfter: boolean) => {
      transcribing.current?.abort();
      const abort = new AbortController();
      transcribing.current = abort;
      try {
        const text = (await spoken) ?? (abort.signal.aborted ? "" : await transcribeVoice(recording, abort.signal));
        if (abort.signal.aborted) return;
        applyDictationText(recording, text, sendAfter);
      } catch (cause) {
        if (abort.signal.aborted) return;
        setFlowSafe({ kind: "idle" });
        setFailed({
          recording,
          error: cause instanceof Error ? cause.message : "Transcription failed. Try again.",
          sendAfter,
        });
      }
    },
    [applyDictationText, setFlowSafe],
  );

  const finishDictation = useCallback(
    async (action: "draft" | "send") => {
      const current = recorder.current;
      if (!current) {
        resetAll(true);
        return;
      }
      const dictated = live.current;
      const spoken = dictated?.finish();
      recorder.current = undefined;
      live.current = undefined;
      const id = session.current;
      setFlowSafe({ kind: "dictate", phase: "finishing", finishAction: action });
      try {
        const recording = await current.stop();
        if (session.current !== id) {
          dictated?.close();
          return;
        }
        if (!recording) {
          dictated?.close();
          setFlowSafe({ kind: "idle" });
          requestAnimationFrame(() => returnFocus?.current?.focus());
          return;
        }
        await transcribeAndApply(recording, spoken, action === "send");
      } catch (cause) {
        dictated?.close();
        if (session.current !== id) return;
        setFlowSafe({ kind: "idle" });
        setError(cause instanceof Error ? cause.message : "Recording failed. Try again.");
      }
    },
    [resetAll, returnFocus, setFlowSafe, transcribeAndApply],
  );

  const sendPreviewRecording = useCallback(
    (recording: VoiceRecording) => {
      stopVoicePlayback();
      setFlowSafe({ kind: "idle" });
      if (voiceRef.current?.onSendVoice) voiceRef.current.onSendVoice(recording);
      else voiceRef.current?.onRecorded(recording);
    },
    [setFlowSafe],
  );

  const finishVoiceNote = useCallback(
    async (sendImmediately: boolean) => {
      const current = recorder.current;
      const currentFlow = flowRef.current;
      if (!current || currentFlow.kind !== "voice-note") {
        resetAll(true);
        return;
      }
      const id = session.current;
      recorder.current = undefined;
      try {
        const recording = await current.stop();
        if (session.current !== id) return;
        if (!recording) {
          setFlowSafe({ kind: "idle" });
          setHint("Too short to keep. Record for at least a second.");
          return;
        }
        if (sendImmediately) {
          sendPreviewRecording(recording);
          return;
        }
        setElapsed(recording.durationMs);
        setFlowSafe({
          kind: "voice-note-preview",
          recording,
          url: URL.createObjectURL(recording.blob),
        });
      } catch (cause) {
        if (session.current !== id) return;
        setFlowSafe({ kind: "idle" });
        setError(cause instanceof Error ? cause.message : "Recording failed. Try again.");
      }
    },
    [resetAll, sendPreviewRecording, setFlowSafe],
  );

  const startDictation = useCallback(async () => {
    if (flowRef.current.kind !== "idle" || disabled || !voiceRef.current) return;
    stopVoicePlayback();
    setError(undefined);
    setHint(undefined);
    setFailed(undefined);
    const id = ++session.current;
    strata.current = new StrataWave("prismatic");
    setElapsed(0);
    setFlowSafe({ kind: "dictate", phase: "starting" });
    const dictated = openLiveDictation(() => {
      // Stream silently in the background so finishing is nearly instant with no live-text distraction.
    });
    live.current = dictated;
    try {
      const started = await startVoiceRecording({
        onPcm: (pcm) => dictated.send(pcm),
        onLevel: (rms) => {
          if (session.current !== id) return;
          strata.current?.sample(loudness(rms));
          const next = performance.now() - started.startedAt;
          setElapsed((shown) => (Math.floor(shown / 1000) === Math.floor(next / 1000) ? shown : next));
        },
        onLimit: (lost) => {
          if (session.current !== id) return;
          void finishDictation("draft");
          if (lost) setError("The microphone disconnected, so dictation stopped.");
        },
      });
      if (session.current !== id) {
        started.cancel();
        dictated.close();
        return;
      }
      recorder.current = started;
      setFlowSafe({ kind: "dictate", phase: "recording" });
    } catch (cause) {
      dictated.close();
      if (session.current !== id) return;
      resetAll(false);
      setError(
        cause instanceof VoiceRecordingError || cause instanceof Error ? cause.message : "Recording failed. Try again.",
      );
    }
  }, [disabled, finishDictation, resetAll, setFlowSafe]);

  const startVoiceNote = useCallback(async () => {
    if (disabled || !voiceRef.current) return;
    if (flowRef.current.kind !== "idle") return;
    stopVoicePlayback();
    setError(undefined);
    setHint(undefined);
    setFailed(undefined);
    const id = ++session.current;
    strata.current = new StrataWave("prismatic");
    setElapsed(0);
    setFlowSafe({ kind: "voice-note", phase: "starting" });
    try {
      const started = await startVoiceRecording({
        onLevel: (rms) => {
          if (session.current !== id) return;
          strata.current?.sample(loudness(rms));
          const next = Math.min(MAX_VOICE_MS, performance.now() - started.startedAt);
          setElapsed((shown) => (Math.floor(shown / 1000) === Math.floor(next / 1000) ? shown : next));
          if (next >= MAX_VOICE_MS) void finishVoiceNote(false);
        },
        onLimit: (lost) => {
          if (session.current !== id) return;
          void finishVoiceNote(false);
          if (lost) setError("The microphone disconnected, so the recording stopped.");
        },
      });
      if (session.current !== id) {
        started.cancel();
        return;
      }
      recorder.current = started;
      setFlowSafe({ kind: "voice-note", phase: "recording" });
    } catch (cause) {
      if (session.current !== id) return;
      resetAll(false);
      setError(
        cause instanceof VoiceRecordingError || cause instanceof Error ? cause.message : "Recording failed. Try again.",
      );
    }
  }, [disabled, finishVoiceNote, resetAll, setFlowSafe]);

  // 60 fps Multi-strata canvas loop while dictating or recording a voice note.
  const drawing =
    (flow.kind === "dictate" && (flow.phase === "starting" || flow.phase === "recording")) ||
    (flow.kind === "voice-note" && (flow.phase === "starting" || flow.phase === "recording"));
  useEffect(() => {
    if (!drawing) return;
    const still = reducedMotion();
    let frame = 0;
    let width = canvasRef.current?.clientWidth ?? 0;
    let height = canvasRef.current?.clientHeight ?? 0;
    let observer: ResizeObserver | undefined;
    if (canvasRef.current && typeof ResizeObserver !== "undefined") {
      observer = new ResizeObserver((entries) => {
        const rect = entries[entries.length - 1]?.contentRect;
        if (rect) {
          width = rect.width;
          height = rect.height;
        }
      });
      observer.observe(canvasRef.current);
    }
    const draw = (now: number) => {
      frame = 0;
      if (document.hidden) return;
      frame = requestAnimationFrame(draw);
      const canvas = canvasRef.current;
      const context = canvas?.getContext("2d");
      if (!canvas || !context) return;
      if (width <= 0 || height <= 0) {
        width = canvas.clientWidth;
        height = canvas.clientHeight;
      }
      if (width <= 0 || height <= 0) return;
      const ratio = window.devicePixelRatio || 1;
      const targetW = Math.round(width * ratio);
      const targetH = Math.round(height * ratio);
      if (canvas.width !== targetW || canvas.height !== targetH) {
        canvas.width = targetW;
        canvas.height = targetH;
      }
      context.setTransform(ratio, 0, 0, ratio, 0, 0);
      context.clearRect(0, 0, width, height);
      strata.current?.draw(context, width, height, now, still);
    };
    const onVisibility = () => {
      if (document.hidden) {
        cancelAnimationFrame(frame);
        frame = 0;
      } else if (!frame) {
        frame = requestAnimationFrame(draw);
      }
    };
    if (!document.hidden) frame = requestAnimationFrame(draw);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      cancelAnimationFrame(frame);
      observer?.disconnect();
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [drawing]);

  // Keyboard shortcuts while dictating or recording/previewing a voice note.
  useEffect(() => {
    if (flow.kind === "idle") return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        resetAll(true);
        return;
      }
      if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
        if (flow.kind === "dictate" && flow.phase === "recording") {
          event.preventDefault();
          event.stopPropagation();
          void finishDictation("draft");
        } else if (flow.kind === "voice-note" && flow.phase === "recording") {
          event.preventDefault();
          event.stopPropagation();
          void finishVoiceNote(false);
        } else if (flow.kind === "voice-note-preview") {
          event.preventDefault();
          event.stopPropagation();
          sendPreviewRecording(flow.recording);
        }
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [flow, finishDictation, finishVoiceNote, resetAll, sendPreviewRecording]);

  // Never leave the microphone open or object URLs leaked on unmount.
  useEffect(
    () => () => {
      session.current++;
      recorder.current?.cancel();
      live.current?.close();
      transcribing.current?.abort();
      if (previewUrlRef.current) URL.revokeObjectURL(previewUrlRef.current);
    },
    [],
  );

  useEffect(() => {
    if (disabled && flowRef.current.kind !== "idle") resetAll(false);
  }, [disabled, resetAll]);

  const active = flow.kind !== "idle";
  const blocked = disabled || !!voice?.sending;
  const attachVoiceOnly = !!voice && !voice.onSendVoice;
  const canSendDictation = !!onSendText;
  const prepareModel = () => {
    if (!active && !blocked) callAudio().prepare();
  };

  const micButton =
    voice && flow.kind === "idle" ? (
      <button
        type="button"
        className="chat-composer-tool chat-voice-mic"
        aria-label="Dictate"
        title="Dictate"
        disabled={blocked}
        onPointerEnter={prepareModel}
        onFocus={prepareModel}
        onClick={() => void startDictation()}
      >
        <Mic size={18} aria-hidden="true" />
      </button>
    ) : null;

  const dictating = flow.kind === "dictate" ? (hasDraft ? "draft" : "empty") : undefined;
  const remainingCap =
    flow.kind === "dictate" && elapsed >= CAP_WARN_MS
      ? formatVoiceDuration(Math.max(0, MAX_VOICE_MS - elapsed), "ceil")
      : undefined;

  const inline =
    flow.kind === "dictate" ? (
      <div
        className="chat-dictate-inline chat-dictate-inline-full"
        role="group"
        aria-label="Dictating"
        onMouseDown={(event) => event.preventDefault()}
      >
        <button
          type="button"
          className="chat-voice-pill-discard"
          aria-label="Cancel dictation"
          title="Cancel (Esc)"
          disabled={flow.phase === "finishing"}
          onClick={() => resetAll(true)}
        >
          <X size={16} aria-hidden="true" />
        </button>
        {flow.phase === "starting" && slowStarting ? (
          <span className="chat-dictate-hint">Starting mic…</span>
        ) : (
          <div className="chat-dictate-wave">
            <canvas ref={canvasRef} className="chat-dictate-canvas" aria-hidden="true" />
          </div>
        )}
        {remainingCap && <span className="chat-dictate-cap">{remainingCap} left</span>}
        <button
          type="button"
          className="chat-dictate-stop"
          aria-label="Stop and insert into draft"
          title="Stop and edit (Enter)"
          disabled={flow.phase === "finishing"}
          onClick={() => void finishDictation("draft")}
        >
          {flow.phase === "finishing" && flow.finishAction === "draft" && slowFinishing ? (
            <span className="chat-spinner" aria-hidden="true" />
          ) : (
            <Square size={11} fill="currentColor" aria-hidden="true" />
          )}
        </button>
        {canSendDictation && (
          <button
            type="button"
            className="chat-dictate-send"
            aria-label="Finish and send message"
            title="Finish and send"
            disabled={flow.phase === "finishing"}
            onClick={() => void finishDictation("send")}
          >
            {flow.phase === "finishing" && flow.finishAction === "send" && slowFinishing ? (
              <span className="chat-spinner" aria-hidden="true" />
            ) : (
              <ArrowUp size={16} strokeWidth={2.4} aria-hidden="true" />
            )}
          </button>
        )}
      </div>
    ) : null;

  const voicePill =
    flow.kind === "voice-note" ? (
      <div
        className="chat-voice-pill-bar"
        role="group"
        aria-label="Recording voice note"
        onMouseDown={(event) => event.preventDefault()}
      >
        <button
          type="button"
          className="chat-voice-pill-discard"
          aria-label="Discard voice note"
          title="Discard (Esc)"
          onClick={() => resetAll(true)}
        >
          <X size={16} aria-hidden="true" />
        </button>
        {flow.phase === "starting" && slowStarting ? (
          <span className="chat-dictate-hint">Starting mic…</span>
        ) : (
          <div className="chat-voice-pill-wave">
            <canvas ref={canvasRef} className="chat-dictate-canvas" aria-hidden="true" />
          </div>
        )}
        <button
          type="button"
          className="chat-voice-pill-stop"
          aria-label="Stop and preview voice note"
          title="Stop to preview (Enter)"
          disabled={flow.phase === "starting"}
          onClick={() => void finishVoiceNote(false)}
        >
          <Square size={11} fill="currentColor" aria-hidden="true" />
        </button>
        <button
          type="button"
          className="chat-voice-pill-send"
          aria-label={attachVoiceOnly ? "Attach voice note" : "Send voice note"}
          title={attachVoiceOnly ? "Attach voice note" : "Send voice note"}
          disabled={flow.phase === "starting"}
          onClick={() => void finishVoiceNote(true)}
        >
          {attachVoiceOnly ? (
            <Check size={16} strokeWidth={2.4} aria-hidden="true" />
          ) : (
            <ArrowUp size={16} strokeWidth={2.4} aria-hidden="true" />
          )}
        </button>
      </div>
    ) : flow.kind === "voice-note-preview" ? (
      <VoiceNotePreviewPill
        recording={flow.recording}
        url={flow.url}
        seed={(strata.current ??= new StrataWave("prismatic")).seed}
        attachOnly={attachVoiceOnly}
        onDiscard={() => resetAll(true)}
        onSend={() => sendPreviewRecording(flow.recording)}
      />
    ) : null;

  const notice = (
    <>
      {error && (
        <p className="chat-inline-error" role="alert">
          {error}
        </p>
      )}
      {voice?.error && (
        <p className="chat-inline-error" role="alert">
          Voice message not sent. {voice.error}
          {voice.onRetry && (
            <button type="button" onClick={voice.onRetry}>
              Retry
            </button>
          )}
          {voice.onDiscard && (
            <button type="button" onClick={voice.onDiscard}>
              Discard
            </button>
          )}
        </p>
      )}
      {voice?.sending && !voice.error && (
        <p className="chat-voice-status" role="status">
          <span className="chat-spinner" aria-hidden="true" />
          Sending voice note…
        </p>
      )}
      {failed && (
        <div className="chat-voice-card" data-error={true} role="alert">
          <span className="chat-voice-card-badge" aria-hidden="true">
            <CircleAlert size={16} />
          </span>
          <span className="chat-voice-card-text">
            <strong>Couldn’t transcribe that</strong>
            <span>{failed.error}</span>
          </span>
          <span className="chat-voice-card-actions">
            <button
              type="button"
              className="chat-voice-pill"
              data-primary={true}
              onClick={() => {
                const retry = failed;
                setFailed(undefined);
                setFlowSafe({
                  kind: "dictate",
                  phase: "finishing",
                  finishAction: retry.sendAfter ? "send" : "draft",
                });
                void transcribeAndApply(retry.recording, undefined, !!retry.sendAfter);
              }}
            >
              <RotateCcw size={14} aria-hidden="true" />
              Retry
            </button>
            <button
              type="button"
              className="chat-voice-card-discard"
              aria-label="Discard"
              title="Discard"
              onClick={() => setFailed(undefined)}
            >
              <Trash2 size={16} aria-hidden="true" />
            </button>
          </span>
        </div>
      )}
      {hint && !error && (
        <p className="chat-voice-status" role="status">
          {hint}
        </p>
      )}
    </>
  );

  return {
    button: micButton,
    inline,
    voicePill,
    notice,
    dictating,
    active,
    startVoiceNote: voice ? () => void startVoiceNote() : undefined,
  };
}

/** Playable, scrubbable full-width preview pill for a recorded voice note. */
function VoiceNotePreviewPill({
  recording,
  url,
  seed,
  attachOnly = false,
  onDiscard,
  onSend,
}: {
  recording: VoiceRecording;
  url: string;
  seed: StrataSeed;
  attachOnly?: boolean;
  onDiscard: () => void;
  onSend: () => void;
}) {
  const audioRef = useRef<HTMLAudioElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [playing, setPlaying] = useState(false);
  const [progress, setProgress] = useState(0);
  const duration = recording.durationMs;
  const peaks = useMemo(() => resampleWaveform(decodeWaveform(recording.waveform), 48), [recording.waveform]);

  const canvasSizeRef = useRef({ w: 0, h: 0 });
  const drawWave = useCallback(
    (ratio: number) => {
      const canvas = canvasRef.current;
      const ctx = canvas?.getContext("2d");
      if (!canvas || !ctx) return;
      let { w, h } = canvasSizeRef.current;
      if (w <= 0 || h <= 0) {
        w = canvas.clientWidth;
        h = canvas.clientHeight;
        canvasSizeRef.current = { w, h };
      }
      if (w <= 0 || h <= 0) return;
      const dpr = window.devicePixelRatio || 1;
      if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
        canvas.width = Math.round(w * dpr);
        canvas.height = Math.round(h * dpr);
      }
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, w, h);
      drawPreviewWaveform(ctx, w, h, peaks, ratio, seed);
    },
    [peaks, seed],
  );

  // The playhead the canvas shows. Playback paints it directly; `progress`
  // only re-renders what reads whole seconds (the time left and slider value).
  const painted = useRef(0);
  useEffect(() => {
    painted.current = progress;
    drawWave(progress);
  }, [drawWave, progress]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    canvasSizeRef.current = { w: canvas.clientWidth, h: canvas.clientHeight };
    const observer = new ResizeObserver(() => {
      canvasSizeRef.current = { w: canvas.clientWidth, h: canvas.clientHeight };
      drawWave(painted.current);
    });
    observer.observe(canvas);
    return () => observer.disconnect();
  }, [drawWave]);

  useEffect(() => {
    if (!playing) return;
    let frame = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let shown = "";
    const stopLoop = () => {
      cancelAnimationFrame(frame);
      frame = 0;
      clearTimeout(timer);
      timer = undefined;
    };
    // About 30 draws a second, as VoiceMessage plays.
    const tick = () => {
      frame = 0;
      if (document.hidden) return;
      timer = setTimeout(() => {
        timer = undefined;
        if (!document.hidden) frame = requestAnimationFrame(tick);
      }, 32);
      const el = audioRef.current;
      if (!el || !duration) return;
      const ms = Math.min(duration, el.currentTime * 1_000);
      painted.current = ms / duration;
      drawWave(painted.current);
      const seconds = `${Math.ceil((duration - ms) / 1_000)}:${Math.round(ms / 1_000)}`;
      if (seconds !== shown) {
        shown = seconds;
        setProgress(painted.current);
      }
    };
    const onVisibility = () => {
      if (document.hidden) stopLoop();
      else if (!frame && !timer) frame = requestAnimationFrame(tick);
    };
    if (!document.hidden) frame = requestAnimationFrame(tick);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      stopLoop();
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [playing, duration, drawWave]);

  useEffect(() => {
    const el = audioRef.current;
    return () => {
      if (!el) return;
      el.pause();
      releaseVoicePlayback(el);
    };
  }, []);

  const togglePlay = () => {
    const el = audioRef.current;
    if (!el) return;
    haptics.tap();
    if (!el.paused) {
      el.pause();
      return;
    }
    claimVoicePlayback(el);
    void el.play().catch(() => setPlaying(false));
  };

  const scrub = (event: ReactPointerEvent<HTMLCanvasElement>) => {
    const bounds = event.currentTarget.getBoundingClientRect();
    if (!bounds.width || !duration) return;
    const next = Math.min(1, Math.max(0, (event.clientX - bounds.left) / bounds.width));
    setProgress(next);
    const el = audioRef.current;
    if (el && Number.isFinite(el.duration) && el.duration > 0) {
      el.currentTime = next * el.duration;
    } else if (el) {
      el.currentTime = (next * duration) / 1_000;
    }
  };

  return (
    <div
      className="chat-voice-pill-bar chat-voice-pill-preview"
      role="group"
      aria-label="Voice note preview"
      onMouseDown={(event) => event.preventDefault()}
    >
      <audio
        ref={audioRef}
        src={url}
        preload="metadata"
        onPlay={() => setPlaying(true)}
        onPause={() => setPlaying(false)}
        onEnded={() => {
          setPlaying(false);
          setProgress(0);
        }}
      />
      <button
        type="button"
        className="chat-voice-pill-discard"
        aria-label="Discard voice note"
        title="Discard (Esc)"
        onClick={onDiscard}
      >
        <X size={16} aria-hidden="true" />
      </button>
      <button
        type="button"
        className="chat-voice-pill-play"
        aria-label={playing ? "Pause voice note preview" : "Play voice note preview"}
        onClick={togglePlay}
      >
        {playing ? (
          <Pause size={13} fill="currentColor" aria-hidden="true" />
        ) : (
          <Play size={13} fill="currentColor" aria-hidden="true" />
        )}
      </button>
      <canvas
        ref={canvasRef}
        className="chat-voice-pill-scrub"
        role="slider"
        tabIndex={0}
        aria-label="Voice note preview position"
        aria-valuemin={0}
        aria-valuemax={Math.round(duration / 1000)}
        aria-valuenow={Math.round((progress * duration) / 1000)}
        onPointerDown={(event) => {
          event.currentTarget.setPointerCapture(event.pointerId);
          scrub(event);
        }}
        onPointerMove={(event) => {
          if (event.buttons === 1) scrub(event);
        }}
      />
      <button
        type="button"
        className="chat-voice-pill-send"
        aria-label={attachOnly ? "Attach voice note" : "Send voice note"}
        title={attachOnly ? "Attach voice note" : "Send voice note"}
        onClick={onSend}
      >
        {attachOnly ? (
          <Check size={16} strokeWidth={2.4} aria-hidden="true" />
        ) : (
          <ArrowUp size={16} strokeWidth={2.4} aria-hidden="true" />
        )}
      </button>
    </div>
  );
}
