// Writes the voice chimes every client plays (shared/sounds/*.wav): warm
// rosewood-mallet tones with soft room air and a tidy raised-cosine fade-out
// so nothing cuts off abruptly. Distinct cues separate your own join/leave
// from peers' arrivals/departures (quieter and shorter so they sit under speech)
// plus subtle mute/deafen toggle foley. Use --check to fail on drift.
import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const directory = fileURLToPath(new URL("../shared/sounds/", import.meta.url));
const checkOnly = process.argv.includes("--check");
const RATE = 48_000;

/** Click-free raised-cosine attack. */
function softAttack(t, attackSec) {
  if (t <= 0) return 0;
  if (t >= attackSec) return 1;
  return 0.5 - 0.5 * Math.cos((Math.PI * t) / attackSec);
}

/** Subtle early-reflection room air + gentle tail softening + raised-cosine fade-out. */
function finishBuffer(samples, peak, roomMix, fadeSec) {
  const n = samples.length;
  const out = new Float64Array(n);
  const tap1 = Math.round(0.022 * RATE);
  const tap2 = Math.round(0.041 * RATE);
  const fadeSamples = Math.min(Math.round(n * 0.28), Math.round(fadeSec * RATE));
  const fadeStart = n - fadeSamples;

  let lpRoom = 0;
  let lpTail = 0;
  for (let i = 0; i < n; i++) {
    let v = samples[i];
    if (roomMix > 0) {
      const r1 = i >= tap1 ? samples[i - tap1] * 0.16 : 0;
      const r2 = i >= tap2 ? samples[i - tap2] * 0.08 : 0;
      lpRoom = lpRoom * 0.68 + (r1 + r2) * 0.32;
      v += lpRoom * roomMix;
    }
    const progress = i / n;
    const cut = Math.max(0.32, 0.95 - 0.52 * Math.pow(progress, 2.4));
    lpTail += cut * (v - lpTail);
    out[i] = lpTail;
  }

  let loudest = 0;
  for (let i = 0; i < n; i++) {
    const a = Math.abs(out[i]);
    if (a > loudest) loudest = a;
  }
  if (loudest > 1e-6) {
    const scale = peak / loudest;
    for (let i = 0; i < n; i++) out[i] *= scale;
  }

  for (let i = 0; i < fadeSamples; i++) {
    const u = i / fadeSamples;
    const w = 0.5 * (1 + Math.cos(Math.PI * u));
    out[fadeStart + i] *= w;
  }
  if (n > 0) out[n - 1] = 0;
  return out;
}

/** Botanical rosewood-mallet synthesis: upper harmonics decay faster than the fundamental. */
function wood(notes, length, peak, warmth = 1.0, fadeSec = 0.095) {
  const samples = new Float64Array(Math.round(RATE * length));
  for (const { f, start, gain = 1, decay = 0.1, attack = 0.007, drop = 0 } of notes) {
    const startIdx = Math.round(start * RATE);
    let phase1 = 0;
    let phase2 = 0;
    let phase3 = 0;
    let phase4 = 0;
    for (let i = startIdx; i < samples.length; i++) {
      const t = i / RATE - start;
      const att = softAttack(t, attack);
      const pitchBend = 1 + 0.01 * Math.exp(-t / 0.014) + (drop ? drop * (1 - Math.exp(-t / 0.045)) : 0);
      const dp = (2 * Math.PI * f * pitchBend) / RATE;
      phase1 += dp;
      phase2 += dp * 2.0;
      phase3 += dp * 3.01;
      phase4 += dp * 3.98;

      const e1 = att * Math.exp(-t / decay);
      const e2 = att * Math.exp(-t / (decay * 0.38)) * 0.21 * warmth;
      const e3 = att * Math.exp(-t / (decay * 0.15)) * 0.07 * warmth;
      const e4 = att * Math.exp(-t / 0.013) * 0.045 * warmth;

      samples[i] +=
        gain * (e1 * Math.sin(phase1) + e2 * Math.sin(phase2) + e3 * Math.sin(phase3) + e4 * Math.sin(phase4));
    }
  }
  return finishBuffer(samples, peak, 0.34, fadeSec);
}

/** Tactile micro-tap for mute/unmute toggles. */
function foley(f0, f1, length, peak) {
  const samples = new Float64Array(Math.round(RATE * length));
  let phase = 0;
  for (let i = 0; i < samples.length; i++) {
    const t = i / RATE;
    const att = softAttack(t, 0.004);
    const u = Math.min(1, t / 0.045);
    const instF = f0 + (f1 - f0) * (1 - Math.pow(1 - u, 2));
    phase += (2 * Math.PI * instF) / RATE;
    const env = att * Math.exp(-t / 0.02);
    const overtone = 0.15 * Math.sin(2.4 * phase) * Math.exp(-t / 0.011);
    samples[i] = env * (Math.sin(phase) + overtone);
  }
  return finishBuffer(samples, peak, 0.04, 0.038);
}

/** One cycle of the incoming-call ringtone. */
function ringtone() {
  const motif = (start, gain) =>
    [587.33, 880.0, 739.99, 1174.66].map((f, i) => ({
      f,
      start: start + i * 0.13,
      gain: gain * (i === 3 ? 0.8 : 1),
      decay: 0.16,
      attack: 0.006,
    }));
  return wood(
    [
      ...motif(0, 1),
      ...motif(0.62, 0.95),
      { f: 880.0, start: 1.24, gain: 0.9, decay: 0.22, attack: 0.006 },
      { f: 1174.66, start: 1.24, gain: 0.55, decay: 0.24, attack: 0.006 },
    ],
    2.2,
    0.62,
    1.0,
    0.3,
  );
}

/**
 * The ringtone an iPhone or Mac plays for a call push while Caper is closed:
 * the in-app cycle every 3 seconds for 27 seconds (Apple plays at most 30),
 * at 24 kHz to keep the app small.
 */
function pushRingtone() {
  const cycle = ringtone();
  const period = 3 * RATE;
  const long = new Float64Array(9 * period);
  for (let start = 0; start < long.length; start += period) long.set(cycle, start);
  const half = new Float64Array(long.length / 2);
  for (let i = 0; i < half.length; i++) half[i] = (long[2 * i] + long[2 * i + 1]) / 2;
  return half;
}

function wav(samples, rate = RATE) {
  const data = samples.length * 2;
  const file = Buffer.alloc(44 + data);
  file.write("RIFF", 0, "ascii");
  file.writeUInt32LE(36 + data, 4);
  file.write("WAVEfmt ", 8, "ascii");
  file.writeUInt32LE(16, 16);
  file.writeUInt16LE(1, 20); // PCM
  file.writeUInt16LE(1, 22); // mono
  file.writeUInt32LE(rate, 24);
  file.writeUInt32LE(rate * 2, 28);
  file.writeUInt16LE(2, 32);
  file.writeUInt16LE(16, 34);
  file.write("data", 36, "ascii");
  file.writeUInt32LE(data, 40);
  samples.forEach((value, index) => file.writeInt16LE(Math.round(value * 32_767), 44 + index * 2));
  return file;
}

const sounds = {
  // You join: warm rising open 9th (D5 -> A5 -> E6).
  "voice-join.wav": wood(
    [
      { f: 587.33, start: 0.0, gain: 0.92, decay: 0.095 },
      { f: 880.0, start: 0.068, gain: 1.0, decay: 0.105 },
      { f: 1318.51, start: 0.136, gain: 0.38, decay: 0.098, attack: 0.01 },
    ],
    0.56,
    0.34,
    1.0,
    0.105,
  ),
  // You leave: calm grounded descent (A5 -> E5 -> D5).
  "voice-leave.wav": wood(
    [
      { f: 880.0, start: 0.0, gain: 0.84, decay: 0.082 },
      { f: 659.26, start: 0.064, gain: 0.88, decay: 0.088 },
      { f: 587.33, start: 0.126, gain: 0.72, decay: 0.098 },
    ],
    0.52,
    0.31,
    0.82,
    0.095,
  ),
  // Someone enters your room: lighter, shorter rising third (F#5 -> A5).
  "voice-peer-join.wav": wood(
    [
      { f: 739.99, start: 0.0, gain: 0.82, decay: 0.062 },
      { f: 880.0, start: 0.052, gain: 1.0, decay: 0.075 },
    ],
    0.39,
    0.22,
    0.72,
    0.08,
  ),
  // Someone leaves your room (what others hear when you leave): soft warm step down (E5 -> D5).
  "voice-peer-leave.wav": wood(
    [
      { f: 659.26, start: 0.0, gain: 0.86, decay: 0.062 },
      { f: 587.33, start: 0.058, gain: 0.76, decay: 0.08, drop: -0.014 },
    ],
    0.4,
    0.2,
    0.45,
    0.085,
  ),
  // Mute / unmute tactile wood taps.
  "voice-mute.wav": foley(420, 310, 0.135, 0.18),
  "voice-unmute.wav": foley(380, 540, 0.135, 0.19),
  // Deafen / undeafen muffled settle / open lift.
  "voice-deafen.wav": wood(
    [
      { f: 392.0, start: 0.0, gain: 0.88, decay: 0.044 },
      { f: 261.63, start: 0.044, gain: 0.84, decay: 0.054 },
    ],
    0.24,
    0.21,
    0.35,
    0.062,
  ),
  "voice-undeafen.wav": wood(
    [
      { f: 261.63, start: 0.0, gain: 0.82, decay: 0.044 },
      { f: 440.0, start: 0.044, gain: 0.94, decay: 0.058 },
    ],
    0.24,
    0.22,
    0.6,
    0.062,
  ),
  // Incoming/outgoing DM call ring: small gentle double-pulse rosewood chime (D5 -> A5, D5 -> A5).
  "voice-ring.wav": wood(
    [
      { f: 587.33, start: 0.0, gain: 0.84, decay: 0.068, attack: 0.008 },
      { f: 880.0, start: 0.072, gain: 0.92, decay: 0.088, attack: 0.008 },
      { f: 587.33, start: 0.285, gain: 0.72, decay: 0.068, attack: 0.008 },
      { f: 880.0, start: 0.357, gain: 0.8, decay: 0.095, attack: 0.008 },
    ],
    0.76,
    0.24,
    0.84,
    0.11,
  ),
  // Someone calling you: a bright rosewood-marimba phrase (D5 A5 F#5 D6, twice,
  // landing on A5 / D6) that clients repeat every 3 seconds while it rings.
  "voice-ringtone.wav": ringtone(),
  // Unanswered DM call: soft, calm descending settle (E5 -> D5 -> A4) when "Calling…" becomes "No answer".
  "voice-no-answer.wav": wood(
    [
      { f: 659.26, start: 0.0, gain: 0.76, decay: 0.085, attack: 0.009 },
      { f: 587.33, start: 0.11, gain: 0.72, decay: 0.095, attack: 0.009 },
      { f: 440.0, start: 0.225, gain: 0.64, decay: 0.115, attack: 0.01, drop: -0.012 },
    ],
    0.68,
    0.22,
    0.52,
    0.115,
  ),
};

const files = Object.entries(sounds).map(([name, samples]) => [directory + name, wav(samples)]);
// Apple only finds a push's sound in the app's own bundle, which ships apps/native/apple/Resources.
files.push([
  fileURLToPath(new URL("../apps/native/apple/Resources/call-ringtone.wav", import.meta.url)),
  wav(pushRingtone(), RATE / 2),
]);

mkdirSync(directory, { recursive: true });
for (const [path, bytes] of files) {
  if (checkOnly) assert.ok(bytes.equals(readFileSync(path)), `${path} is out of date`);
  else writeFileSync(path, bytes);
}
