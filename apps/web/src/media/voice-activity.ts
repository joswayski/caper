import { acquireAudioContext, releaseAudioContext } from "./audio-context.ts";

// Processed speech can be clearly audible below the old 0.018 RMS cutoff.
// -48 dBFS remains above the suppressed noise floor without hiding quiet speech.
export const VOICE_ACTIVITY_THRESHOLD = 0.004;

export function hasVoiceActivity(samples: Float32Array) {
  let sum = 0;
  for (let i = 0; i < samples.length; i++) {
    const sample = samples[i];
    sum += sample * sample;
  }
  return Math.sqrt(sum / samples.length) >= VOICE_ACTIVITY_THRESHOLD;
}

interface VoiceWatcher {
  sample: (now: number) => void;
  pause: () => void;
}

const activeWatchers = new Set<VoiceWatcher>();
let sharedTimer: number | undefined;
let listeningVisibility = false;

function stopSharedTimer() {
  if (sharedTimer !== undefined) {
    window.clearInterval(sharedTimer);
    sharedTimer = undefined;
  }
}

function tickWatchers() {
  const now = performance.now();
  for (const watcher of activeWatchers) watcher.sample(now);
}

function handleVisibilityChange() {
  if (document.visibilityState === "hidden") {
    stopSharedTimer();
    for (const watcher of activeWatchers) watcher.pause();
  } else if (activeWatchers.size > 0 && sharedTimer === undefined) {
    tickWatchers();
    sharedTimer = window.setInterval(tickWatchers, 32);
  }
}

function registerWatcher(watcher: VoiceWatcher) {
  activeWatchers.add(watcher);
  if (!listeningVisibility) {
    document.addEventListener("visibilitychange", handleVisibilityChange);
    listeningVisibility = true;
  }
  if (document.visibilityState === "hidden") {
    watcher.pause();
  } else {
    watcher.sample(performance.now());
    if (sharedTimer === undefined) {
      // One shared 32 ms loop for all call participants instead of N separate timers.
      sharedTimer = window.setInterval(tickWatchers, 32);
    }
  }
}

function unregisterWatcher(watcher: VoiceWatcher) {
  activeWatchers.delete(watcher);
  watcher.pause();
  if (activeWatchers.size === 0) {
    stopSharedTimer();
    if (listeningVisibility) {
      document.removeEventListener("visibilitychange", handleVisibilityChange);
      listeningVisibility = false;
    }
  }
}

/** Observe only the speaking indicator; capture and playback keep running in hidden tabs. */
export function watchVoiceActivity(
  stream: MediaStream | undefined,
  muted: boolean,
  onActivityChange: (active: boolean) => void,
): () => void {
  if (!stream || muted || typeof AudioContext === "undefined") return () => {};

  let context: AudioContext | undefined;
  let source: MediaStreamAudioSourceNode | undefined;
  let analyser: AnalyserNode;
  try {
    context = acquireAudioContext();
    source = context.createMediaStreamSource(stream);
    analyser = context.createAnalyser();
    analyser.fftSize = 256;
    analyser.smoothingTimeConstant = 0.35;
    source.connect(analyser);
    void context.resume().catch(() => undefined);
  } catch {
    source?.disconnect();
    if (context) releaseAudioContext(context);
    return () => {};
  }

  const samples = new Float32Array(analyser.fftSize);
  let lastLoudAt = -Infinity;
  let active = false;
  const watcher: VoiceWatcher = {
    sample(now: number) {
      analyser.getFloatTimeDomainData(samples);
      if (hasVoiceActivity(samples)) lastLoudAt = now;
      const nextActive = now - lastLoudAt < 180;
      if (nextActive !== active) {
        active = nextActive;
        onActivityChange(active);
      }
    },
    pause() {
      lastLoudAt = -Infinity;
      if (active) {
        active = false;
        onActivityChange(false);
      }
    },
  };
  registerWatcher(watcher);
  return () => {
    unregisterWatcher(watcher);
    source.disconnect();
    analyser.disconnect();
    releaseAudioContext(context);
  };
}
