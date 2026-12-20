import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type PointerEvent } from "react";
import {
  autoUpdate,
  flip,
  FloatingFocusManager,
  FloatingPortal,
  offset,
  shift,
  useDismiss,
  useFloating,
  useInteractions,
  useRole,
} from "@floating-ui/react";
import { Check, Pause, Play } from "lucide-react";
import { haptics } from "../haptics.ts";
import type { ChatAttachment } from "./types.ts";
import { createStrataSeedFromWaveform, drawPreviewWaveform } from "./strata.ts";
import {
  claimVoicePlayback,
  decodeWaveform,
  formatVoiceDuration,
  releaseVoicePlayback,
  resampleWaveform,
  spokenDuration,
  transcriptView,
} from "./voice.ts";

/** Bars drawn before the waveform's width is measured (server render, first paint). */
export const VOICE_BARS = 40;
const SEEK_STEP_MS = 5_000;

/** A sent voice message: play/pause, a seekable waveform and its time, then the
 * transcript. Only one voice message plays at a time across the app. */
export function VoiceMessage({ attachment, onError }: { attachment: ChatAttachment; onError?: () => void }) {
  return (
    <div className="chat-voice-message">
      <VoicePlayer attachment={attachment} onError={onError} />
      <VoiceTranscript attachment={attachment} />
    </div>
  );
}

/** Playback speeds offered on voice messages; shared across players in this tab. */
export const PLAYBACK_SPEEDS = [0.5, 0.75, 1, 1.5, 2] as const;
export type PlaybackSpeed = (typeof PLAYBACK_SPEEDS)[number];
let preferredSpeed: PlaybackSpeed = 1;
const speedListeners = new Set<() => void>();
export function getPreferredSpeed(): PlaybackSpeed {
  return preferredSpeed;
}
export function setPreferredSpeed(next: PlaybackSpeed) {
  preferredSpeed = next;
  for (const listener of speedListeners) listener();
}

/** The player alone; `compact` is the staged chip's smaller version. */
export function VoicePlayer({
  attachment,
  onError,
  compact = false,
}: {
  attachment: Pick<ChatAttachment, "url" | "durationMs" | "waveform">;
  onError?: () => void;
  compact?: boolean;
}) {
  const audio = useRef<HTMLAudioElement>(null);
  const [playing, setPlaying] = useState(false);
  const [speed, setSpeed] = useState<(typeof PLAYBACK_SPEEDS)[number]>(() => preferredSpeed);
  const [position, setPosition] = useState(0);
  const positionRef = useRef(0);
  const [mediaDuration, setMediaDuration] = useState<number>();
  const pendingSeek = useRef<number>(undefined);
  const duration = attachment.durationMs || mediaDuration || 0;
  const waveform = useMemo(() => decodeWaveform(attachment.waveform), [attachment.waveform]);
  const peaks = useMemo(() => resampleWaveform(waveform, 56), [waveform]);
  const seed = useMemo(
    () => createStrataSeedFromWaveform(waveform ?? attachment.waveform),
    [waveform, attachment.waveform],
  );
  const wave = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const timeEl = useRef<HTMLSpanElement>(null);
  const currentPosition = playing ? positionRef.current : position;
  const progress = duration ? Math.min(1, currentPosition / duration) : 0;
  const started = playing || currentPosition > 0;
  positionRef.current = currentPosition;
  const canvasSizeRef = useRef({ w: 0, h: 0 });

  const paintWave = useCallback(
    (nextProgress: number) => {
      const canvas = canvasRef.current;
      if (!canvas) return;
      let { w, h } = canvasSizeRef.current;
      if (!w || !h) {
        w = canvas.clientWidth;
        h = canvas.clientHeight;
        canvasSizeRef.current = { w, h };
      }
      if (!w || !h) return;
      const dpr = Math.min(2, window.devicePixelRatio || 1);
      const cw = Math.round(w * dpr);
      const ch = Math.round(h * dpr);
      if (canvas.width !== cw || canvas.height !== ch) {
        canvas.width = cw;
        canvas.height = ch;
      }
      const ctx = canvas.getContext("2d");
      if (!ctx) return;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, w, h);
      drawPreviewWaveform(ctx, w, h, peaks, nextProgress, seed);
    },
    [peaks, seed],
  );

  useLayoutEffect(() => {
    const canvas = canvasRef.current;
    if (canvas) canvasSizeRef.current = { w: canvas.clientWidth, h: canvas.clientHeight };
    paintWave(progress);
    const element = wave.current;
    if (!element) return;
    const observer = new ResizeObserver(() => {
      if (canvasRef.current) {
        canvasSizeRef.current = { w: canvasRef.current.clientWidth, h: canvasRef.current.clientHeight };
      }
      const current = duration ? Math.min(1, positionRef.current / duration) : 0;
      paintWave(current);
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [paintWave, progress, duration]);

  useEffect(() => {
    if (!playing) return;
    let frame = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let lastTimeLabel = "";
    let lastSecond = -1;
    // About 30 draws a second, each on a frame: waking for every frame of a 120 Hz
    // display only to skip three of four would cost more than the drawing.
    const stopLoop = () => {
      cancelAnimationFrame(frame);
      frame = 0;
      clearTimeout(timer);
      timer = undefined;
    };
    const tick = () => {
      frame = 0;
      if (document.hidden) return;
      timer = setTimeout(() => {
        timer = undefined;
        if (!document.hidden) frame = requestAnimationFrame(tick);
      }, 32);
      const element = audio.current;
      if (!element) return;
      const ms = element.currentTime * 1_000;
      positionRef.current = ms;
      const nextProgress = duration ? Math.min(1, ms / duration) : 0;
      paintWave(nextProgress);
      const waveEl = wave.current;
      if (waveEl) {
        const second = Math.round(ms / 1_000);
        if (second !== lastSecond) {
          lastSecond = second;
          waveEl.setAttribute("aria-valuenow", String(second));
          waveEl.setAttribute("aria-valuetext", `${spokenDuration(ms)} of ${spokenDuration(duration)}`);
        }
      }
      if (timeEl.current) {
        const label = formatVoiceDuration(Math.max(0, duration - ms), "ceil");
        if (label !== lastTimeLabel) {
          lastTimeLabel = label;
          timeEl.current.textContent = label;
        }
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
  }, [playing, duration, paintWave]);
  useEffect(() => {
    const sync = () => {
      setSpeed(preferredSpeed);
      if (audio.current) audio.current.playbackRate = preferredSpeed;
    };
    speedListeners.add(sync);
    return () => {
      speedListeners.delete(sync);
    };
  }, []);
  useEffect(() => {
    const element = audio.current;
    return () => {
      if (!element) return;
      element.pause();
      releaseVoicePlayback(element);
    };
  }, []);

  const toggle = () => {
    const element = audio.current;
    if (!element) return;
    haptics.tap();
    if (!element.paused) {
      element.pause();
      return;
    }
    element.playbackRate = speed;
    claimVoicePlayback(element);
    void element.play().catch(() => setPlaying(false));
  };
  const seek = (ms: number) => {
    const element = audio.current;
    const target = Math.max(0, Math.min(duration, ms));
    positionRef.current = target;
    setPosition(target);
    if (!element) return;
    if (element.readyState >= HTMLMediaElement.HAVE_METADATA) element.currentTime = target / 1_000;
    else {
      pendingSeek.current = target;
      if (element.networkState === HTMLMediaElement.NETWORK_EMPTY) element.load();
    }
  };
  const seekToPointer = (event: PointerEvent<HTMLDivElement>) => {
    const bounds = event.currentTarget.getBoundingClientRect();
    if (!bounds.width || !duration) return;
    seek(((event.clientX - bounds.left) / bounds.width) * duration);
  };

  const total = formatVoiceDuration(duration);
  const time = started ? formatVoiceDuration(Math.max(0, duration - currentPosition), "ceil") : total;
  return (
    <div className="chat-voice" data-playing={playing || undefined} data-compact={compact || undefined}>
      <button
        type="button"
        className="chat-voice-play"
        aria-label={playing ? "Pause voice message" : "Play voice message"}
        onClick={toggle}
        disabled={!attachment.url}
      >
        {playing ? (
          <Pause size={16} fill="currentColor" aria-hidden="true" />
        ) : (
          <Play size={16} fill="currentColor" aria-hidden="true" />
        )}
      </button>
      <div
        ref={wave}
        className="chat-voice-wave"
        role="slider"
        tabIndex={0}
        aria-label="Voice message position"
        aria-valuemin={0}
        aria-valuemax={Math.round(duration / 1_000)}
        aria-valuenow={Math.round(currentPosition / 1_000)}
        aria-valuetext={`${spokenDuration(currentPosition)} of ${spokenDuration(duration)}`}
        data-flat={!waveform || undefined}
        onPointerDown={(event) => {
          if (!event.isPrimary || event.button !== 0) return;
          event.currentTarget.setPointerCapture(event.pointerId);
          seekToPointer(event);
        }}
        onPointerMove={(event) => {
          if (event.currentTarget.hasPointerCapture(event.pointerId)) seekToPointer(event);
        }}
        onKeyDown={(event) => {
          const step =
            event.key === "ArrowLeft" || event.key === "ArrowDown"
              ? -SEEK_STEP_MS
              : event.key === "ArrowRight" || event.key === "ArrowUp"
                ? SEEK_STEP_MS
                : undefined;
          if (step !== undefined) seek(positionRef.current + step);
          else if (event.key === "Home") seek(0);
          else if (event.key === "End") seek(duration);
          else if (event.key === " " || event.key === "Enter") toggle();
          else return;
          event.preventDefault();
        }}
      >
        <canvas ref={canvasRef} className="chat-voice-wave-canvas" aria-hidden="true" />
      </div>
      <span ref={timeEl} className="chat-voice-time" aria-hidden="true">
        {time}
      </span>
      {!compact && <VoiceSpeedSelector speed={speed} onSelect={setPreferredSpeed} />}
      <span className="sr-only">Voice message, {spokenDuration(duration)}</span>
      <audio
        ref={audio}
        preload={attachment.durationMs ? "none" : "metadata"}
        src={attachment.url}
        onPlay={() => {
          if (audio.current) audio.current.playbackRate = speed;
          setPlaying(true);
        }}
        onPause={() => {
          setPlaying(false);
          if (audio.current) {
            const ms = audio.current.currentTime * 1_000;
            positionRef.current = ms;
            setPosition(ms);
          }
        }}
        onEnded={() => {
          const element = audio.current;
          setPlaying(false);
          positionRef.current = 0;
          setPosition(0);
          if (element) {
            element.currentTime = 0;
            releaseVoicePlayback(element);
          }
        }}
        onLoadedMetadata={() => {
          const element = audio.current;
          if (!element) return;
          if (Number.isFinite(element.duration) && element.duration > 0) setMediaDuration(element.duration * 1_000);
          if (pendingSeek.current !== undefined) {
            element.currentTime = pendingSeek.current / 1_000;
            pendingSeek.current = undefined;
          }
        }}
        onError={onError}
      />
    </div>
  );
}

/** Popover menu for choosing a voice message playback speed directly. */
function VoiceSpeedSelector({ speed, onSelect }: { speed: PlaybackSpeed; onSelect: (speed: PlaybackSpeed) => void }) {
  const [open, setOpen] = useState(false);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const menuId = useId();
  const { refs, floatingStyles, context } = useFloating({
    open,
    onOpenChange: setOpen,
    placement: "bottom-end",
    strategy: "fixed",
    middleware: [offset(6), flip(), shift({ padding: 12 })],
    whileElementsMounted: autoUpdate,
  });
  const { getFloatingProps } = useInteractions([useDismiss(context), useRole(context, { role: "menu" })]);
  const selectedIndex = Math.max(0, PLAYBACK_SPEEDS.indexOf(speed));

  return (
    <>
      <button
        ref={(node) => {
          triggerRef.current = node;
          refs.setReference(node);
        }}
        type="button"
        className="chat-voice-speed"
        aria-label={`Playback speed ${speed}×`}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        title="Playback speed"
        onClick={() => {
          haptics.tap();
          setOpen((was) => !was);
        }}
      >
        {speed}×
      </button>
      {open && (
        <FloatingPortal root={triggerRef.current?.closest<HTMLElement>("dialog") ?? undefined}>
          <FloatingFocusManager context={context} initialFocus={selectedIndex} returnFocus={triggerRef}>
            <div
              id={menuId}
              ref={refs.setFloating}
              style={floatingStyles}
              className="chat-voice-speed-menu"
              aria-label="Playback speed"
              {...getFloatingProps({
                onKeyDown(event) {
                  const radios = Array.from(
                    event.currentTarget.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]'),
                  );
                  const current = radios.indexOf(document.activeElement as HTMLButtonElement);
                  const index =
                    event.key === "Home"
                      ? 0
                      : event.key === "End"
                        ? radios.length - 1
                        : event.key === "ArrowDown" || event.key === "ArrowRight"
                          ? (current + 1) % radios.length
                          : event.key === "ArrowUp" || event.key === "ArrowLeft"
                            ? (current - 1 + radios.length) % radios.length
                            : -1;
                  if (index >= 0) {
                    event.preventDefault();
                    radios[index]?.focus();
                  }
                },
              })}
            >
              {PLAYBACK_SPEEDS.map((option) => {
                const selected = option === speed;
                return (
                  <button
                    key={option}
                    type="button"
                    role="menuitemradio"
                    aria-checked={selected}
                    tabIndex={selected ? 0 : -1}
                    className="chat-voice-speed-option"
                    onClick={() => {
                      haptics.tap();
                      onSelect(option);
                      setOpen(false);
                    }}
                  >
                    <span className="chat-voice-speed-check" aria-hidden="true">
                      {selected && <Check size={13} strokeWidth={2.4} />}
                    </span>
                    <span>{option}×</span>
                  </button>
                );
              })}
            </div>
          </FloatingFocusManager>
        </FloatingPortal>
      )}
    </>
  );
}

/** Slack-style transcript: three lines, then View/Hide transcript. Pending shows
 * "Transcribing…"; failed, missing, unknown or empty transcripts show nothing. */
export function VoiceTranscript({ attachment }: { attachment: Pick<ChatAttachment, "transcript"> }) {
  const view = transcriptView(attachment);
  const root = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLParagraphElement>(null);
  const bodyId = useId();
  const [expanded, setExpanded] = useState(false);
  const [clamped, setClamped] = useState(false);
  const [arrived, setArrived] = useState(false);
  const previous = useRef(view.state);
  const text = view.state === "ready" ? view.text : "";
  useLayoutEffect(() => {
    // A transcript that lands while the reader watches the live end fades in;
    // anywhere else in history it simply appears.
    if (previous.current === "pending" && view.state === "ready") {
      const scroller = root.current?.closest<HTMLElement>(".chat-scroller, .chat-thread-messages");
      setArrived(!scroller || scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight <= 80);
    }
    previous.current = view.state;
  }, [view.state]);
  useLayoutEffect(() => {
    const element = body.current;
    if (!element || expanded) return;
    const measure = () => setClamped(element.scrollHeight > element.clientHeight + 1);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [text, expanded]);
  if (view.state === "none") return null;
  return (
    <div ref={root} className="chat-voice-transcript" data-arrive={arrived || undefined}>
      {view.state === "pending" ? (
        <p className="chat-voice-transcribing">Transcribing…</p>
      ) : (
        <>
          <p ref={body} id={bodyId} data-expanded={expanded || undefined}>
            {view.text}
          </p>
          {(clamped || expanded) && (
            <button
              type="button"
              aria-expanded={expanded}
              aria-controls={bodyId}
              onClick={() => setExpanded(!expanded)}
            >
              {expanded ? "Hide transcript" : "View transcript"}
            </button>
          )}
        </>
      )}
    </div>
  );
}
