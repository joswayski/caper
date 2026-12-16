type Engine = "deepfilter" | "rnnoise";
interface Assets {
  module: WebAssembly.Module;
  model?: ArrayBuffer;
}

async function download(url: string, signal: AbortSignal) {
  const response = await fetch(url, { signal });
  if (!response.ok) throw new Error("Noise suppression download failed.");
  return response.arrayBuffer();
}

/** Compiled WASM and model bytes stay cached while active and evict after idle. */
const IDLE_EVICT_MS = 45_000;

/** Call-client-owned compiled code and model bytes, never microphone or audio context state. */
export class NoiseAssets {
  private readonly loading = new Map<Engine, Promise<Assets>>();
  private evictTimer?: ReturnType<typeof setTimeout>;

  async load(engine: Engine, signal?: AbortSignal): Promise<Assets> {
    signal?.throwIfAborted();
    this.cancelEvict();
    let loading = this.loading.get(engine);
    if (!loading) {
      // Preparation survives a cancelled join so the next attempt can reuse it.
      const timeout = AbortSignal.timeout(30_000);
      loading = Promise.all([
        download(
          engine === "rnnoise" ? "/audio/rnnoise-v1/rnnoise.wasm" : "/audio/deepfilter-v1/df_bg.wasm",
          timeout,
        ).then((bytes) => WebAssembly.compile(bytes)),
        engine === "deepfilter" ? download("/audio/deepfilter-v1/DeepFilterNet3.bin", timeout) : undefined,
      ])
        .then(([module, model]) => ({ module, model }))
        .catch((error) => {
          this.loading.delete(engine);
          throw error;
        });
      this.loading.set(engine, loading);
    }
    if (!signal) return loading;
    return new Promise<Assets>((resolve, reject) => {
      const abort = () => {
        signal.removeEventListener("abort", abort);
        reject(signal.reason);
      };
      signal.addEventListener("abort", abort, { once: true });
      if (signal.aborted) abort();
      void loading.then(resolve, reject).finally(() => signal.removeEventListener("abort", abort));
    });
  }

  /** Releases cached WASM/model buffers after a call or hover preparation sits idle. */
  scheduleEvict(delayMs = IDLE_EVICT_MS) {
    if (this.loading.size === 0) return;
    this.cancelEvict();
    this.evictTimer = setTimeout(() => {
      this.evictTimer = undefined;
      this.loading.clear();
    }, delayMs);
  }

  cancelEvict() {
    if (this.evictTimer !== undefined) {
      clearTimeout(this.evictTimer);
      this.evictTimer = undefined;
    }
  }

  clear() {
    this.cancelEvict();
    this.loading.clear();
  }
}
