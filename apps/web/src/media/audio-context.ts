let sharedContext: AudioContext | undefined;
let contextUsers = 0;
const blockedOutputs = new Set<object>();
const loadedWorklets = new WeakMap<AudioContext, Map<string, Promise<void>>>();

/** Loads an AudioWorklet module at most once per AudioContext; evicts failed loads so retries can succeed. */
export function loadAudioWorkletModule(context: AudioContext, url: string): Promise<void> {
  let modules = loadedWorklets.get(context);
  if (!modules) {
    modules = new Map();
    loadedWorklets.set(context, modules);
  }
  const existing = modules.get(url);
  if (existing) return existing;
  const pending = context.audioWorklet.addModule(url).catch((error) => {
    if (modules.get(url) === pending) modules.delete(url);
    throw error;
  });
  modules.set(url, pending);
  return pending;
}

export function acquireAudioContext() {
  sharedContext ??= new AudioContext({ latencyHint: "interactive" });
  contextUsers++;
  return sharedContext;
}

export function releaseAudioContext(context: AudioContext) {
  if (context !== sharedContext || --contextUsers > 0) return;
  sharedContext = undefined;
  void context.close().catch(() => undefined);
}

/** Records whether a remote output is waiting for a user gesture before it can play. */
export function setPlaybackBlocked(output: object, blocked: boolean) {
  if (blocked) blockedOutputs.add(output);
  else blockedOutputs.delete(output);
}

export function playbackDiagnostics() {
  return {
    context: sharedContext?.state,
    contextSampleRate: sharedContext?.sampleRate,
    contextUsers,
    blockedOutputs: blockedOutputs.size,
  };
}
