import { loadAudioWorkletModule } from "./audio-context.ts";
import { NoiseAssets } from "./noise-assets.ts";
import { DpdfnetPreparation } from "./dpdfnet-preparation.ts";
import { beginCapture } from "../audio/session.ts";
import {
  clampVoiceProcessingStrength,
  connectVoiceProcessing,
  createVoiceProcessingNodes,
  DEFAULT_VOICE_PROCESSING_STRENGTH,
  disconnectVoiceProcessing,
  setVoiceProcessingStrength,
  type VoiceProcessingNodes,
} from "./voice-processing.ts";

export type NoiseSuppression =
  | "deepfilter"
  | "deepfilter-gentle"
  | "deepfilter-strong"
  | "rnnoise"
  | "dpdfnet8"
  | "browser"
  | "off";
export type AudioSetup = "speakers" | "headphones";
export interface Microphone {
  track: MediaStreamTrack;
  naturalTrack: MediaStreamTrack;
  status: string;
  /** The input device went away (unplugged or revoked), not a local stop. */
  lost: boolean;
  /** Startup split: hardware open vs. audio processing ready (ms). */
  startup: { deviceMs: number; processingMs: number; interim: boolean };
  diagnostics(): object;
  setInputVolume(volume: number): void;
  setVoiceProcessingStrength(strength: number): void;
  pause(): Promise<void>;
  resume(): Promise<void>;
  stop(): void;
}

/**
 * iPhone and iPad, where every browser (Brave and Chrome included) is WebKit.
 * iPadOS reports itself as a Mac, so a touch-capable "Mac" counts too.
 */
export function appleMobileWebKit(
  nav: Pick<Navigator, "userAgent" | "platform" | "maxTouchPoints"> | undefined = globalThis.navigator,
) {
  if (!nav) return false;
  return /\b(iPhone|iPad|iPod)\b/.test(nav.userAgent ?? "") || (nav.platform === "MacIntel" && nav.maxTouchPoints > 1);
}

/** The rate iOS gives a default context: its current audio route's rate. */
function audioRouteSampleRate() {
  try {
    const probe = new AudioContext();
    const rate = probe.sampleRate;
    void probe.close().catch(() => undefined);
    return rate;
  } catch {
    return undefined;
  }
}

/** Owns both hardware capture and the processed track; never sends PCM over IPC. */
export async function captureMicrophone(
  deviceId: string | undefined,
  mode: NoiseSuppression,
  signal: AbortSignal,
  changed: () => void,
  audioSetup: AudioSetup = "speakers",
  assets = new NoiseAssets(),
  dpdfnet = new DpdfnetPreparation(),
  inputVolume = 100,
  voiceProcessingStrength = DEFAULT_VOICE_PROCESSING_STRENGTH,
): Promise<Microphone> {
  signal.throwIfAborted();
  // DPDFNet's model compiles in a worker prepared before Join. If it is not
  // ready yet, join with a silent track and connect DPDFNet when it is, instead
  // of holding the join for the compile. Browser suppression is requested as the
  // fallback should DPDFNet fail to start (never raw audio).
  const interim = mode === "dpdfnet8" && !dpdfnet.isReady();
  const started = performance.now();
  // The default session (play-and-record while capturing), never "ambient".
  const capture = beginCapture();
  let stream: MediaStream;
  try {
    stream = await navigator.mediaDevices.getUserMedia({
      audio: {
        deviceId: deviceId ? { exact: deviceId } : undefined,
        channelCount: 1,
        echoCancellation: audioSetup === "speakers",
        noiseSuppression: mode === "browser" || interim,
        autoGainControl: audioSetup === "speakers",
      },
    });
  } catch (error) {
    capture.end();
    throw error;
  }
  const deviceMs = performance.now() - started;
  if (!stream) {
    capture.end();
    throw new Error("Microphone access was not granted.");
  }
  const raw = stream.getAudioTracks()[0];
  capture.track(raw);
  let context: AudioContext | undefined;
  let routeSampleRate: number | undefined;
  let source: MediaStreamAudioSourceNode | undefined;
  let gain: GainNode | undefined;
  let voiceInput: GainNode | undefined;
  let destination: MediaStreamAudioDestinationNode | undefined;
  let naturalDestination: MediaStreamAudioDestinationNode | undefined;
  let node: AudioWorkletNode | undefined;
  let voiceProcessing: VoiceProcessingNodes | undefined;
  let prepared: ReturnType<DpdfnetPreparation["take"]> | undefined;
  const fallbackController = new AbortController();
  let stopped = false;
  let bypassing = false;
  type Profile = 8 | 2 | "rnnoise";
  let activeProfile: Profile = 8;
  // One retry per engine for the entire capture, shared by startup and crashes.
  const retried = new Set<Profile>();
  let processedHops = 0;
  let totalProcessingMs = 0;
  let maxProcessingMs = 0;
  let processingConnected: boolean | undefined;
  const connectVoicePath = (strength: number) => {
    if (!context || !voiceInput || !destination || !voiceProcessing) return;
    const nextStrength = clampVoiceProcessingStrength(strength);
    setVoiceProcessingStrength(voiceProcessing, nextStrength, context.currentTime, true);
    if (processingConnected === nextStrength > 0) return;
    voiceInput.disconnect();
    disconnectVoiceProcessing(voiceProcessing);
    processingConnected = nextStrength > 0;
    if (!processingConnected) {
      voiceInput.connect(destination);
      return;
    }
    connectVoiceProcessing(voiceInput, destination, voiceProcessing);
  };
  /** Drops the processing graph and publishes the raw capture instead. */
  let interimTimer: ReturnType<typeof setTimeout> | undefined;
  const releaseGraph = () => {
    clearTimeout(interimTimer);
    interimTimer = undefined;
    fallbackController.abort();
    destination?.stream.getTracks().forEach((track) => track.stop());
    naturalDestination?.stream.getTracks().forEach((track) => track.stop());
    source?.disconnect();
    gain?.disconnect();
    voiceInput?.disconnect();
    node?.port.postMessage("stop");
    node?.disconnect();
    node?.port.close();
    if (voiceProcessing) disconnectVoiceProcessing(voiceProcessing);
    prepared?.stop();
    prepared = undefined;
    if (context && context.state !== "closed") void context.close().catch(() => undefined);
    context = undefined;
    source = gain = voiceInput = destination = naturalDestination = node = voiceProcessing = undefined;
    microphone.track = raw;
    microphone.naturalTrack = raw;
  };
  const microphone: Microphone = {
    track: raw,
    naturalTrack: raw,
    status: "Noise suppression off",
    lost: false,
    startup: { deviceMs, processingMs: 0, interim: false },
    diagnostics() {
      const { sampleRate, channelCount, echoCancellation, noiseSuppression, autoGainControl } = raw.getSettings();
      return {
        requested: mode,
        status: microphone.status,
        stopped,
        rawTrack: { readyState: raw.readyState, muted: raw.muted, enabled: raw.enabled },
        processedTrack:
          microphone.track === raw
            ? undefined
            : {
                readyState: microphone.track.readyState,
                muted: microphone.track.muted,
                enabled: microphone.track.enabled,
              },
        context: context?.state,
        contextSampleRate: context?.sampleRate,
        routeSampleRate,
        capture: { sampleRate, channelCount, echoCancellation, noiseSuppression, autoGainControl },
        dpdfnet: {
          profile: activeProfile,
          processedHops,
          meanProcessingMs: processedHops ? totalProcessingMs / processedHops : null,
          maxProcessingMs,
          hopBudgetMs: 10,
        },
      };
    },
    setInputVolume(volume) {
      const value = Math.max(0, Math.min(volume, 200)) / 100;
      if (gain) gain.gain.setValueAtTime(value, gain.context.currentTime);
    },
    setVoiceProcessingStrength(strength) {
      voiceProcessingStrength = clampVoiceProcessingStrength(strength);
      connectVoicePath(voiceProcessingStrength);
    },
    async pause() {
      if (!stopped && context?.state === "running") await context.suspend();
    },
    async resume() {
      if (!stopped && context?.state === "suspended") await context.resume();
    },
    stop() {
      if (stopped) return;
      stopped = true;
      clearTimeout(interimTimer);
      interimTimer = undefined;
      capture.end();
      fallbackController.abort();
      signal.removeEventListener("abort", microphone.stop);
      stream.getTracks().forEach((track) => track.stop());
      destination?.stream.getTracks().forEach((track) => track.stop());
      naturalDestination?.stream.getTracks().forEach((track) => track.stop());
      source?.disconnect();
      gain?.disconnect();
      voiceInput?.disconnect();
      node?.port.postMessage("stop");
      node?.disconnect();
      node?.port.close();
      if (voiceProcessing) disconnectVoiceProcessing(voiceProcessing);
      prepared?.stop();
      if (context && context.state !== "closed") void context.close().catch(() => undefined);
    },
  };
  signal.addEventListener("abort", microphone.stop, { once: true });
  if (signal.aborted || !raw) {
    microphone.stop();
    signal.throwIfAborted();
    throw new Error("No microphone track was available.");
  }
  // A processed capture publishes the Web Audio destination, which keeps
  // running on silence when the device goes away: only the raw track ends.
  raw.addEventListener(
    "ended",
    () => {
      if (stopped) return;
      microphone.lost = true;
      microphone.status = "Microphone disconnected";
      microphone.stop();
      changed();
    },
    { once: true },
  );
  const ready = () => {
    microphone.startup.processingMs = performance.now() - started - deviceMs;
  };
  if (mode === "off") return microphone;
  if (mode === "browser") {
    microphone.status = raw.getSettings().noiseSuppression
      ? "Browser suppression active"
      : "Browser suppression unavailable - noise suppression off";
    return microphone;
  }
  // The models run at 48 kHz. iOS delivered silence into a 48 kHz graph while
  // its audio route ran at another rate (24 kHz, as a Bluetooth headset
  // microphone does), so there the graph runs at the route's rate and the
  // worklet converts to and from 48 kHz itself (resampler-v1).
  routeSampleRate = appleMobileWebKit() ? audioRouteSampleRate() : undefined;
  const bridged = routeSampleRate !== undefined && routeSampleRate !== 48_000;
  const engine = mode === "rnnoise" ? "rnnoise" : mode === "dpdfnet8" ? "dpdfnet8" : "deepfilter";
  const engineName = engine === "rnnoise" ? "RNNoise" : engine === "dpdfnet8" ? "DPDFNet-8 HR" : "DeepFilterNet";
  const attenuationLimit = mode === "deepfilter-gentle" ? 12 : mode === "deepfilter-strong" ? 40 : 20;
  const presetName = mode === "deepfilter-gentle" ? "gentle" : mode === "deepfilter-strong" ? "strong" : "balanced";

  const addWorklet = async (engine: "dpdfnet8" | "noise") => {
    if (context!.sampleRate !== 48_000) await loadAudioWorkletModule(context!, "/audio/resampler-v1/resampler.js");
    await loadAudioWorkletModule(
      context!,
      engine === "dpdfnet8" ? "/audio/dpdfnet8-v2/worklet-v5.js" : "/audio/noise-v1/worklet-v2.js",
    );
  };

  const fail = () => {
    if (stopped) return;
    microphone.status = `${engineName} failed - microphone stopped`;
    microphone.stop();
    changed();
  };
  const bridgeWorker = (target: AudioWorkletNode, worker: Worker) => {
    worker.onmessage = ({ data }) => {
      if (stopped || node !== target) return;
      if (data?.type === "stats") {
        processedHops += data.hops;
        totalProcessingMs += data.totalMs;
        maxProcessingMs = Math.max(maxProcessingMs, data.maxMs);
      } else if (data?.type === "output") {
        processedHops++;
        totalProcessingMs += data.duration;
        maxProcessingMs = Math.max(maxProcessingMs, data.duration);
        target.port.postMessage(data, [data.samples]);
      } else bypass(true);
    };
    worker.onerror = () => {
      if (!stopped && node === target) bypass(true);
    };
    if (typeof MessageChannel !== "undefined" && typeof worker.postMessage === "function") {
      // Connect the AudioWorklet directly to the DPDFNet worker so 100 Hz audio
      // hops never bounce through the UI main thread.
      const channel = new MessageChannel();
      target.port.postMessage({ type: "port", port: channel.port1 }, [channel.port1]);
      worker.postMessage({ type: "port", port: channel.port2 }, [channel.port2]);
    } else {
      target.port.addEventListener("message", ({ data }) => {
        if (!stopped && node === target && data?.type === "process") worker.postMessage(data, [data.samples]);
      });
    }
    target.port.start();
  };
  const nextProfile = (profile: Profile, retry: boolean): Profile | undefined => {
    if (retry && !retried.has(profile)) {
      retried.add(profile);
      return profile;
    }
    return profile === 8 ? 2 : profile === 2 ? "rnnoise" : undefined;
  };
  const useFallback = async (profile: Profile): Promise<boolean> => {
    let replacement: AudioWorkletNode | undefined;
    const fallbackSignal = fallbackController.signal;
    try {
      const { module } = profile !== "rnnoise" ? { module: undefined } : await assets.load("rnnoise", fallbackSignal);
      await addWorklet(profile !== "rnnoise" ? "dpdfnet8" : "noise");
      fallbackSignal.throwIfAborted();
      replacement = new AudioWorkletNode(context!, profile !== "rnnoise" ? "caper-dpdfnet8" : "caper-noise", {
        numberOfInputs: 1,
        numberOfOutputs: 1,
        outputChannelCount: [1],
        channelCount: 1,
        channelCountMode: "explicit",
        processorOptions: { engine: profile === "rnnoise" ? "rnnoise" : "dpdfnet8", module },
      });
      if (profile !== "rnnoise") prepared = new DpdfnetPreparation(profile).take();
      await new Promise<void>((resolve, reject) => {
        const finish = (error?: Error) => {
          clearTimeout(timer);
          fallbackSignal.removeEventListener("abort", abort);
          error ? reject(error) : resolve();
        };
        const abort = () => finish(new Error("Fallback cancelled"));
        const timer = setTimeout(
          () => finish(new Error("Fallback timed out")),
          profile !== "rnnoise" ? 60_000 : 15_000,
        );
        fallbackSignal.addEventListener("abort", abort, { once: true });
        if (profile !== "rnnoise") void prepared!.ready.then(() => finish(), finish);
        replacement!.onprocessorerror = () => finish(new Error("Fallback failed"));
        replacement!.port.onmessage = ({ data }) => {
          if (data !== "ready") finish(new Error("Fallback failed"));
          else if (profile === "rnnoise") finish();
        };
      });
      fallbackSignal.throwIfAborted();
      // Complete the constraint change before connecting the new engine, so its
      // failure cannot race a stale constraint/status update from this transition.
      await raw.applyConstraints({ noiseSuppression: false }).catch(() => undefined);
      fallbackSignal.throwIfAborted();
      const previous = node;
      gain!.disconnect();
      previous?.disconnect();
      previous?.port.postMessage("stop");
      previous?.port.close();
      node = replacement;
      activeProfile = profile;
      processedHops = totalProcessingMs = maxProcessingMs = 0;
      if (profile !== "rnnoise") {
        bridgeWorker(node, prepared!.worker);
      }
      gain!.connect(node);
      node.connect(naturalDestination!);
      node.connect(voiceInput!);
      node.onprocessorerror = () => bypass(true);
      node.port.onmessage = ({ data }) => {
        if (data === "failed") bypass(true);
        else if (data === "bypassed") bypass();
      };
      bypassing = false;
      microphone.status =
        profile === 8
          ? "DPDFNet-8 HR active · on-device"
          : profile === 2
            ? "DPDFNet-8 HR unavailable · DPDFNet-2 HR active · on-device"
            : "DPDFNet unavailable · RNNoise active · on-device";
      changed();
      return true;
    } catch {
      prepared?.stop();
      prepared = undefined;
      if (replacement && replacement !== node) {
        replacement.port.postMessage("stop");
        replacement.disconnect();
        replacement.port.close();
        replacement = undefined;
      }
      if (!stopped) {
        const next = nextProfile(profile, true);
        if (next !== undefined) return await useFallback(next);
      }
      // Keep the existing browser fallback and its honest status if RNNoise fails.
      return false;
    } finally {
      if (replacement && replacement !== node) {
        replacement.port.postMessage("stop");
        replacement.disconnect();
        replacement.port.close();
      }
    }
  };
  const bypass = (retry = false) => {
    if (stopped || bypassing) return;
    bypassing = true;
    const next = engine === "dpdfnet8" ? nextProfile(activeProfile, retry) : undefined;
    if (activeProfile === "rnnoise" && next === undefined) {
      microphone.status = "RNNoise failed - microphone stopped";
      microphone.stop();
      changed();
      return;
    }
    prepared?.stop();
    prepared = undefined;
    // A processorerror silences a worklet permanently; do not leave it in the path.
    node!.onprocessorerror = null;
    node!.port.onmessage = null;
    node!.disconnect();
    gain!.disconnect();
    gain!.connect(naturalDestination!);
    gain!.connect(voiceInput!);
    microphone.status = `${engineName} unavailable - switching to browser suppression`;
    changed();
    void raw
      .applyConstraints({ noiseSuppression: true })
      .catch(() => undefined)
      .then(() => {
        if (stopped) return;
        microphone.status = raw.getSettings().noiseSuppression
          ? `${engineName} unavailable · browser suppression active`
          : `${engineName} unavailable - noise suppression bypassed`;
        changed();
        if (next !== undefined) void useFallback(next);
      });
  };

  try {
    if (typeof AudioContext === "undefined" || typeof AudioWorkletNode === "undefined")
      throw new Error("Unsupported browser");
    context = bridged
      ? new AudioContext({ latencyHint: "interactive" })
      : new AudioContext({ sampleRate: 48_000, latencyHint: "interactive" });
    if ((!bridged && context.sampleRate !== 48_000) || !context.audioWorklet)
      throw new Error("Unsupported audio context");
    // Resume immediately, before downloads, to retain the Join button's user activation.
    void context.resume().catch(() => undefined);
    source = context.createMediaStreamSource(stream);
    gain = context.createGain();
    voiceInput = context.createGain();
    destination = context.createMediaStreamDestination();
    destination.channelCount = 1;
    naturalDestination = context.createMediaStreamDestination();
    naturalDestination.channelCount = 1;
    microphone.track = destination.stream.getAudioTracks()[0];
    microphone.naturalTrack = naturalDestination.stream.getAudioTracks()[0];
    microphone.setInputVolume(inputVolume);
    voiceProcessing = createVoiceProcessingNodes(context, voiceProcessingStrength);
    const { module, model } =
      engine === "dpdfnet8" ? { module: undefined, model: undefined } : await assets.load(engine, signal);
    await addWorklet(engine === "dpdfnet8" ? "dpdfnet8" : "noise");
    signal.throwIfAborted();
    node = new AudioWorkletNode(context, engine === "dpdfnet8" ? "caper-dpdfnet8" : "caper-noise", {
      numberOfInputs: 1,
      numberOfOutputs: 1,
      outputChannelCount: [1],
      channelCount: 1,
      channelCountMode: "explicit",
      processorOptions: { engine, module, model, attenuationLimit },
    });
    if (engine === "dpdfnet8") {
      prepared = dpdfnet.take();
    }
    // Only when the browser confirms its suppression is on, as the fallback if
    // DPDFNet fails to load: without it, wait for DPDFNet as before.
    if (interim && prepared && raw.getSettings().noiseSuppression === true) {
      if (context.state !== "running") throw new Error("Audio context did not start");
      const loading = prepared;
      const loadingNode = node;
      // The published track stays silent until DPDFNet is ready: the browser's
      // suppression lets too much room noise through to open a call with. It
      // stays requested as the fallback if DPDFNet cannot start. Feed the local
      // monitor destination (`naturalDestination`) so mic testing works right
      // away instead of recording zero frames while the model compiles.
      source.connect(gain);
      gain.connect(naturalDestination);
      connectVoicePath(voiceProcessingStrength);
      microphone.status = `${engineName} loading · microphone silent until ready`;
      microphone.startup.interim = true;
      loadingNode.onprocessorerror = () => {
        if (node === loadingNode) bypass(true);
      };
      interimTimer = setTimeout(() => {
        interimTimer = undefined;
        if (!stopped && node === loadingNode && prepared === loading) bypass(true);
      }, 60_000);
      void loading.ready.then(
        async () => {
          clearTimeout(interimTimer);
          interimTimer = undefined;
          if (stopped || node !== loadingNode || prepared !== loading || bypassing) return;
          // Complete the constraint change before connecting the model, as a fallback swap does.
          await raw.applyConstraints({ noiseSuppression: false }).catch(() => undefined);
          if (stopped || node !== loadingNode || prepared !== loading || bypassing) return;
          gain!.disconnect();
          bridgeWorker(loadingNode, loading.worker);
          gain!.connect(loadingNode);
          loadingNode.connect(naturalDestination!);
          loadingNode.connect(voiceInput!);
          microphone.status = `${engineName} active · on-device`;
          loadingNode.onprocessorerror = () => bypass(true);
          loadingNode.port.onmessage = ({ data }) => {
            if (data === "bypassed") bypass();
            else if (data === "failed") bypass(true);
          };
          changed();
        },
        () => {
          clearTimeout(interimTimer);
          interimTimer = undefined;
          if (!stopped && node === loadingNode && prepared === loading) bypass(true);
        },
      );
      ready();
      return microphone;
    }
    await new Promise<void>((resolve, reject) => {
      // ORT's first model compile is substantially slower than the small WASM engines.
      const timer = setTimeout(
        () => finish(new Error("Noise suppression timed out")),
        engine === "dpdfnet8" ? 60_000 : 15_000,
      );
      const abort = () => finish(new Error("Microphone setup cancelled"));
      // A device lost during startup closed the worklet's port: do not wait for it.
      const ended = () => finish(new Error("Microphone disconnected"));
      const finish = (error?: Error) => {
        clearTimeout(timer);
        signal.removeEventListener("abort", abort);
        raw.removeEventListener("ended", ended);
        error ? reject(error) : resolve();
      };
      if (prepared) void prepared.ready.then(() => finish(), finish);
      signal.addEventListener("abort", abort, { once: true });
      raw.addEventListener("ended", ended, { once: true });
      if (stopped) ended();
      node!.onprocessorerror = () => finish(new Error("Noise suppression failed"));
      node!.port.onmessage = ({ data }) => {
        if (data !== "ready") finish(new Error("Noise suppression failed"));
        else if (!prepared) finish(); // DPDFNet must wait for its worker, not the worklet.
      };
    });
    // The context may be blocked by autoplay policy. Do not hang joining forever.
    if (context.state !== "running") throw new Error("Audio context did not start");
    signal.throwIfAborted();
    if (prepared) {
      bridgeWorker(node, prepared.worker);
    }
    source.connect(gain).connect(node);
    node.connect(naturalDestination);
    node.connect(voiceInput);
    connectVoicePath(voiceProcessingStrength);
    microphone.status =
      engine === "rnnoise"
        ? "RNNoise active · on-device"
        : engine === "dpdfnet8"
          ? `${engineName} active · on-device`
          : `DeepFilterNet active · ${presetName} · on-device`;
    node.onprocessorerror = engine === "dpdfnet8" ? () => bypass(true) : fail;
    node.port.onmessage = ({ data }) => {
      if (data === "bypassed") bypass();
      else if (data === "failed") {
        if (engine === "dpdfnet8") bypass(true);
        else fail();
      }
    };
    ready();
    return microphone;
  } catch {
    if (engine === "dpdfnet8" && !stopped && context?.state === "running" && gain && naturalDestination && voiceInput) {
      prepared?.stop();
      prepared = undefined;
      // Startup recovery stays disconnected until a local processor is ready.
      retried.add(8);
      if (await useFallback(8)) {
        source!.connect(gain);
        connectVoicePath(voiceProcessingStrength);
        ready();
        return microphone;
      }
    }
    // At a converted route rate, the browser's own processing is better than no audio.
    if (bridged && !stopped && !signal.aborted) {
      releaseGraph();
      if (!raw.getSettings().noiseSuppression)
        await raw.applyConstraints({ noiseSuppression: true }).catch(() => undefined);
      signal.throwIfAborted();
      const route = `${routeSampleRate! / 1000} kHz audio route`;
      microphone.status = raw.getSettings().noiseSuppression
        ? `${engineName} unavailable · browser suppression active · ${route}`
        : `${engineName} unavailable - noise suppression off · ${route}`;
      ready();
      return microphone;
    }
    microphone.stop();
    signal.throwIfAborted();
    throw new Error(`${engineName} could not start. New microphone audio was not enabled. Please try again.`);
  }
}
