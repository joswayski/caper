import { useEffect, useRef, useState } from "react";
import Slider from "../components/Slider";
import { DEFAULT_VOICE_PROCESSING_STRENGTH } from "../media/voice-processing";
import {
  createVoiceComparison,
  MAX_RECORDING_SECONDS,
  recordReceivedAudio,
  type ReceivedRecording,
} from "../media/recording";

const INPUT_METER_SEGMENTS = 40;

function InputMeter({ active, stream }: { active: boolean; stream: MediaStream }) {
  const [levels, setLevels] = useState<number[]>(() => Array(INPUT_METER_SEGMENTS).fill(0));

  useEffect(() => {
    if (!active || typeof AudioContext === "undefined") {
      setLevels(Array(INPUT_METER_SEGMENTS).fill(0));
      return;
    }
    const context = new AudioContext();
    const source = context.createMediaStreamSource(stream);
    const analyser = context.createAnalyser();
    analyser.fftSize = 256;
    source.connect(analyser);
    const samples = new Uint8Array(analyser.fftSize);
    let frame = 0;
    let lastUpdate = 0;
    const read = (now: number) => {
      if (!document.hidden && now - lastUpdate > 80) {
        analyser.getByteTimeDomainData(samples);
        const rms = Math.sqrt(samples.reduce((sum, sample) => sum + ((sample - 128) / 128) ** 2, 0) / samples.length);
        // Browser microphone samples are quiet for normal speaking. Scale the
        // display independently from the recorded signal so speech is legible.
        setLevels((history) => [...history.slice(1), Math.min(1, Math.sqrt(rms) * 2.5)]);
        lastUpdate = now;
      }
      frame = requestAnimationFrame(read);
    };
    void context.resume();
    frame = requestAnimationFrame(read);
    return () => {
      cancelAnimationFrame(frame);
      source.disconnect();
      analyser.disconnect();
      void context.close();
    };
  }, [active, stream]);

  return (
    <div className="mic-meter" aria-label={active ? "Received microphone level" : "Microphone level inactive"}>
      {levels.map((level, index) => (
        <i
          key={index}
          aria-hidden="true"
          className={active ? "lit" : ""}
          style={{ height: `${3 + Math.round(level * 8) * 4}px` }}
        />
      ))}
    </div>
  );
}

type SinkAudioContext = AudioContext & { sinkId: string | object; setSinkId(id: string): Promise<void> };

interface Clip {
  url: string;
  silent: boolean;
}

function RecordingPlayback({
  clip,
  label,
  output,
  volume,
  autoPlay,
  manualPlayback = false,
  loop = false,
  onEnded,
  onPlay,
  onAudioElement,
  onDeviceError,
}: {
  clip: Clip;
  label: string;
  output: string;
  volume: number;
  autoPlay: boolean;
  /** Visible controls can start the sample when the browser blocks autoplay. */
  manualPlayback?: boolean;
  loop?: boolean;
  onEnded?(): void;
  onPlay?(): void;
  onAudioElement?(element: HTMLAudioElement | null): void;
  onDeviceError(): void;
}) {
  const ref = useRef<HTMLAudioElement>(null);
  const contextRef = useRef<SinkAudioContext | null>(null);
  const gainRef = useRef<GainNode | null>(null);
  useEffect(() => {
    const element = ref.current;
    return () => {
      element?.pause();
    };
  }, []);
  useEffect(() => {
    const element = ref.current;
    // Keep native playback (and its device picker) on browsers without
    // AudioContext output selection. Native volume is limited to 100%.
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
  }, [volume, clip.url]);
  useEffect(() => {
    const element = ref.current;
    if (!element) return;
    let current = true;
    const prepare = async () => {
      const setSinkId = (element as HTMLMediaElement & { setSinkId?: (id: string) => Promise<void> }).setSinkId?.bind(
        element,
      );
      try {
        // Re-selecting the current sink can leave Chromium's context suspended
        // (playback stalls at 0:00), so only switch when the output differs.
        if (contextRef.current) {
          if (contextRef.current.sinkId !== output) await contextRef.current.setSinkId(output);
        } else if (setSinkId) await setSinkId(output);
      } catch {
        if (current) onDeviceError();
        return;
      }
      if (current && autoPlay)
        void element.play().catch((error: unknown) => {
          // Blocked or interrupted autoplay is not an output failure when people can press play.
          const blocked = error instanceof DOMException && ["NotAllowedError", "AbortError"].includes(error.name);
          if (current && !(manualPlayback && blocked)) onDeviceError();
        });
    };
    void prepare();
    return () => {
      current = false;
    };
  }, [autoPlay, clip.url, output]);
  return (
    <audio
      ref={(element) => {
        ref.current = element;
        onAudioElement?.(element);
      }}
      aria-label={`${label} audio sample`}
      controls
      loop={loop}
      src={clip.url}
      onEnded={onEnded}
      onError={onDeviceError}
      onPlay={() => {
        void contextRef.current?.resume();
        onPlay?.();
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
        className="voice-button"
        aria-pressed={playing}
        onClick={() => {
          setError(false);
          setPlaying(!playing);
        }}
      >
        {playing ? "Stop speaker test" : "Test speakers"}
      </button>
      {playing && (
        <span hidden>
          <RecordingPlayback
            clip={{ url: "/audio/speaker-test.wav", silent: false }}
            label="Speaker test"
            output={output}
            volume={volume}
            autoPlay
            loop
            onDeviceError={() => {
              setPlaying(false);
              setError(true);
            }}
          />
        </span>
      )}
      {error && (
        <p className="call-error" role="alert">
          Couldn’t play test audio. Check your output device and try again.
        </p>
      )}
    </div>
  );
}

export default function MicPlayback({
  stream,
  output,
  volume = 100,
  processingStrength,
  onProcessingStrengthChange,
}: {
  stream: MediaStream;
  output: string;
  volume?: number;
  processingStrength: number;
  onProcessingStrengthChange(strength: number): void;
}) {
  const urlsRef = useRef<{ natural?: string; processed?: string }>({});
  const playbackRefs = useRef<{ natural?: HTMLAudioElement; processed?: HTMLAudioElement }>({});
  const sessionRef = useRef<ReceivedRecording | undefined>(undefined);
  const generation = useRef(0);
  const [recording, setRecording] = useState(false);
  const [processing, setProcessing] = useState(false);
  const [elapsed, setElapsed] = useState(0);
  const [recordedBlob, setRecordedBlob] = useState<Blob>();
  const [clips, setClips] = useState<{ natural?: Clip; processed?: Clip }>({});
  const [naturalPlaybackEnded, setNaturalPlaybackEnded] = useState(false);
  const [error, setError] = useState<string>();
  const [deviceError, setDeviceError] = useState(false);

  const pauseSample = (sample: "natural" | "processed") => playbackRefs.current[sample]?.pause();

  const discardAll = () => {
    generation.current++;
    sessionRef.current?.cancel();
    sessionRef.current = undefined;
    Object.values(urlsRef.current).forEach((url) => {
      if (url) URL.revokeObjectURL(url);
    });
    urlsRef.current = {};
    setRecording(false);
    setProcessing(false);
    setRecordedBlob(undefined);
    setClips({});
    setNaturalPlaybackEnded(false);
    setError(undefined);
    setDeviceError(false);
  };

  const startRecording = () => {
    generation.current++;
    sessionRef.current?.cancel();
    sessionRef.current = undefined;
    Object.values(urlsRef.current).forEach((url) => {
      if (url) URL.revokeObjectURL(url);
    });
    urlsRef.current = {};
    setRecordedBlob(undefined);
    setClips({});
    setNaturalPlaybackEnded(false);
    setError(undefined);
    setDeviceError(false);
    setElapsed(0);
    const current = generation.current;
    try {
      const session = recordReceivedAudio(stream);
      sessionRef.current = session;
      setRecording(true);
      void session.result
        .then(async (blob) => {
          if (generation.current !== current) return;
          sessionRef.current = undefined;
          setRecording(false);
          const url = URL.createObjectURL(blob);
          urlsRef.current.natural = url;
          setClips({ natural: { url, silent: false } });
          setRecordedBlob(blob);
        })
        .catch((reason) => {
          if (generation.current !== current) return;
          sessionRef.current = undefined;
          setRecording(false);
          setError(reason instanceof Error ? reason.message : "Audio recording failed.");
        });
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Audio recording failed.");
    }
  };

  useEffect(() => {
    // Reconnects and device changes must never start a new recording implicitly.
    return () => discardAll();
  }, [stream]);
  useEffect(() => {
    // A newly chosen output gets a fresh attempt; playback reports again if it also fails.
    setDeviceError(false);
  }, [output]);
  useEffect(() => {
    if (!recordedBlob) return;
    const current = ++generation.current;
    const previous = urlsRef.current.processed;
    if (previous) URL.revokeObjectURL(previous);
    delete urlsRef.current.processed;
    setClips((existing) => ({ natural: existing.natural }));
    setProcessing(true);
    setError(undefined);
    const timer = window.setTimeout(() => {
      void createVoiceComparison(recordedBlob, processingStrength)
        .then(({ processed, hasSignal }) => {
          if (generation.current !== current) return;
          const url = URL.createObjectURL(processed);
          urlsRef.current.processed = url;
          setClips((existing) => ({
            natural: existing.natural && { ...existing.natural, silent: !hasSignal },
            processed: { url, silent: !hasSignal },
          }));
          setProcessing(false);
        })
        .catch((reason) => {
          if (generation.current !== current) return;
          setProcessing(false);
          setError(reason instanceof Error ? reason.message : "Couldn’t prepare voice comparison.");
        });
    }, 120);
    return () => window.clearTimeout(timer);
  }, [processingStrength, recordedBlob]);
  useEffect(() => {
    if (!recording) return;
    const started = performance.now();
    const timer = window.setInterval(
      () => setElapsed(Math.min(MAX_RECORDING_SECONDS, (performance.now() - started) / 1_000)),
      100,
    );
    return () => window.clearInterval(timer);
  }, [recording]);
  return (
    <section className="mic-test-card" aria-labelledby="mic-test-heading">
      <div className="mic-test-heading">
        <div>
          <h3 id="mic-test-heading">{recording ? "Recording…" : "Test your microphone"}</h3>
        </div>
        {recording && (
          <p className="recording-clock">
            <i aria-hidden="true" />
            {elapsed.toFixed(1)}s
          </p>
        )}
      </div>
      <p className="mic-test-copy">Record a short clip to compare natural and enhanced audio.</p>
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
        <div>
          <small>Natural</small>
          <small>Enhanced</small>
        </div>
      </div>
      <div className="mic-test-action-row">
        {!recording && (
          <button type="button" className="mic-test-button" disabled={processing} onClick={startRecording}>
            {processing ? "Preparing…" : "Test microphone"}
          </button>
        )}
        {recording && (
          <button type="button" className="mic-test-button" onClick={() => sessionRef.current?.finish()}>
            Stop recording
          </button>
        )}
        <div className="mic-level">
          <div className="mic-meter-label">
            <span>Input level</span>
          </div>
          <InputMeter active={recording} stream={stream} />
        </div>
      </div>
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
      {(clips.natural || clips.processed) && (
        <div className="mic-comparison" aria-label="Recorded samples">
          <article>
            <div>
              <strong>Natural</strong>
            </div>
            {clips.natural ? (
              <>
                <RecordingPlayback
                  clip={clips.natural}
                  label="Natural"
                  output={output}
                  volume={volume}
                  autoPlay
                  manualPlayback
                  onEnded={() => setNaturalPlaybackEnded(true)}
                  onPlay={() => pauseSample("processed")}
                  onAudioElement={(element) => {
                    playbackRefs.current.natural = element ?? undefined;
                  }}
                  onDeviceError={() => setDeviceError(true)}
                />
                {clips.natural.silent && <p role="alert">No audio detected. Check your microphone and try again.</p>}
              </>
            ) : (
              <p>Record to listen back.</p>
            )}
          </article>
          <article className={clips.processed ? "latest" : undefined}>
            <div>
              <strong>Enhanced</strong>
            </div>
            {clips.processed ? (
              <>
                <RecordingPlayback
                  clip={clips.processed}
                  label="Enhanced"
                  output={output}
                  volume={volume}
                  autoPlay={naturalPlaybackEnded}
                  manualPlayback
                  onPlay={() => pauseSample("natural")}
                  onAudioElement={(element) => {
                    playbackRefs.current.processed = element ?? undefined;
                  }}
                  onDeviceError={() => setDeviceError(true)}
                />
              </>
            ) : (
              <p>{processing ? "Preparing…" : "Record to compare."}</p>
            )}
          </article>
        </div>
      )}
    </section>
  );
}
