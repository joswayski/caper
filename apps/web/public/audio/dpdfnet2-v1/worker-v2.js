import * as ort from '../dpdfnet8-v2/ort.wasm.bundle.min.mjs';
import { DpdfnetStream } from '../dpdfnet8-v2/dsp-v2.js';

ort.env.wasm.numThreads = 1;
ort.env.wasm.wasmPaths = new URL('../dpdfnet8-v2/', import.meta.url).href;

let stream;
try {
  const [metadata, session] = await Promise.all([
    fetch('./metadata.json').then((response) => {
      if (!response.ok) throw new Error('metadata download failed');
      return response.json();
    }),
    ort.InferenceSession.create('./dpdfnet2_48khz_hr.onnx', {
      executionProviders: ['wasm'], graphOptimizationLevel: 'all',
    }),
  ]);
  const initialState = () => {
    const state = new Float32Array(metadata.stateSize);
    state.set(metadata.erbNormInit, 0);
    state.set(metadata.specNormInit, metadata.erbNormStateSize);
    return state;
  };
  const infer = async (spec, currentState) => {
    const specTensor = new ort.Tensor('float32', spec, [1, 1, 481, 2]);
    const stateTensor = new ort.Tensor('float32', currentState, [metadata.stateSize]);
    try {
      const output = await session.run({ spec: specTensor, state_in: stateTensor });
      return { spec: output.spec_e.data, state: output.state_out.data };
    } finally {
      specTensor.dispose();
      stateTensor.dispose();
    }
  };
  // Pay ORT's first-run compilation/allocation cost before exposing the engine.
  // Neither recurrent nor overlap-add warm-up state is allowed into live capture.
  await infer(new Float32Array(481 * 2), initialState());
  stream = new DpdfnetStream(infer, initialState());
  postMessage({ type: 'ready' });
} catch {
  postMessage({ type: 'failed' });
}

const STATS_BATCH = 50;
let statsHops = 0;
let statsTotalMs = 0;
let statsMaxMs = 0;
let workletPort;
let processing = Promise.resolve();

function handleHop(samples, replyTarget) {
  if (!stream) return;
  // Serialize hops: recurrent state and overlap-add must never run concurrently.
  processing = processing.then(async () => {
    if (!stream) return;
    try {
      const started = performance.now();
      const input = new Float32Array(samples);
      const output = await stream.process(input, input);
      for (let i = 0; i < output.length; i++) {
        if (!Number.isFinite(output[i])) throw new Error('Invalid processed audio');
      }
      const duration = performance.now() - started;
      if (replyTarget === workletPort) {
        replyTarget.postMessage({ type: 'output', samples: output.buffer }, [output.buffer]);
        statsHops++;
        statsTotalMs += duration;
        if (duration > statsMaxMs) statsMaxMs = duration;
        if (statsHops >= STATS_BATCH) {
          postMessage({ type: 'stats', hops: statsHops, totalMs: statsTotalMs, maxMs: statsMaxMs });
          statsHops = 0;
          statsTotalMs = 0;
          statsMaxMs = 0;
        }
      } else {
        postMessage({ type: 'output', samples: output.buffer, duration }, [output.buffer]);
      }
    } catch {
      stream = undefined;
      workletPort?.postMessage({ type: 'failed' });
      postMessage({ type: 'failed' });
    }
  });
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
