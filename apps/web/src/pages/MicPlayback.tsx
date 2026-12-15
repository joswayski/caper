import { useEffect, useMemo, useRef, useState } from "react";
import { Mic, Play, RotateCcw, Square, Volume2 } from "lucide-react";
import Slider from "../components/Slider";
import { createStrataSeedFromWaveform, drawPreviewWaveform, StrataWave } from "../chat/strata";
import { DEFAULT_VOICE_PROCESSING_STRENGTH } from "../media/voice-processing";
import {
  decodeRecordedAudio,
  MAX_RECORDING_SECONDS,
  recordReceivedAudio,
  renderVoiceComparison,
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

function formatSeconds(seconds: number) {
  const whole = Math.max(0, Math.round(seconds));
  const mins = Math.floor(whole / 60);
  const secs = whole % 60;
  return `${mins}:${secs.toString().padStart(2, "0")}`;
}

function HiddenAudioPlayer({
  url,
  output,
  volume,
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
    const context = new AudioContext() as SinkAudioContext;
    const source = context.createMediaElementSource(element);
    const gain = context.createGain();
    source.connect(gain).connect(context.destination);
    contextRef.current = context;
    gainRef.current = gain;
    return () => {
      source.disconnect();
      gain.disconnect();
      contextRef.current = null;
      gainRef.current = null;
      void context.close();
    };
  }, []);

  useEffect(() => {
    if (gainRef.current) gainRef.current.gain.value = volume / 100;
    else if (ref.current) ref.current.volume = Math.min(volume / 100, 1);
  }, [volume, url]);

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
      if (el && !el.paused && Number.isFinite(el.duration) && el.duration > 0) {
        onTimeUpdateRef.current?.(el.currentTime, el.duration);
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
        }
      }}
      onEnded={onEnded}
      onError={onDeviceError}
      onTimeUpdate={(event) => {
        const el = event.currentTarget;
        if (Number.isFinite(el.duration) && el.duration > 0) {
          onTimeUpdate?.(el.currentTime, el.duration);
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
        {playing ? <Square size={14} aria-hidden="true" /> : <Volume2 size={14} aria-hidden="true" />}
        <span>{playing ? "Stop test" : "Test speakers"}</span>
      </button>
      {playing && (
        <HiddenAudioPlayer
          url="/audio/speaker-test.wav"
          output={output}
          volume={volume}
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
  canScrub,
  onScrub,
}: {
  recording: boolean;
  stream?: MediaStream;
  peaks?: number[];
  progress: number;
  canScrub: boolean;
  onScrub?(fraction: number): void;
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const draggingRef = useRef(false);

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
    const draw = (now: number) => {
      if (analyser && samples) {
        analyser.getFloatTimeDomainData(samples);
        let sum = 0;
        for (let i = 0; i < samples.length; i++) sum += samples[i] * samples[i];
        const rms = Math.sqrt(sum / samples.length);
        const db = rms > 1e-6 ? 20 * Math.log10(rms) : -50;
        const perceptual = Math.max(0, Math.min(1, (db + 50) / 50));
        wave.sample(perceptual);
      }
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
      wave.draw(ctx, w, h, now, reduced);
      ctx.restore();
      frame = requestAnimationFrame(draw);
    };
    frame = requestAnimationFrame(draw);
    return () => {
      cancelAnimationFrame(frame);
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
        drawPreviewWaveform(ctx, w, h, peaks, progress, seed);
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
  }, [recording, peaks, progress, seed]);

  const fractionFromEvent = (event: React.PointerEvent<HTMLCanvasElement>) => {
    const rect = event.currentTarget.getBoundingClientRect();
    if (rect.width <= 0) return 0;
    return Math.max(0, Math.min(1, (event.clientX - rect.left) / rect.width));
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
        if (!canScrub || !onScrub) return;
        draggingRef.current = true;
        event.currentTarget.setPointerCapture(event.pointerId);
        onScrub(fractionFromEvent(event));
      }}
      onPointerMove={(event) => {
        if (!draggingRef.current || !canScrub || !onScrub) return;
        onScrub(fractionFromEvent(event));
      }}
      onPointerUp={(event) => {
        if (!draggingRef.current) return;
        draggingRef.current = false;
        event.currentTarget.releasePointerCapture(event.pointerId);
      }}
      onPointerCancel={() => {
        draggingRef.current = false;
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
          const url = URL.createObjectURL(blob);
          urlsRef.current.natural = url;
          const decoded = await decodeRecordedAudio(blob);
          if (generation.current !== current) return;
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
            if (firstReady) {
              setMode("natural");
              setProgress(0);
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
  const duration = activeClip?.duration || elapsed;

  const switchMode = (next: SampleMode) => {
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
          <h4 id="mic-test-heading">Microphone check</h4>
          <p className="mic-test-copy">Only you can hear this. Compare Natural and Enhanced audio.</p>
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
          ) : hasClip ? (
            <span className="mic-clock-readout">
              {playing ? `${formatSeconds(progress * duration)} / ${formatSeconds(duration)}` : formatSeconds(duration)}
            </span>
          ) : null}
        </div>
      </div>

      <div className={`mic-studio-stage${recording && !finishing ? " is-recording" : ""}${hasClip ? " has-clip" : ""}`}>
        <UnifiedStrataCanvas
          recording={recording && !finishing}
          stream={stream}
          peaks={hasClip ? activeClip?.peaks : undefined}
          progress={playing ? progress : progress > 0 && progress < 1 ? progress : 0}
          canScrub={!recording && !finishing && Boolean(activeClip)}
          onScrub={(fraction) => {
            setProgress(fraction);
            setSeekTo({ fraction, seq: Date.now() });
            if (!playing) setPlaying(true);
          }}
        />
        {!recording && !hasClip && (
          <span className="mic-studio-placeholder">
            {preparing
              ? "Connecting to microphone…"
              : finishing
                ? "Finishing recording…"
                : "Press Mic test and speak a few words"}
          </span>
        )}
      </div>

      <div className="mic-studio-bar" aria-label={hasClip ? "Recorded samples" : undefined}>
        {hasClip && !recording ? (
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
                {playing ? <Square size={13} aria-hidden="true" /> : <Play size={14} aria-hidden="true" />}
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
                  <Square size={13} aria-hidden="true" />
                  <span>Stop recording</span>
                </>
              ) : (
                <>
                  <Mic size={14} aria-hidden="true" />
                  <span>Mic test</span>
                </>
              )}
            </button>
            <span className="mic-studio-hint">Up to {MAX_RECORDING_SECONDS}s</span>
          </>
        )}
      </div>

      {activeClip && (
        <HiddenAudioPlayer
          url={activeClip.url}
          output={output}
          volume={volume}
          playing={playing}
          seekTo={seekTo}
          onTimeUpdate={(currentTime, total) => {
            setProgress(total > 0 ? Math.min(1, currentTime / total) : 0);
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

      {activeClip?.silent && (
        <p className="call-error" role="alert">
          No audio detected. Check your microphone and try again.
        </p>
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
