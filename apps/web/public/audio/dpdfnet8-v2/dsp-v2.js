// 48 kHz DPDFNet streaming STFT/ISTFT using an iterative 480-point Float32
// real-to-complex Stockham FFT (N = 960 = 2 * 5 * 3 * 4 * 4 * 2).
const N = 960;
const M = N / 2; // 480 complex points
const HOP = 480;
const BINS = 481;
const INV_M = 1 / M;

const C5_1 = Math.cos((2 * Math.PI) / 5);
const S5_1 = Math.sin((2 * Math.PI) / 5);
const C5_2 = Math.cos((4 * Math.PI) / 5);
const S5_2 = Math.sin((4 * Math.PI) / 5);
const S3 = Math.sqrt(3) / 2;

function buildR3(sign) {
  const out = new Float32Array(5 * 4);
  for (let k = 0; k < 5; k++) {
    const base = (sign * 2 * Math.PI * k) / 15;
    out[k * 4] = Math.cos(base);
    out[k * 4 + 1] = Math.sin(base);
    out[k * 4 + 2] = Math.cos(base * 2);
    out[k * 4 + 3] = Math.sin(base * 2);
  }
  return out;
}

function buildR4(l, sign) {
  const out = new Float32Array(l * 6);
  const nextL = l * 4;
  for (let k = 0; k < l; k++) {
    const base = (sign * 2 * Math.PI * k) / nextL;
    out[k * 6] = Math.cos(base);
    out[k * 6 + 1] = Math.sin(base);
    out[k * 6 + 2] = Math.cos(base * 2);
    out[k * 6 + 3] = Math.sin(base * 2);
    out[k * 6 + 4] = Math.cos(base * 3);
    out[k * 6 + 5] = Math.sin(base * 3);
  }
  return out;
}

function buildR2(l, sign) {
  const out = new Float32Array(l * 2);
  const nextL = l * 2;
  for (let k = 0; k < l; k++) {
    const angle = (sign * 2 * Math.PI * k) / nextL;
    out[k * 2] = Math.cos(angle);
    out[k * 2 + 1] = Math.sin(angle);
  }
  return out;
}

const FWD_R3 = buildR3(-1);
const INV_R3 = buildR3(1);
const FWD_R4_15 = buildR4(15, -1);
const INV_R4_15 = buildR4(15, 1);
const FWD_R4_60 = buildR4(60, -1);
const INV_R4_60 = buildR4(60, 1);
const FWD_R2_240 = buildR2(240, -1);
const INV_R2_240 = buildR2(240, 1);

const REAL_TW = new Float32Array((M / 2) * 2);
for (let k = 0; k < M / 2; k++) {
  const angle = (-2 * Math.PI * k) / N;
  REAL_TW[k * 2] = Math.cos(angle);
  REAL_TW[k * 2 + 1] = Math.sin(angle);
}

const WINDOW = new Float32Array(N);
const INV_WINDOW = new Float32Array(N);
for (let i = 0; i < N; i++) {
  const sine = Math.sin((Math.PI * (i + 0.5)) / N);
  const w = Math.sin((Math.PI / 2) * sine * sine);
  WINDOW[i] = w;
  INV_WINDOW[i] = w * INV_M;
}

function stageR5(src, dst, inverse) {
  const s1 = inverse ? S5_1 : -S5_1;
  const s2 = inverse ? S5_2 : -S5_2;
  for (let g = 0; g < 96; g++) {
    const i0 = g * 2;
    const i1 = (g + 96) * 2;
    const i2 = (g + 192) * 2;
    const i3 = (g + 288) * 2;
    const i4 = (g + 384) * 2;
    const x0r = src[i0], x0i = src[i0 + 1];
    const x1r = src[i1], x1i = src[i1 + 1];
    const x2r = src[i2], x2i = src[i2 + 1];
    const x3r = src[i3], x3i = src[i3 + 1];
    const x4r = src[i4], x4i = src[i4 + 1];

    const t1r = x1r + x4r, t1i = x1i + x4i;
    const t2r = x2r + x3r, t2i = x2i + x3i;
    const t3r = x1r - x4r, t3i = x1i - x4i;
    const t4r = x2r - x3r, t4i = x2i - x3i;

    const m1r = x0r + C5_1 * t1r + C5_2 * t2r;
    const m1i = x0i + C5_1 * t1i + C5_2 * t2i;
    const m2r = x0r + C5_2 * t1r + C5_1 * t2r;
    const m2i = x0i + C5_2 * t1i + C5_1 * t2i;

    const n1r = s1 * t3r + s2 * t4r;
    const n1i = s1 * t3i + s2 * t4i;
    const n2r = s2 * t3r - s1 * t4r;
    const n2i = s2 * t3i - s1 * t4i;

    const o = g * 10;
    dst[o] = x0r + t1r + t2r;
    dst[o + 1] = x0i + t1i + t2i;
    dst[o + 2] = m1r - n1i;
    dst[o + 3] = m1i + n1r;
    dst[o + 4] = m2r - n2i;
    dst[o + 5] = m2i + n2r;
    dst[o + 6] = m2r + n2i;
    dst[o + 7] = m2i - n2r;
    dst[o + 8] = m1r + n1i;
    dst[o + 9] = m1i - n1r;
  }
}

function stageR3(src, dst, tw, inverse) {
  const s3 = inverse ? S3 : -S3;
  for (let g = 0; g < 32; g++) {
    const s0 = g * 5;
    const s1 = (g + 32) * 5;
    const s2 = (g + 64) * 5;
    const d0 = g * 15;
    for (let k = 0; k < 5; k++) {
      const a = (s0 + k) * 2;
      const b = (s1 + k) * 2;
      const c = (s2 + k) * 2;
      const t = k * 4;
      const x0r = src[a], x0i = src[a + 1];
      const r1 = src[b], i1 = src[b + 1];
      const r2 = src[c], i2 = src[c + 1];
      const w1r = tw[t], w1i = tw[t + 1];
      const w2r = tw[t + 2], w2i = tw[t + 3];
      const x1r = r1 * w1r - i1 * w1i;
      const x1i = r1 * w1i + i1 * w1r;
      const x2r = r2 * w2r - i2 * w2i;
      const x2i = r2 * w2i + i2 * w2r;

      const t1r = x1r + x2r, t1i = x1i + x2i;
      const t2r = (x1r - x2r) * s3, t2i = (x1i - x2i) * s3;
      const mr = x0r - 0.5 * t1r, mi = x0i - 0.5 * t1i;

      const o0 = (d0 + k) * 2;
      const o1 = (d0 + k + 5) * 2;
      const o2 = (d0 + k + 10) * 2;
      dst[o0] = x0r + t1r;
      dst[o0 + 1] = x0i + t1i;
      dst[o1] = mr - t2i;
      dst[o1 + 1] = mi + t2r;
      dst[o2] = mr + t2i;
      dst[o2 + 1] = mi - t2r;
    }
  }
}

function stageR4(src, dst, l, tw, inverse) {
  const nextL = l * 4;
  const sCount = M / nextL;
  for (let g = 0; g < sCount; g++) {
    const s0 = g * l;
    const s1 = (g + sCount) * l;
    const s2 = (g + 2 * sCount) * l;
    const s3 = (g + 3 * sCount) * l;
    const d0 = g * nextL;
    for (let k = 0; k < l; k++) {
      const i0 = (s0 + k) * 2;
      const i1 = (s1 + k) * 2;
      const i2 = (s2 + k) * 2;
      const i3 = (s3 + k) * 2;
      const t = k * 6;
      const x0r = src[i0], x0i = src[i0 + 1];
      const r1 = src[i1], i1v = src[i1 + 1];
      const r2 = src[i2], i2v = src[i2 + 1];
      const r3 = src[i3], i3v = src[i3 + 1];
      const x1r = r1 * tw[t] - i1v * tw[t + 1];
      const x1i = r1 * tw[t + 1] + i1v * tw[t];
      const x2r = r2 * tw[t + 2] - i2v * tw[t + 3];
      const x2i = r2 * tw[t + 3] + i2v * tw[t + 2];
      const x3r = r3 * tw[t + 4] - i3v * tw[t + 5];
      const x3i = r3 * tw[t + 5] + i3v * tw[t + 4];

      const a0r = x0r + x2r, a0i = x0i + x2i;
      const a1r = x0r - x2r, a1i = x0i - x2i;
      const a2r = x1r + x3r, a2i = x1i + x3i;
      const a3r = x1r - x3r, a3i = x1i - x3i;

      const o0 = (d0 + k) * 2;
      const o1 = (d0 + k + l) * 2;
      const o2 = (d0 + k + 2 * l) * 2;
      const o3 = (d0 + k + 3 * l) * 2;
      dst[o0] = a0r + a2r;
      dst[o0 + 1] = a0i + a2i;
      dst[o2] = a0r - a2r;
      dst[o2 + 1] = a0i - a2i;
      if (inverse) {
        dst[o1] = a1r - a3i;
        dst[o1 + 1] = a1i + a3r;
        dst[o3] = a1r + a3i;
        dst[o3 + 1] = a1i - a3r;
      } else {
        dst[o1] = a1r + a3i;
        dst[o1 + 1] = a1i - a3r;
        dst[o3] = a1r - a3i;
        dst[o3 + 1] = a1i + a3r;
      }
    }
  }
}

function stageR2_240(src, dst, tw) {
  for (let k = 0; k < 240; k++) {
    const a = k * 2;
    const b = (k + 240) * 2;
    const ar = src[a], ai = src[a + 1];
    const br = src[b], bi = src[b + 1];
    const wr = tw[a], wi = tw[a + 1];
    const tr = br * wr - bi * wi;
    const ti = br * wi + bi * wr;
    dst[a] = ar + tr;
    dst[a + 1] = ai + ti;
    dst[b] = ar - tr;
    dst[b + 1] = ai - ti;
  }
}

function fft480(bufA, bufB, inverse) {
  stageR5(bufA, bufB, inverse);
  if (inverse) {
    stageR3(bufB, bufA, INV_R3, true);
    stageR4(bufA, bufB, 15, INV_R4_15, true);
    stageR4(bufB, bufA, 60, INV_R4_60, true);
    stageR2_240(bufA, bufB, INV_R2_240);
  } else {
    stageR3(bufB, bufA, FWD_R3, false);
    stageR4(bufA, bufB, 15, FWD_R4_15, false);
    stageR4(bufB, bufA, 60, FWD_R4_60, false);
    stageR2_240(bufA, bufB, FWD_R2_240);
  }
}

export class DpdfnetStream {
  constructor(infer, initialState) {
    this.infer = infer;
    this.state = initialState;
    this.analysis = new Float32Array(N);
    this.ola = new Float32Array(HOP);
    this.bufA = new Float32Array(M * 2);
    this.bufB = new Float32Array(M * 2);
    this.specIn = new Float32Array(BINS * 2);
    this.primed = false;
  }

  async process(hop, target = new Float32Array(HOP)) {
    this.analysis.copyWithin(0, HOP);
    this.analysis.set(hop, HOP);

    const bufA = this.bufA;
    const bufB = this.bufB;
    const analysis = this.analysis;
    for (let m = 0; m < M; m++) {
      const i0 = m * 2;
      bufA[i0] = analysis[i0] * WINDOW[i0];
      bufA[i0 + 1] = analysis[i0 + 1] * WINDOW[i0 + 1];
    }
    fft480(bufA, bufB, false);

    const spec = this.specIn;
    spec[0] = bufB[0] + bufB[1];
    spec[1] = 0;
    spec[M * 2] = bufB[0] - bufB[1];
    spec[M * 2 + 1] = 0;
    spec[M] = bufB[M];
    spec[M + 1] = -bufB[M + 1];
    for (let k = 1; k < M / 2; k++) {
      const i = k * 2;
      const mi = (M - k) * 2;
      const zr = bufB[i], zi = bufB[i + 1];
      const mr = bufB[mi], miv = bufB[mi + 1];
      const er = 0.5 * (zr + mr);
      const ei = 0.5 * (zi - miv);
      const or = 0.5 * (zi + miv);
      const oi = -0.5 * (zr - mr);
      const wr = REAL_TW[i], wi = REAL_TW[i + 1];
      const tr = or * wr - oi * wi;
      const ti = or * wi + oi * wr;
      spec[i] = er + tr;
      spec[i + 1] = ei + ti;
      spec[mi] = er - tr;
      spec[mi + 1] = -(ei - ti);
    }

    const enhanced = await this.infer(spec, this.state);
    this.state = enhanced.state;

    const s = enhanced.spec;
    bufA[0] = 0.5 * (s[0] + s[M * 2]);
    bufA[1] = 0.5 * (s[0] - s[M * 2]);
    bufA[M] = s[M];
    bufA[M + 1] = -s[M + 1];
    for (let k = 1; k < M / 2; k++) {
      const i = k * 2;
      const mi = (M - k) * 2;
      const xkr = s[i], xki = s[i + 1];
      const xmr = s[mi], xmi = s[mi + 1];
      const er = 0.5 * (xkr + xmr);
      const ei = 0.5 * (xki - xmi);
      const dr = 0.5 * (xkr - xmr);
      const di = 0.5 * (xki + xmi);
      const wr = REAL_TW[i], wi = -REAL_TW[i + 1];
      const or = dr * wr - di * wi;
      const oi = dr * wi + di * wr;
      bufA[i] = er - oi;
      bufA[i + 1] = ei + or;
      bufA[mi] = er + oi;
      bufA[mi + 1] = or - ei;
    }

    fft480(bufA, bufB, true);

    const ola = this.ola;
    for (let i = 0; i < HOP; i++) {
      target[i] = ola[i] + bufB[i] * INV_WINDOW[i];
      ola[i] = bufB[i + HOP] * INV_WINDOW[i + HOP];
    }
    if (!this.primed) {
      this.primed = true;
      target.fill(0);
    }
    return target;
  }
}
