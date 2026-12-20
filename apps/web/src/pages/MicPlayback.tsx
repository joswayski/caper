import { useEffect, useMemo, useRef, useState } from "react";
import { Mic, Play, RotateCcw, Volume2 } from "lucide-react";
import Slider from "../components/Slider";
import { createStrataSeedFromWaveform, drawPreviewWaveform, StrataWave } from "../chat/strata";
import { DEFAULT_VOICE_PROCESSING_STRENGTH } from "../media/voice-processing";
import {
  decodeRecordedAudio,
  MAX_RECORDING_SECONDS,
  perceptualOutputGain,
  recordReceivedAudio,
  renderVoiceComparison,
  SPEAKER_TEST_REFERENCE_GAIN,
  type DecodedRecording,
  type ReceivedRecording,
} from "../media/recording";

type SinkAudioContext = AudioContext & { sinkId: string | object; setSinkId(id: string): Promise<void> };
type SampleMode = "natural" | "enhanced";

interface Clip {
  url: string;
  silent: boolean;
  peaks: number[];
  duration: number;
}

/** Solid rounded stop glyph matching desktop & mobile media controls. */
function StopIcon({ size = 12 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 12 12" fill="currentColor" aria-hidden="true">
      <rect x="1.5" y="1.5" width="9" height="9" rx="2.6" />
    </svg>
  );
}

function formatSeconds(seconds: number) {
  const whole = Math.max(0, Math.round(seconds));
  const mins = Math.floor(whole / 60);
  const secs = whole % 60;
  return `${mins}:${secs.toString().padStart(2, "0")}`;
}

const audioGraphs = new WeakMap<HTMLAudioElement, { context: SinkAudioContext; gain: GainNode }>();

function HiddenAudioPlayer({
  url,
  output,
  volume,
  referenceGain = 1,
  playing,
  loop = false,
  seekTo,
  onTimeUpdate,
  onEnded,
  onDeviceError,
}: {
  url: string;
  output: string;
  volume: number;
  referenceGain?: number;
  playing: boolean;
  loop?: boolean;
  seekTo?: { fraction: number; seq: number };
  onTimeUpdate?(currentTime: number, duration: number): void;
  onEnded?(): void;
  onDeviceError(): void;
}) {
  const ref = useRef<HTMLAudioElement>(null);
  const contextRef = useRef<SinkAudioContext | null>(null);
  const gainRef = useRef<GainNode | null>(null);
  const pendingSeekRef = useRef<number | null>(null);
  const loadedUrlRef = useRef<string | null>(null);
  const playingRef = useRef(playing);
  playingRef.current = playing;
  const onTimeUpdateRef = useRef(onTimeUpdate);
  onTimeUpdateRef.current = onTimeUpdate;

  useEffect(() => {
    const element = ref.current;
    return () => {
      element?.pause();
    };
  }, []);

  useEffect(() => {
    const element = ref.current;
    if (!element || !("setSinkId" in AudioContext.prototype)) return;
    let graph = audioGraphs.get(element);
    if (!graph || graph.context.state === "closed") {
      const context = new AudioContext() as SinkAudioContext;
      const source = context.createMediaElementSource(element);
      const gain = context.createGain();
      source.connect(gain).connect(context.destination);
      graph = { context, gain };
      audioGraphs.set(element, graph);
    }
    const active = graph;
    active.gain.gain.value = perceptualOutputGain(volume) * referenceGain;
    contextRef.current = active.context;
    gainRef.current = active.gain;
    return () => {
      contextRef.current = null;
      gainRef.current = null;
      queueMicrotask(() => {
        if (!element.isConnected && audioGraphs.get(element) === active) {
          audioGraphs.delete(element);
          void active.context.close();
        }
      });
    };
  }, []);

  useEffect(() => {
    const gainValue = perceptualOutputGain(volume) * referenceGain;
    if (gainRef.current) gainRef.current.gain.value = gainValue;
    else if (ref.current) ref.current.volume = Math.max(0, Math.min(gainValue, 1));
  }, [volume, referenceGain, url]);

  const applySeek = (element: HTMLAudioElement, fraction: number) => {
    if (loadedUrlRef.current === url && Number.isFinite(element.duration) && element.duration > 0) {
      element.currentTime = Math.max(0, Math.min(element.duration - 0.01, fraction * element.duration));
      pendingSeekRef.current = null;
      return true;
    }
    return false;
  };

  useEffect(() => {
    const element = ref.current;
    if (!element || !seekTo) return;
    if (!applySeek(element, seekTo.fraction)) {
      pendingSeekRef.current = seekTo.fraction;
    }
  }, [seekTo, url]);

  useEffect(() => {
    if (!playing || !onTimeUpdateRef.current) return;
    let frame = 0;
    const tick = () => {
      const el = ref.current;
      if (
        el &&
        !el.paused &&
        !el.seeking &&
        pendingSeekRef.current === null &&
        Number.isFinite(el.duration) &&
        el.duration > 0
      ) {
        const latency = contextRef.current?.outputLatency ?? 0;
        const heard = Math.max(0, Math.min(el.duration, el.currentTime - latency));
        onTimeUpdateRef.current?.(heard, el.duration);
      }
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [playing, url]);

  useEffect(() => {
    const element = ref.current;
    if (!element) return;
    let current = true;
    const sync = async () => {
      if (!playing) {
        element.pause();
        return;
      }
      const setSinkId = (element as HTMLMediaElement & { setSinkId?: (id: string) => Promise<void> }).setSinkId?.bind(
        element,
      );
      try {
        if (contextRef.current) {
          if (contextRef.current.sinkId !== output) await contextRef.current.setSinkId(output);
          if (contextRef.current.state === "suspended") await contextRef.current.resume();
        } else if (setSinkId) {
          await setSinkId(output);
        }
      } catch {
        if (current) onDeviceError();
        return;
      }
      if (!current) return;
      // Wait for metadata before starting when a seek target is pending on a newly
      // switched source so playback starts at the sought spot instead of blipping at 0:00.
      if (pendingSeekRef.current !== null && loadedUrlRef.current !== url) {
        return;
      }
      void element.play().catch((error: unknown) => {
        const blocked = error instanceof DOMException && ["NotAllowedError", "AbortError"].includes(error.name);
        if (current && !blocked) onDeviceError();
      });
    };
    void sync();
    return () => {
      current = false;
    };
  }, [playing, url, output]);

  return (
    <audio
      ref={ref}
      hidden
      loop={loop}
      src={url}
      onLoadedMetadata={(event) => {
        loadedUrlRef.current = url;
        if (pendingSeekRef.current !== null) {
          applySeek(event.currentTarget, pendingSeekRef.current);
          if (playingRef.current) {
            void event.currentTarget.play().catch((error: unknown) => {
              const blocked = error instanceof DOMException && ["NotAllowedError", "AbortError"].includes(error.name);
              if (!blocked) onDeviceError();
            });
          }
        }
      }}
      onEnded={onEnded}
      onError={onDeviceError}
      onTimeUpdate={(event) => {
        const el = event.currentTarget;
        if (!el.seeking && pendingSeekRef.current === null && Number.isFinite(el.duration) && el.duration > 0) {
          const latency = contextRef.current?.outputLatency ?? 0;
          const heard = Math.max(0, Math.min(el.duration, el.currentTime - latency));
          onTimeUpdate?.(heard, el.duration);
        }
      }}
    />
  );
}

export function SpeakerTest({ output, volume }: { output: string; volume: number }) {
  const [playing, setPlaying] = useState(false);
  const [error, setError] = useState(false);
  return (
    <div className="speaker-test">
      <button
        type="button"
        className={`voice-button${playing ? " is-active" : ""}`}
        aria-pressed={playing}
        onClick={() => {
          setError(false);
          setPlaying(!playing);
        }}
      >
        {playing ? <StopIcon size={11} /> : <Volume2 size={14} aria-hidden="true" />}
        <span>{playing ? "Stop test" : "Test speakers"}</span>
      </button>
      {playing && (
        <HiddenAudioPlayer
          url="/audio/speaker-test.wav"
          output={output}
          volume={volume}
          referenceGain={SPEAKER_TEST_REFERENCE_GAIN}
          playing
          loop
          onDeviceError={() => {
            setPlaying(false);
            setError(true);
          }}
        />
      )}
      {error && (
        <p className="call-error" role="alert">
          Couldn’t play test audio. Check your output device and try again.
        </p>
      )}
    </div>
  );
}

/** Unified Multi-strata waveform canvas: live signal drift while recording,
 * scrubbable recorded contour during review and playback, and calm resting line while idle. */
function UnifiedStrataCanvas({
  recording,
  stream,
  peaks,
  progress,
  showPlayhead,
  canScrub,
  onScrubStart,
  onScrubMove,
  onScrubEnd,
}: {
  recording: boolean;
  stream?: MediaStream;
  peaks?: number[];
  progress: number;
  showPlayhead: boolean;
  canScrub: boolean;
  onScrubStart?(fraction: number): void;
  onScrubMove?(fraction: number): void;
  onScrubEnd?(fraction: number): void;
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const draggingRef = useRef(false);
  const lastFractionRef = useRef(0);

  const seed = useMemo(() => {
    if (!peaks || peaks.length === 0) return createStrataSeedFromWaveform(null);
    const bytes = new Uint8Array(peaks.length);
    for (let i = 0; i < peaks.length; i++) bytes[i] = Math.round(Math.max(0, Math.min(1, peaks[i])) * 255);
    return createStrataSeedFromWaveform(bytes);
  }, [peaks]);

  // Live Multi-strata Signal Drift animation while recording.
  useEffect(() => {
    if (!recording || !stream) return;
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const wave = new StrataWave("prismatic");
    const reduced = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
    let audioContext: AudioContext | undefined;
    let source: MediaStreamAudioSourceNode | undefined;
    let analyser: AnalyserNode | undefined;
    let samples: Float32Array<ArrayBuffer> | undefined;

    if (typeof AudioContext !== "undefined") {
      try {
        audioContext = new AudioContext();
        source = audioContext.createMediaStreamSource(stream);
        analyser = audioContext.createAnalyser();
        analyser.fftSize = 512;
        source.connect(analyser);
        samples = new Float32Array(analyser.fftSize);
        void audioContext.resume();
      } catch {
        audioContext = undefined;
      }
    }

    let frame = 0;
    let cachedW = canvas.clientWidth;
    let cachedH = canvas.clientHeight;
    const resizeObserver =
      typeof ResizeObserver !== "undefined"
        ? new ResizeObserver((entries) => {
            const rect = entries[entries.length - 1]?.contentRect;
            if (rect) {
              cachedW = rect.width;
              cachedH = rect.height;
            }
          })
        : undefined;
    resizeObserver?.observe(canvas);
    const draw = (now: number) => {
      frame = 0;
      if (document.hidden) return;
      if (analyser && samples) {
        analyser.getFloatTimeDomainData(samples);
        let sum = 0;
        for (let i = 0; i < samples.length; i++) sum += samples[i] * samples[i];
        const rms = Math.sqrt(sum / samples.length);
        const db = rms > 1e-6 ? 20 * Math.log10(rms) : -50;
        const perceptual = Math.max(0, Math.min(1, (db + 50) / 50));
        wave.sample(perceptual);
      }
      if (cachedW <= 0 || cachedH <= 0) {
        const rect = canvas.getBoundingClientRect();
        cachedW = rect.width;
        cachedH = rect.height;
      }
      const dpr = window.devicePixelRatio || 1;
      const w = Math.max(1, Math.round(cachedW));
      const h = Math.max(1, Math.round(cachedH));
      if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
        canvas.width = Math.round(w * dpr);
        canvas.height = Math.round(h * dpr);
      }
      ctx.save();
      ctx.scale(dpr, dpr);
      ctx.clearRect(0, 0, w, h);
      wave.draw(ctx, w, h, now, reduced);
      ctx.restore();
      frame = requestAnimationFrame(draw);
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
      resizeObserver?.disconnect();
      document.removeEventListener("visibilitychange", onVisibility);
      source?.disconnect();
      analyser?.disconnect();
      if (audioContext) void audioContext.close();
    };
  }, [recording, stream]);

  // Static / playback scrubbable preview waveform when not recording.
  useEffect(() => {
    if (recording) return;
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const render = () => {
      const rect = canvas.getBoundingClientRect();
      const dpr = window.devicePixelRatio || 1;
      const w = Math.max(1, Math.round(rect.width));
      const h = Math.max(1, Math.round(rect.height));
      if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
        canvas.width = Math.round(w * dpr);
        canvas.height = Math.round(h * dpr);
      }
      ctx.save();
      ctx.scale(dpr, dpr);
      ctx.clearRect(0, 0, w, h);
      if (peaks && peaks.length > 0) {
        drawPreviewWaveform(ctx, w, h, peaks, progress, seed, showPlayhead);
      } else {
        // Calm resting baseline matching the strata center axis.
        const mid = h / 2;
        const grad = ctx.createLinearGradient(0, 0, w, 0);
        grad.addColorStop(0, "rgba(130, 145, 165, 0)");
        grad.addColorStop(0.2, "rgba(130, 145, 165, 0.24)");
        grad.addColorStop(0.5, "rgba(119, 166, 89, 0.34)");
        grad.addColorStop(0.8, "rgba(130, 145, 165, 0.24)");
        grad.addColorStop(1, "rgba(130, 145, 165, 0)");
        ctx.strokeStyle = grad;
        ctx.lineWidth = 1.5;
        ctx.beginPath();
        ctx.moveTo(0, mid);
        ctx.lineTo(w, mid);
        ctx.stroke();
      }
      ctx.restore();
    };

    render();
    const observer = typeof ResizeObserver !== "undefined" ? new ResizeObserver(render) : undefined;
    observer?.observe(canvas);
    return () => observer?.disconnect();
  }, [recording, peaks, progress, seed, showPlayhead]);

  const fractionFromEvent = (event: React.PointerEvent<HTMLCanvasElement>) => {
    const rect = event.currentTarget.getBoundingClientRect();
    if (rect.width <= 0) return 0;
    return Math.max(0, Math.min(0.99, (event.clientX - rect.left) / rect.width));
  };

  return (
    <canvas
      ref={canvasRef}
      className={`mic-strata-canvas${canScrub ? " is-scrubbable" : ""}`}
      aria-label={
        recording
          ? "Live microphone waveform"
          : peaks && peaks.length > 0
            ? "Recorded audio waveform"
            : "Microphone waveform idle"
      }
      onPointerDown={(event) => {
        if (!canScrub) return;
        draggingRef.current = true;
        event.currentTarget.setPointerCapture(event.pointerId);
        const fraction = fractionFromEvent(event);
        lastFractionRef.current = fraction;
        onScrubStart?.(fraction);
      }}
      onPointerMove={(event) => {
        if (!draggingRef.current || !canScrub) return;
        const fraction = fractionFromEvent(event);
        lastFractionRef.current = fraction;
        onScrubMove?.(fraction);
      }}
      onPointerUp={(event) => {
        if (!draggingRef.current) return;
        draggingRef.current = false;
        event.currentTarget.releasePointerCapture(event.pointerId);
        const fraction = fractionFromEvent(event);
        lastFractionRef.current = fraction;
        onScrubEnd?.(fraction);
      }}
      onPointerCancel={() => {
        if (!draggingRef.current) return;
        draggingRef.current = false;
        onScrubEnd?.(lastFractionRef.current);
      }}
    />
  );
}

export default function MicPlayback({
  stream,
  preparing = false,
  onRequestMonitor,
  output,
  volume = 100,
  processingStrength,
  onProcessingStrengthChange,
}: {
  stream?: MediaStream;
  preparing?: boolean;
  onRequestMonitor?(): void;
  output: string;
  volume?: number;
  processingStrength: number;
  onProcessingStrengthChange(strength: number): void;
}) {
  const urlsRef = useRef<{ natural?: string; enhanced?: string }>({});
  const sessionRef = useRef<ReceivedRecording | undefined>(undefined);
  const generation = useRef(0);
  const pendingStartRef = useRef(false);
  const wasPreparingRef = useRef(false);
  const [recording, setRecording] = useState(false);
  const [finishing, setFinishing] = useState(false);
  const [elapsed, setElapsed] = useState(0);
  const [decodedRecording, setDecodedRecording] = useState<DecodedRecording>();
  const [clips, setClips] = useState<{ natural?: Clip; enhanced?: Clip }>({});
  const [mode, setMode] = useState<SampleMode>("natural");
  const [playing, setPlaying] = useState(false);
  const [scrubbing, setScrubbing] = useState(false);
  const [progress, setProgress] = useState(0);
  const [seekTo, setSeekTo] = useState<{ fraction: number; seq: number }>();
  const [autoChainPending, setAutoChainPending] = useState(false);
  const [error, setError] = useState<string>();
  const [deviceError, setDeviceError] = useState(false);

  const discardAll = () => {
    generation.current++;
    sessionRef.current?.cancel();
    sessionRef.current = undefined;
    Object.values(urlsRef.current).forEach((url) => {
      if (url) URL.revokeObjectURL(url);
    });
    urlsRef.current = {};
    setRecording(false);
    setFinishing(false);
    setDecodedRecording(undefined);
    setClips({});
    setPlaying(false);
    setScrubbing(false);
    setProgress(0);
    setAutoChainPending(false);
    setError(undefined);
    setDeviceError(false);
  };

  const beginRecordingWithStream = (activeStream: MediaStream) => {
    generation.current++;
    sessionRef.current?.cancel();
    sessionRef.current = undefined;
    Object.values(urlsRef.current).forEach((url) => {
      if (url) URL.revokeObjectURL(url);
    });
    urlsRef.current = {};
    setFinishing(false);
    setDecodedRecording(undefined);
    setClips({});
    setMode("natural");
    setPlaying(false);
    setScrubbing(false);
    setProgress(0);
    setAutoChainPending(true);
    setError(undefined);
    setDeviceError(false);
    setElapsed(0);
    const current = generation.current;
    try {
      const session = recordReceivedAudio(activeStream);
      sessionRef.current = session;
      setRecording(true);
      void session.result
        .then(async (blob) => {
          if (generation.current !== current) return;
          sessionRef.current = undefined;
          setRecording(false);
          const decoded = await decodeRecordedAudio(blob);
          if (generation.current !== current) return;
          const url = URL.createObjectURL(decoded.naturalWave);
          urlsRef.current.natural = url;
          setFinishing(false);
          setClips({
            natural: {
              url,
              silent: !decoded.hasSignal,
              peaks: decoded.naturalPeaks,
              duration: decoded.duration,
            },
          });
          setDecodedRecording(decoded);
        })
        .catch((reason) => {
          if (generation.current !== current) return;
          sessionRef.current = undefined;
          setRecording(false);
          setFinishing(false);
          setError(reason instanceof Error ? reason.message : "Audio recording failed.");
        });
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Audio recording failed.");
    }
  };

  const handleStopRecording = () => {
    if (!recording || finishing) return;
    setFinishing(true);
    sessionRef.current?.finish();
  };

  const handleRecordClick = () => {
    if (recording) {
      handleStopRecording();
      return;
    }
    if (!stream) {
      pendingStartRef.current = true;
      setError(undefined);
      onRequestMonitor?.();
      return;
    }
    beginRecordingWithStream(stream);
  };

  useEffect(() => {
    if (stream && pendingStartRef.current) {
      pendingStartRef.current = false;
      beginRecordingWithStream(stream);
    } else if (wasPreparingRef.current && !preparing && !stream && pendingStartRef.current) {
      pendingStartRef.current = false;
    }
    wasPreparingRef.current = Boolean(preparing);
  }, [stream, preparing]);

  useEffect(() => {
    return () => discardAll();
  }, [stream]);

  useEffect(() => {
    setDeviceError(false);
  }, [output]);

  useEffect(() => {
    if (!decodedRecording) return;
    if (!decodedRecording.hasSignal) {
      setPlaying(false);
      setAutoChainPending(false);
      return;
    }
    const current = ++generation.current;
    const firstReady = !urlsRef.current.enhanced;
    setError(undefined);
    const timer = window.setTimeout(
      () => {
        void renderVoiceComparison(decodedRecording, processingStrength)
          .then(({ processed, hasSignal, naturalPeaks, processedPeaks, duration }) => {
            if (generation.current !== current) return;
            const previous = urlsRef.current.enhanced;
            const url = URL.createObjectURL(processed);
            urlsRef.current.enhanced = url;
            setClips((existing) => ({
              natural: existing.natural
                ? { ...existing.natural, silent: !hasSignal, peaks: naturalPeaks, duration }
                : undefined,
              enhanced: { url, silent: !hasSignal, peaks: processedPeaks, duration },
            }));
            if (previous) URL.revokeObjectURL(previous);
            if (!hasSignal) {
              setPlaying(false);
              setAutoChainPending(false);
              return;
            }
            if (firstReady) {
              setMode("natural");
              setProgress(0);
              setSeekTo({ fraction: 0, seq: Date.now() });
              setPlaying(true);
            } else {
              // Re-processed from cached AudioBuffer after adjusting Voice enhancement.
              setMode("enhanced");
              setProgress(0);
              setSeekTo({ fraction: 0, seq: Date.now() });
              setPlaying(true);
            }
          })
          .catch((reason) => {
            if (generation.current !== current) return;
            setError(reason instanceof Error ? reason.message : "Couldn’t prepare voice comparison.");
          });
      },
      firstReady ? 0 : 60,
    );
    return () => window.clearTimeout(timer);
  }, [processingStrength, decodedRecording]);

  useEffect(() => {
    if (!recording || finishing) return;
    const started = performance.now();
    const timer = window.setInterval(
      () => setElapsed(Math.min(MAX_RECORDING_SECONDS, (performance.now() - started) / 1_000)),
      100,
    );
    return () => window.clearInterval(timer);
  }, [recording, finishing]);

  const activeClip = mode === "enhanced" ? (clips.enhanced ?? clips.natural) : (clips.natural ?? clips.enhanced);
  const hasClip = Boolean(clips.natural || clips.enhanced);
  const isSilent = Boolean(activeClip?.silent);
  const hasPlayableClip = hasClip && !isSilent;
  const duration = activeClip?.duration || elapsed;

  const switchMode = (next: SampleMode) => {
    if (!hasPlayableClip) return;
    if (next === "enhanced" && !clips.enhanced) return;
    if (next === "natural" && !clips.natural) return;
    setAutoChainPending(false);
    const resumeAt = playing && progress < 0.98 ? progress : 0;
    setMode(next);
    setProgress(resumeAt);
    setSeekTo({ fraction: resumeAt, seq: Date.now() });
    setPlaying(true);
  };

  return (
    <section className="mic-test-card" aria-labelledby="mic-test-heading">
      <div className="mic-test-heading">
        <div>
          <h4 id="mic-test-heading">Sound check</h4>
          <p className="mic-test-copy">
            Only you can hear this. Test your speakers or compare Natural and Enhanced mic audio.
          </p>
        </div>
        <div className="mic-test-clock-slot">
          {recording && !finishing ? (
            <p className="recording-clock" role="status">
              <i aria-hidden="true" />
              {elapsed.toFixed(1)}s
            </p>
          ) : finishing ? (
            <span className="mic-clock-readout" role="status">
              Finishing…
            </span>
          ) : hasPlayableClip ? (
            <span className="mic-clock-readout">
              {playing || scrubbing
                ? `${formatSeconds(progress * duration)} / ${formatSeconds(duration)}`
                : formatSeconds(duration)}
            </span>
          ) : null}
        </div>
      </div>

      <div
        className={`mic-studio-stage${recording && !finishing ? " is-recording" : ""}${hasPlayableClip ? " has-clip" : ""}`}
      >
        <UnifiedStrataCanvas
          recording={recording && !finishing}
          stream={stream}
          peaks={hasPlayableClip ? activeClip?.peaks : undefined}
          progress={playing || scrubbing ? progress : progress > 0 && progress < 1 ? progress : 0}
          showPlayhead={hasPlayableClip && (playing || scrubbing)}
          canScrub={!recording && !finishing && hasPlayableClip}
          onScrubStart={(fraction) => {
            setAutoChainPending(false);
            setScrubbing(true);
            setPlaying(false);
            setProgress(fraction);
          }}
          onScrubMove={(fraction) => {
            setProgress(fraction);
          }}
          onScrubEnd={(fraction) => {
            setScrubbing(false);
            setProgress(fraction);
            setSeekTo({ fraction, seq: Date.now() });
            setPlaying(true);
          }}
        />
        {!recording && !hasPlayableClip && (
          <span
            className={`mic-studio-placeholder${isSilent ? " is-error" : ""}`}
            role={isSilent ? "alert" : undefined}
          >
            {preparing
              ? "Connecting to microphone…"
              : finishing
                ? "Finishing recording…"
                : isSilent
                  ? "No audio detected. Check your microphone and try again."
                  : "Press Test microphone and speak a few words"}
          </span>
        )}
      </div>

      <div className="mic-studio-bar" aria-label={hasPlayableClip ? "Recorded samples" : undefined}>
        {hasPlayableClip && !recording ? (
          <>
            <div className="mic-playback-transport">
              <button
                type="button"
                className="mic-play-toggle"
                aria-label={playing ? `Stop ${mode} sample` : `Play ${mode} sample`}
                disabled={!activeClip}
                onClick={() => {
                  setAutoChainPending(false);
                  if (playing) {
                    setPlaying(false);
                  } else {
                    if (progress >= 0.99) {
                      setProgress(0);
                      setSeekTo({ fraction: 0, seq: Date.now() });
                    }
                    setPlaying(true);
                  }
                }}
              >
                {playing ? <StopIcon size={13} /> : <Play size={14} fill="currentColor" aria-hidden="true" />}
              </button>
              <button
                type="button"
                className="mic-again-button"
                disabled={preparing || finishing}
                onClick={handleRecordClick}
              >
                <RotateCcw size={13} aria-hidden="true" />
                <span>Record again</span>
              </button>
              <SpeakerTest output={output} volume={volume} />
            </div>

            <div className="mic-mode-switch" role="group" aria-label="Playback version">
              <button
                type="button"
                className={mode === "natural" ? "is-selected" : undefined}
                aria-pressed={mode === "natural"}
                disabled={!clips.natural}
                onClick={() => switchMode("natural")}
              >
                Natural
              </button>
              <button
                type="button"
                className={mode === "enhanced" ? "is-selected" : undefined}
                aria-pressed={mode === "enhanced"}
                disabled={!clips.enhanced}
                onClick={() => switchMode("enhanced")}
              >
                Enhanced
              </button>
            </div>
          </>
        ) : (
          <>
            <div className="mic-test-actions">
              <button
                type="button"
                className={`mic-test-button${recording && !finishing ? " is-recording" : ""}`}
                disabled={preparing || finishing}
                onClick={handleRecordClick}
              >
                {preparing ? (
                  <span>Connecting…</span>
                ) : finishing ? (
                  <span>Finishing…</span>
                ) : recording ? (
                  <>
                    <StopIcon size={11} />
                    <span>Stop recording</span>
                  </>
                ) : isSilent ? (
                  <>
                    <RotateCcw size={13} aria-hidden="true" />
                    <span>Record again</span>
                  </>
                ) : (
                  <>
                    <Mic size={14} aria-hidden="true" />
                    <span>Test microphone</span>
                  </>
                )}
              </button>
              <SpeakerTest output={output} volume={volume} />
            </div>
            <span className="mic-studio-hint">Up to {MAX_RECORDING_SECONDS}s</span>
          </>
        )}
      </div>

      {hasPlayableClip && activeClip && (
        <HiddenAudioPlayer
          url={activeClip.url}
          output={output}
          volume={volume}
          playing={playing && !scrubbing}
          seekTo={seekTo}
          onTimeUpdate={(currentTime, total) => {
            if (!scrubbing) {
              setProgress(total > 0 ? Math.min(1, currentTime / total) : 0);
            }
          }}
          onEnded={() => {
            if (autoChainPending && mode === "natural" && clips.enhanced) {
              setAutoChainPending(false);
              setMode("enhanced");
              setProgress(0);
              setSeekTo({ fraction: 0, seq: Date.now() });
              setPlaying(true);
            } else {
              setAutoChainPending(false);
              setPlaying(false);
              setProgress(0);
            }
          }}
          onDeviceError={() => {
            setPlaying(false);
            setDeviceError(true);
          }}
        />
      )}

      {error && (
        <p className="call-error" role="alert">
          {error}
        </p>
      )}
      {deviceError && (
        <p className="call-error" role="alert">
          Audio output unavailable. Choose another device.
        </p>
      )}

      <div className="voice-processing-control">
        <div className="voice-processing-heading">
          <span>Voice enhancement</span>
          <output>{processingStrength}%</output>
        </div>
        <p className="voice-processing-copy">Cuts low rumble, evens out volume, and boosts vocal clarity.</p>
        <Slider
          label="Voice processing"
          value={processingStrength}
          defaultValue={DEFAULT_VOICE_PROCESSING_STRENGTH}
          disabled={recording}
          onChange={onProcessingStrengthChange}
        />
        <div className="voice-processing-scale">
          <small>Natural</small>
          <small>Enhanced</small>
        </div>
      </div>
    </section>
  );
}
