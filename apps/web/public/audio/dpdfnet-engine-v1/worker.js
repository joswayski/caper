// DPDFNet inference on Caper's own engine (caper_denoise.wasm, built from
// apps/native/denoise; see README.md). One worker per capture; inference never
// runs in the audio callback. `?model=2` selects DPDFNet-2 HR, otherwise 8 HR.
const HOP = 480;
const model = new URL(location.href).searchParams.get('model') === '2'
  ? '../dpdfnet2-v1/dpdfnet2_48khz_hr.onnx'
  : '../dpdfnet8-v2/dpdfnet8_48khz_hr.onnx';

const download = async (path) => {
  const response = await fetch(new URL(path, import.meta.url));
  if (!response.ok) throw new Error('Noise suppression download failed');
  return new Uint8Array(await response.arrayBuffer());
};

let engine;
let exports;
try {
  const [wasm, bytes] = await Promise.all([download('./caper_denoise.wasm'), download(model)]);
  ({ exports } = (await WebAssembly.instantiate(wasm, {})).instance);
  const at = exports.caper_alloc(bytes.length);
  new Uint8Array(exports.memory.buffer, at, bytes.length).set(bytes);
  engine = exports.caper_engine_new(at, bytes.length) || undefined;
  if (!engine) throw new Error('Noise suppression model rejected');
  // The browser optimizes the engine's code over its first few hops: pay that
  // before exposing it, then start the live capture from fresh state.
  for (let i = 0; i < 4; i++) {
    if (!exports.caper_engine_process(engine)) throw new Error('Noise suppression warm-up failed');
  }
  exports.caper_engine_reset(engine);
  postMessage({ type: 'ready' });
} catch {
  engine = undefined;
  postMessage({ type: 'failed' });
}

const STATS_BATCH = 50;
let statsHops = 0;
let statsTotalMs = 0;
let statsMaxMs = 0;
let workletPort;

// Hops run one at a time on this thread, so recurrent state and overlap-add
// never run concurrently. With a worklet port, hops bypass the page thread.
function handleHop(buffer, replyTarget) {
  if (!engine) return;
  const started = performance.now();
  const samples = new Float32Array(buffer);
  try {
    new Float32Array(exports.memory.buffer, exports.caper_engine_hop(engine), HOP).set(samples);
    // 0 means invalid output (non-finite samples): this engine is done.
    if (!exports.caper_engine_process(engine)) throw new Error('Invalid processed audio');
    samples.set(new Float32Array(exports.memory.buffer, exports.caper_engine_hop(engine), HOP));
  } catch {
    engine = undefined;
    workletPort?.postMessage({ type: 'failed' });
    postMessage({ type: 'failed' });
    return;
  }
  const duration = performance.now() - started;
  if (replyTarget !== workletPort) {
    postMessage({ type: 'output', samples: samples.buffer, duration }, [samples.buffer]);
    return;
  }
  replyTarget.postMessage({ type: 'output', samples: samples.buffer }, [samples.buffer]);
  statsHops++;
  statsTotalMs += duration;
  if (duration > statsMaxMs) statsMaxMs = duration;
  if (statsHops >= STATS_BATCH) {
    postMessage({ type: 'stats', hops: statsHops, totalMs: statsTotalMs, maxMs: statsMaxMs });
    statsHops = 0;
    statsTotalMs = 0;
    statsMaxMs = 0;
  }
}

onmessage = ({ data }) => {
  if (data?.type === 'port' && data.port) {
    workletPort?.close();
    workletPort = data.port;
    workletPort.onmessage = ({ data: hop }) => {
      if (hop?.type === 'process') handleHop(hop.samples, workletPort);
    };
    return;
  }
  if (data?.type === 'process') handleHop(data.samples, null);
};
