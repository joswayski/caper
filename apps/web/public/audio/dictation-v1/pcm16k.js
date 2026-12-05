// Live dictation: the microphone as 16 kHz mono 16-bit PCM, posted every 100 ms.
// Each output sample averages the input samples it covers, which also filters
// what 16 kHz can't carry.
class Pcm16k extends AudioWorkletProcessor {
  constructor() {
    super();
    this.step = sampleRate / 16000;
    this.sum = 0;
    this.count = 0;
    this.phase = 0;
    this.out = new Int16Array(1600);
    this.length = 0;
    this.stopped = false;
    this.port.onmessage = ({ data }) => {
      if (data === "stop") this.stopped = true;
    };
  }

  process(inputs) {
    if (this.stopped) return false;
    const channel = inputs[0]?.[0];
    if (!channel) return true;
    for (let i = 0; i < channel.length; i++) {
      this.sum += channel[i];
      this.count++;
      this.phase++;
      if (this.phase < this.step) continue;
      this.phase -= this.step;
      const value = Math.max(-1, Math.min(1, this.sum / this.count));
      this.sum = 0;
      this.count = 0;
      this.out[this.length++] = value < 0 ? value * 0x8000 : value * 0x7fff;
      if (this.length === this.out.length) {
        this.port.postMessage(this.out.buffer, [this.out.buffer]);
        this.out = new Int16Array(1600);
        this.length = 0;
      }
    }
    return true;
  }
}

registerProcessor("caper-pcm16k", Pcm16k);
