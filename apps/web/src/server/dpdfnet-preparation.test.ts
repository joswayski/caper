import assert from "node:assert/strict";
import { test, type TestContext, vi } from "vitest";
import { DpdfnetPreparation, SPARE_IDLE_MS } from "../media/dpdfnet-preparation.ts";

class WorkerMock {
  static instances: WorkerMock[] = [];
  readonly url: string;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onerror: (() => void) | null = null;
  terminateCalls = 0;
  constructor(url: string) {
    this.url = url;
    WorkerMock.instances.push(this);
  }
  terminate() {
    this.terminateCalls++;
  }
  postMessage() {
    assert.fail("Preparation must not process microphone samples");
  }
  emit(type: string) {
    this.onmessage?.({ data: { type } });
  }
}

function setup(t: TestContext) {
  const descriptor = Object.getOwnPropertyDescriptor(globalThis, "Worker");
  Object.defineProperty(globalThis, "Worker", { value: WorkerMock, configurable: true });
  WorkerMock.instances = [];
  const preparation = new DpdfnetPreparation();
  t.onTestFinished(() => {
    preparation.stop();
    if (descriptor) Object.defineProperty(globalThis, "Worker", descriptor);
    else Reflect.deleteProperty(globalThis, "Worker");
  });
  return { preparation, workers: WorkerMock.instances };
}

test("preparation shares one idle worker and only resolves after its warm-up acknowledgement", async (t) => {
  const { preparation, workers } = setup(t);
  let ready = false;
  assert.equal(preparation.hasSpare(), false);
  const first = preparation.prepare().then(() => {
    ready = true;
  });
  const second = preparation.prepare();
  assert.equal(workers.length, 1);
  assert.equal(workers[0].url, "/audio/dpdfnet-engine-v1/worker.js?model=8");
  await Promise.resolve();
  assert.equal(ready, false);
  workers[0].emit("ready");
  await Promise.all([first, second]);
  await preparation.prepare();
  assert.equal(workers.length, 1);
  assert.equal(preparation.hasSpare(), true);
  const owned = preparation.take();
  assert.equal(preparation.hasSpare(), false, "a taken worker belongs to its capture");
  await owned.ready;
  assert.equal(owned.worker, workers[0]);
  preparation.stop();
  assert.equal(workers[0].terminateCalls, 0, "page cache no longer owns the captured worker");
  owned.stop();
  owned.stop();
  assert.equal(workers[0].terminateCalls, 1);
});

test("detach and adopt transfer an existing worker across clients without recompiling", async (t) => {
  const { preparation, workers } = setup(t);
  const replacement = new DpdfnetPreparation();
  t.onTestFinished(() => replacement.stop());
  const ready = preparation.prepare();
  assert.equal(workers.length, 1);
  const detached = preparation.detach();
  preparation.stop();
  assert.equal(workers[0].terminateCalls, 0, "detached worker survives old client destroy");
  replacement.adopt(detached);
  workers[0].emit("ready");
  await ready;
  assert.equal(replacement.isReady(), true);
  const owned = replacement.take();
  assert.equal(owned.worker, workers[0]);
  assert.equal(workers.length, 1, "no second worker was compiled");
  owned.stop();
});

test("simultaneous captures and later joins never share recurrent or DSP state", async (t) => {
  const { preparation, workers } = setup(t);
  const first = preparation.take();
  const second = preparation.take();
  assert.notEqual(first.worker, second.worker);
  workers.forEach((worker) => worker.emit("ready"));
  await Promise.all([first.ready, second.ready]);
  first.stop();
  second.stop();
  const later = preparation.take();
  assert.equal(workers.length, 3);
  assert.notEqual(later.worker, first.worker);
  workers[2].emit("ready");
  await later.ready;
  later.stop();
});

test("stopping unfinished preparation terminates the worker and permits a fresh retry", async (t) => {
  const { preparation, workers } = setup(t);
  const pending = preparation.prepare();
  const rejected = assert.rejects(pending, /stopped/);
  preparation.stop();
  await rejected;
  assert.equal(workers[0].terminateCalls, 1);
  const retry = preparation.prepare();
  workers[1].emit("ready");
  await retry;
});

for (const failure of ["message", "error", "timeout"] as const)
  test(`failed preparation is terminated and evicted (${failure})`, async (t) => {
    const { preparation, workers } = setup(t);
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const pending = preparation.prepare();
    const rejected = assert.rejects(pending, /failed|timed out/);
    if (failure === "message") workers[0].emit("failed");
    else if (failure === "error") workers[0].onerror!();
    else vi.advanceTimersByTime(60_000);
    await rejected;
    assert.equal(workers[0].terminateCalls, 1);
    const retry = preparation.prepare();
    workers[1].emit("ready");
    await retry;
    const owned = preparation.take();
    vi.advanceTimersByTime(60_000);
    assert.equal(workers[1].terminateCalls, 0, "a ready worker a capture took must not time out");
    owned.stop();
  });

test("an unused spare stops after its idle time, counted from readiness and from the last request", async (t) => {
  const { preparation, workers } = setup(t);
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  t.onTestFinished(() => void vi.useRealTimers());
  const pending = preparation.prepare();
  vi.advanceTimersByTime(SPARE_IDLE_MS + 1);
  assert.equal(workers[0].terminateCalls, 0, "a download still in progress is not cut short");
  workers[0].emit("ready");
  await pending;
  vi.advanceTimersByTime(SPARE_IDLE_MS - 1);
  assert.equal(preparation.isReady(), true);
  await preparation.prepare(); // Renewed interest keeps the same worker.
  vi.advanceTimersByTime(SPARE_IDLE_MS - 1);
  assert.equal(workers[0].terminateCalls, 0);
  assert.equal(workers.length, 1);
  vi.advanceTimersByTime(1);
  assert.equal(workers[0].terminateCalls, 1);
  assert.equal(preparation.hasSpare(), false);
  const again = preparation.prepare();
  assert.equal(workers.length, 2, "the next request starts a fresh worker");
  workers[1].emit("ready");
  await again;
});

test("a worker a capture took is never stopped by the idle timer", async (t) => {
  const { preparation, workers } = setup(t);
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  t.onTestFinished(() => void vi.useRealTimers());
  const pending = preparation.prepare();
  workers[0].emit("ready");
  await pending;
  const owned = preparation.take();
  vi.advanceTimersByTime(SPARE_IDLE_MS * 3);
  assert.equal(workers[0].terminateCalls, 0);
  owned.stop();
});

test("an idle worker failure after readiness is also evicted", async (t) => {
  const { preparation, workers } = setup(t);
  const pending = preparation.prepare();
  workers[0].emit("ready");
  await pending;
  workers[0].onerror!();
  const retry = preparation.prepare();
  assert.equal(workers[0].terminateCalls, 1);
  assert.equal(workers.length, 2);
  workers[1].emit("ready");
  await retry;
});

test("a capture can cancel an exclusively transferred worker before readiness", async (t) => {
  const { preparation, workers } = setup(t);
  const owned = preparation.take();
  const rejected = assert.rejects(owned.ready, /stopped/);
  const lateReady = workers[0].onmessage!;
  owned.stop();
  lateReady({ data: { type: "ready" } });
  await rejected;
  assert.equal(workers[0].terminateCalls, 1);
});
