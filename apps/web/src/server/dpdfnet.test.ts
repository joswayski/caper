import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";
import { test } from "vitest";

const audio = new URL("../../public/audio/", import.meta.url);
const assets = new URL("dpdfnet8-v2/", audio);
const reference = new URL("../../../native/denoise/tests/data/", import.meta.url);
const models = {
  8: [
    "dpdfnet8-v2/dpdfnet8_48khz_hr.onnx",
    14_857_107,
    "7b3afbb260a08fe9af3d16e3bda992971be1e7e951d1dee7c2d235f5c43f5631",
  ],
  2: [
    "dpdfnet2-v1/dpdfnet2_48khz_hr.onnx",
    10_493_337,
    "7f0575a5cec0ba4ffd8f8bd657e06d007e4ccdd955d76faab922b9d3291dc14b",
  ],
} as const;

/** Recorded speech in noise and ONNX Runtime 1.23.2's output for it
 * (apps/native/denoise/tests/data/reference.py). */
async function speechInNoise(profile: 8 | 2) {
  const pcm = await readFile(new URL("speech-noise.s16", reference));
  const input = Float32Array.from(new Int16Array(pcm.buffer, pcm.byteOffset, pcm.length / 2), (v) => v / 32768);
  const expected = await readFile(new URL(`ort-dpdfnet${profile}.f32`, reference));
  return { input, expected: new Float32Array(expected.buffer, expected.byteOffset, expected.length / 4) };
}

/** Every output sample within half a 16-bit step of ONNX Runtime's: capture
 * leaves the device as 16-bit PCM, so a smaller difference moves a sent
 * sample by at most one 16-bit step, if at all. */
function assertMatchesOnnxRuntime(actual: Float32Array, expected: Float32Array) {
  assert.equal(actual.length, expected.length);
  let largest = 0;
  for (let i = 0; i < actual.length; i++) largest = Math.max(largest, Math.abs(actual[i] - expected[i]));
  assert.ok(largest < 0.5 / 32768, `largest difference ${largest}`);
}

test("pinned models are the intact CEVA exports", async () => {
  for (const [path, size, hash] of Object.values(models)) {
    const model = await readFile(new URL(path, audio));
    assert.equal(model.length, size);
    assert.equal(createHash("sha256").update(model).digest("hex"), hash);
  }
});

test("browser engine is self-contained WebAssembly", async () => {
  const module = await WebAssembly.compile(await readFile(new URL("dpdfnet-engine-v1/caper_denoise.wasm", audio)));
  assert.deepEqual(WebAssembly.Module.imports(module), []);
  const exports = WebAssembly.Module.exports(module).map(({ name }) => name);
  for (const name of [
    "memory",
    "caper_alloc",
    "caper_engine_new",
    "caper_engine_hop",
    "caper_engine_reset",
    "caper_engine_process",
  ])
    assert.ok(exports.includes(name), name);
});

test("DPDFNet-8 worker matches ONNX Runtime on recorded speech in noise", async (t) => {
  const messages: any[] = [];
  const globals = {
    location: { href: "https://caper.test/audio/dpdfnet-engine-v1/worker.js?model=8" },
    postMessage: (message: unknown) => messages.push(message),
    onmessage: null as null | ((event: { data: unknown }) => void),
    // The worker downloads its engine and model relative to its own URL.
    fetch: async (url: URL) => new Response(await readFile(url)),
  };
  const saved = Object.keys(globals).map((key) => [key, Object.getOwnPropertyDescriptor(globalThis, key)] as const);
  t.onTestFinished(() => {
    for (const [key, descriptor] of saved)
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
  });
  for (const [key, value] of Object.entries(globals))
    Object.defineProperty(globalThis, key, { value, writable: true, configurable: true });
  await import(/* @vite-ignore */ new URL("dpdfnet-engine-v1/worker.js", audio).href);
  assert.deepEqual(messages.splice(0), [{ type: "ready" }]);

  // The page sends the first hops; then the worklet's port takes over
  // mid-stream, as when a prepared worker is handed to a live capture.
  const { input, expected } = await speechInNoise(8);
  const output = new Float32Array(input.length);
  const worklet: any[] = [];
  const port = { onmessage: null as any, postMessage: (message: unknown) => worklet.push(message), close() {} };
  const worker = globalThis as unknown as typeof globals;
  for (let hop = 0, at = 0; at < input.length; hop++, at += 480) {
    const samples = input.slice(at, at + 480);
    if (hop === 20) worker.onmessage!({ data: { type: "port", port } });
    if (hop < 20) worker.onmessage!({ data: { type: "process", samples: samples.buffer } });
    else port.onmessage({ data: { type: "process", samples: samples.buffer } });
    const { type, samples: processed, duration } = hop < 20 ? messages.pop() : worklet.pop();
    assert.equal(type, "output");
    if (hop < 20) assert.ok(duration >= 0);
    output.set(new Float32Array(processed), at);
  }
  assertMatchesOnnxRuntime(output, expected);
  assert.deepEqual(
    messages.map(({ type, hops }) => ({ type, hops })),
    [{ type: "stats", hops: 50 }],
  );
});

test("DPDFNet-2 matches ONNX Runtime through the browser engine, and reset starts a fresh capture", async () => {
  const wasm = await readFile(new URL("dpdfnet-engine-v1/caper_denoise.wasm", audio));
  const exports = (await WebAssembly.instantiate(wasm, {})).instance.exports as Record<string, any>;
  const model = await readFile(new URL(models[2][0], audio));
  const at = exports.caper_alloc(model.length);
  new Uint8Array(exports.memory.buffer, at, model.length).set(model);
  const engine = exports.caper_engine_new(at, model.length);
  assert.ok(engine);
  const { input, expected } = await speechInNoise(2);
  for (let pass = 0; pass < 2; pass++) {
    const output = new Float32Array(input.length);
    for (let at = 0; at < input.length; at += 480) {
      new Float32Array(exports.memory.buffer, exports.caper_engine_hop(engine), 480).set(input.subarray(at, at + 480));
      assert.equal(exports.caper_engine_process(engine), 1);
      output.set(new Float32Array(exports.memory.buffer, exports.caper_engine_hop(engine), 480), at);
    }
    assertMatchesOnnxRuntime(output, expected);
    exports.caper_engine_reset(engine);
  }
});

async function loadWorklet() {
  const code = await readFile(new URL("worklet-v5.js", assets), "utf8");
  const messages: unknown[] = [];
  let Processor: any;
  new Function("AudioWorkletProcessor", "registerProcessor", code)(
    class {
      port = { onmessage: null, postMessage: (message: unknown) => messages.push(message), close() {} };
    },
    (_name: string, value: unknown) => {
      Processor = value;
    },
  );
  return { processor: new Processor(), messages };
}

test("DPDFNet adapter prebuffers three hops and stays continuous across variable callbacks and response jitter", async () => {
  const { processor, messages } = await loadWorklet();
  let handled = 0;
  const submitted: number[] = [];
  const respond = () => {
    for (; handled < messages.length; handled++) {
      const message = messages[handled] as any;
      if (message?.type !== "process") continue;
      const samples = new Float32Array(message.samples);
      submitted.push(...samples);
      processor.port.onmessage({ data: { type: "output", samples: samples.buffer } });
    }
  };
  const callbackSizes = [73, 211, 64, 389, 127, 96, 480, 31, 257, 192, 480, 128, 352, 480];
  let next = 1;
  const rendered: number[] = [];
  let accumulated = 0;
  for (const size of callbackSizes) {
    const source = Float32Array.from({ length: size }, () => next++);
    const target = new Float32Array(size);
    assert.equal(processor.process([[source]], [[target]]), true);
    rendered.push(...target);
    accumulated += size;
    // Deterministic jitter: hold all responses through startup, then deliver only
    // between callbacks. The three-hop reserve absorbs that scheduling delay.
    if (accumulated >= 1_440) respond();
  }
  const firstAudio = rendered.findIndex((sample) => sample !== 0);
  assert.ok(firstAudio >= 1_440, `startup was only ${firstAudio} samples`);
  const live = rendered.slice(firstAudio);
  assert.deepEqual(live, submitted.slice(0, live.length));
  assert.ok(
    live.every((sample) => sample !== 0),
    "no holes after startup",
  );
});

test("DPDFNet adapter bounds sustained overload but recovers from a transient underrun", async () => {
  const overloaded = await loadWorklet();
  let overloadOutput = new Float32Array();
  for (let i = 0; i < 35; i++) {
    const input = new Float32Array(128).fill(i + 1);
    overloadOutput = new Float32Array(128);
    assert.equal(overloaded.processor.process([[input]], [[overloadOutput]]), true);
  }
  assert.equal(overloaded.messages.filter((message) => (message as any)?.type === "process").length, 8);
  assert.equal(overloaded.messages.at(-1), "bypassed");
  assert.deepEqual(overloadOutput, new Float32Array(128).fill(35));

  const underrun = await loadWorklet();
  for (let i = 0; i < 3; i++)
    underrun.processor.port.onmessage({
      data: { type: "output", samples: new Float32Array(480).fill(i + 1).buffer },
    });
  assert.equal(underrun.processor.process([[new Float32Array(1_440)]], [[new Float32Array(1_440)]]), true);
  const input = new Float32Array([0.25]);
  const output = new Float32Array(1);
  assert.equal(underrun.processor.process([[input]], [[output]]), true);
  assert.ok(!underrun.messages.includes("bypassed"));
  assert.deepEqual(output, new Float32Array(1), "never leak raw input during refill");
  for (let i = 0; i < 3; i++)
    underrun.processor.port.onmessage({
      data: { type: "output", samples: new Float32Array(480).fill(0.1 * (i + 1)).buffer },
    });
  const recovered = new Float32Array(128);
  underrun.processor.process([[new Float32Array(128).fill(0.9)]], [[recovered]]);
  assert.deepEqual(recovered, new Float32Array(128).fill(0.1), "resume processed samples after refilling");
  assert.ok(!underrun.messages.includes("bypassed"));
});

test("DPDFNet adapter keeps silence and missing input deterministic", async () => {
  const { processor, messages } = await loadWorklet();
  const missing = new Float32Array(128).fill(1);
  assert.equal(processor.process([[]], [[missing]]), true);
  assert.ok(missing.every((sample) => sample === 0));
  for (let i = 0; i < 12; i++) processor.process([[new Float32Array(128)]], [[new Float32Array(128)]]);
  for (const message of messages) {
    if ((message as any)?.type === "process") {
      const samples = new Float32Array((message as any).samples);
      assert.ok(samples.every((sample) => sample === 0));
      processor.port.onmessage({ data: { type: "output", samples: samples.buffer } });
    }
  }
  const target = new Float32Array(480);
  assert.equal(processor.process([[new Float32Array(480)]], [[target]]), true);
  assert.ok(target.every((sample) => sample === 0));
  assert.notEqual(messages.at(-1), "failed");
});
