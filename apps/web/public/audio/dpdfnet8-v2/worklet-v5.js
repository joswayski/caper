// v5: supports direct MessageChannel handoff to the DPDFNet worker (bypassing
// the UI main thread on every 10 ms hop) and recycles hop buffers in a fixed
// ring queue to avoid per-hop allocations on the real-time audio thread.
const HOP = 480;
const STARTUP_HOPS = 3;
const MAX_BACKLOG_HOPS = 8;

class DpdfnetProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.pool = [];
    this.input = new Float32Array(HOP);
    this.inputOffset = 0;
    this.ring = Array.from({ length: MAX_BACKLOG_HOPS });
    this.ringHead = 0;
    this.ringCount = 0;
    this.outputOffset = 0;
    this.inFlight = 0;
    this.started = false;
    this.stopped = false;
    this.bypassed = false;
    this.workerPort = null;
    const rate = typeof sampleRate === 'number' ? sampleRate : 48000;
    this.bridge = rate === 48000 ? undefined : new globalThis.CaperRateBridge(rate);
    this.core = (source, target) => this.render(source, target);
    const onWorkerMessage = ({ data }) => {
      if (data?.type === 'failed') { this.bypass(); return; }
      if (data?.type === 'output') {
        if (this.bypassed) return;
        this.inFlight--;
        if (this.ringCount >= MAX_BACKLOG_HOPS) { this.bypass(); return; }
        const tail = (this.ringHead + this.ringCount) % MAX_BACKLOG_HOPS;
        this.ring[tail] = new Float32Array(data.samples);
        this.ringCount++;
      }
    };
    this.port.onmessage = ({ data }) => {
      if (data === 'stop') {
        this.stopped = true;
        this.workerPort?.close();
        this.workerPort = null;
        this.port.close();
        return;
      }
      if (data?.type === 'port' && data.port) {
        this.workerPort?.close();
        this.workerPort = data.port;
        this.workerPort.onmessage = onWorkerMessage;
        return;
      }
      onWorkerMessage({ data });
    };
  }
  bypass() {
    if (!this.stopped && !this.bypassed) this.port.postMessage('bypassed');
    this.bypassed = true;
    this.ring.fill(undefined);
    this.ringHead = 0;
    this.ringCount = 0;
    this.pool.length = 0;
  }
  process(inputs, outputs) {
    if (this.stopped) return false;
    const source = inputs[0]?.[0];
    const target = outputs[0]?.[0];
    if (!target) return true;
    if (!source) { target.fill(0); return true; }
    if (this.bridge) this.bridge.process(source, target, this.core);
    else this.render(source, target);
    return true;
  }
  /** One output sample per input sample, at 48 kHz. */
  render(source, target) {
    if (this.bypassed) { target.set(source); return; }
    const hopTarget = this.workerPort ?? this.port;
    for (let i = 0; i < source.length; i++) {
      this.input[this.inputOffset++] = source[i];
      if (this.inputOffset === HOP) {
        if (this.inFlight >= MAX_BACKLOG_HOPS) {
          this.bypass();
          target.set(source);
          return;
        }
        const samples = this.input;
        this.input = this.pool.length > 0 ? this.pool.pop() : new Float32Array(HOP);
        this.inputOffset = 0;
        this.inFlight++;
        hopTarget.postMessage({ type: 'process', samples: samples.buffer }, [samples.buffer]);
      }
      if (!this.started && this.ringCount >= STARTUP_HOPS) this.started = true;
      const block = this.started && this.ringCount > 0 ? this.ring[this.ringHead] : undefined;
      if (this.started && !block) {
        // A delayed worker response is not an engine failure. Refill the reserve
        // instead of permanently exposing raw audio after one scheduling hiccup.
        // A genuinely stalled worker still hits the bounded in-flight limit.
        this.started = false;
      }
      target[i] = block ? block[this.outputOffset++] : 0;
      if (block && this.outputOffset === HOP) {
        this.ring[this.ringHead] = undefined;
        this.ringHead = (this.ringHead + 1) % MAX_BACKLOG_HOPS;
        this.ringCount--;
        this.outputOffset = 0;
        if (this.pool.length < MAX_BACKLOG_HOPS) this.pool.push(block);
      }
    }
  }
}
registerProcessor('caper-dpdfnet8', DpdfnetProcessor);
