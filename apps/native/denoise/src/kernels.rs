//! The arithmetic. Everything here is `#[inline(always)]` so that the
//! executor's one dispatch point (`exec.rs`) compiles all of it once for the
//! baseline target and, on x86-64, once more with AVX2. Loops run over
//! fixed-size arrays so the compiler vectorizes them for SSE/AVX and
//! WebAssembly SIMD; the matrix products use explicit NEON on AArch64
//! (`lanes`).
//!
//! Every accumulator sums over `k` in order, one output per SIMD lane, so
//! vector width changes speed, not the arithmetic. x86 and WebAssembly
//! multiply and add separately; AArch64 fuses them, as ONNX Runtime does
//! there. `W` is how many `NR`-wide panels one register block spans: 1 where
//! the target has 16 vector registers of 4 lanes (SSE, WebAssembly), 2 with
//! AVX2.

/// The vector type of the matrix-product register blocks, `L` lanes wide. On
/// AArch64 a NEON register: from plain arrays, LLVM vectorizes those loops
/// across `k` there (it allows in-order floating-point reductions on
/// AArch64), with shuffles and spills that make them several times slower.
/// Elsewhere a whole panel row as an array, which x86 and WebAssembly
/// compilers vectorize across its lanes as intended.
#[cfg(target_arch = "aarch64")]
mod lanes {
    use core::arch::aarch64::{float32x4_t, vdupq_n_f32, vfmaq_f32, vld1q_f32, vst1q_f32};

    pub const L: usize = 4;
    pub type Lanes = float32x4_t;

    // SAFETY (each `unsafe` here): NEON is part of every AArch64 target, so
    // the intrinsics are always available; `load` and `store` touch exactly
    // the four floats their reference covers.

    #[inline(always)]
    #[allow(unsafe_code)]
    pub fn splat(x: f32) -> Lanes {
        unsafe { vdupq_n_f32(x) }
    }

    #[inline(always)]
    #[allow(unsafe_code)]
    pub fn load(x: &[f32; L]) -> Lanes {
        unsafe { vld1q_f32(x.as_ptr()) }
    }

    /// `acc + a * b`, fused.
    #[inline(always)]
    #[allow(unsafe_code)]
    pub fn madd(acc: Lanes, a: Lanes, b: Lanes) -> Lanes {
        unsafe { vfmaq_f32(acc, a, b) }
    }

    #[inline(always)]
    #[allow(unsafe_code)]
    pub fn store(v: Lanes, out: &mut [f32; L]) {
        unsafe { vst1q_f32(out.as_mut_ptr(), v) }
    }
}

#[cfg(not(target_arch = "aarch64"))]
mod lanes {
    pub const L: usize = super::NR;
    pub type Lanes = [f32; L];

    #[inline(always)]
    pub fn splat(x: f32) -> Lanes {
        [x; L]
    }

    #[inline(always)]
    pub fn load(x: &[f32; L]) -> Lanes {
        *x
    }

    /// `acc + a * b`, rounded after the product and after the sum.
    #[inline(always)]
    pub fn madd(acc: Lanes, a: Lanes, b: Lanes) -> Lanes {
        std::array::from_fn(|i| acc[i] + a[i] * b[i])
    }

    #[inline(always)]
    pub fn store(v: Lanes, out: &mut [f32; L]) {
        *out = v;
    }
}

use lanes::{L, Lanes, load, madd, splat, store};

/// Output columns per packed weight panel. WebAssembly engines run fastest
/// with wide panels; native targets with registers' worth (measured).
pub const NR: usize = if cfg!(target_arch = "wasm32") { 16 } else { 8 };
/// Vectors per panel row.
const Q: usize = NR / L;

/// A constant `[k, n]` weight matrix stored as `ceil(n / NR)` panels of
/// `[k, NR]`, zero-padded, so a block of output columns streams contiguous
/// weights.
pub struct Packed {
    pub k: usize,
    pub n: usize,
    pub panels: Vec<[f32; NR]>,
}

impl Packed {
    pub fn new(k: usize, n: usize, weight: impl Fn(usize, usize) -> f32) -> Self {
        let count = n.div_ceil(NR);
        let mut panels = vec![[0.0; NR]; count * k];
        for p in 0..count {
            for row in 0..k {
                for (j, slot) in panels[p * k + row].iter_mut().enumerate() {
                    let col = p * NR + j;
                    if col < n {
                        *slot = weight(row, col);
                    }
                }
            }
        }
        Self { k, n, panels }
    }

    fn panel(&self, p: usize) -> &[[f32; NR]] {
        &self.panels[p * self.k..(p + 1) * self.k]
    }
}

/// Rows per register block of `gemm` and `weights_left`, and panels per
/// `gemm` block for a single row.
/// V8 maps WebAssembly onto 16 vector registers, so its blocks stay small.
const MR: usize = if cfg!(target_arch = "wasm32") { 2 } else { 4 };
const ROW_PANELS: usize = if cfg!(target_arch = "wasm32") { 1 } else { 4 };

/// `out[m, n] = a[m, k] · w[k, n] + bias[n]`, with `a` rows `lda` apart and
/// `out` contiguous.
#[inline(always)]
pub fn gemm<const W: usize>(
    a: &[f32],
    lda: usize,
    m: usize,
    w: &Packed,
    bias: Option<&[f32]>,
    out: &mut [f32],
) {
    let panels = w.n.div_ceil(NR);
    let mut row = 0;
    while row + MR <= m {
        let mut p = 0;
        while p + W <= panels {
            block::<MR, W>(a, lda, row, w, p, bias, out);
            p += W;
        }
        while p < panels {
            block::<MR, 1>(a, lda, row, w, p, bias, out);
            p += 1;
        }
        row += MR;
    }
    while row < m {
        let mut p = 0;
        while p + ROW_PANELS <= panels {
            block::<1, ROW_PANELS>(a, lda, row, w, p, bias, out);
            p += ROW_PANELS;
        }
        while p < panels {
            block::<1, 1>(a, lda, row, w, p, bias, out);
            p += 1;
        }
        row += 1;
    }
}

/// One `MR` rows by `P * NR` columns block of `gemm`, accumulated in registers.
/// Every index into `acc` is a constant once the loops unroll, and the rows
/// and panels are exactly `k` long, so the accumulators never touch memory
/// and the `k` loop has no bounds checks.
#[inline(always)]
fn block<const MR: usize, const P: usize>(
    a: &[f32],
    lda: usize,
    row: usize,
    w: &Packed,
    first: usize,
    bias: Option<&[f32]>,
    out: &mut [f32],
) {
    let k = w.k;
    let rows: [&[f32]; MR] = std::array::from_fn(|r| &a[(row + r) * lda..][..k]);
    let panels: [&[[f32; NR]]; P] = std::array::from_fn(|p| &w.panel(first + p)[..k]);
    let mut acc = [[[splat(0.0); Q]; P]; MR];
    for kk in 0..k {
        let x: [Lanes; MR] = std::array::from_fn(|r| splat(rows[r][kk]));
        for p in 0..P {
            let (weights, _) = panels[p][kk].as_chunks::<L>();
            for q in 0..Q {
                let weights = load(&weights[q]);
                for r in 0..MR {
                    acc[r][p][q] = madd(acc[r][p][q], x[r], weights);
                }
            }
        }
    }
    for (r, acc) in acc.iter().enumerate() {
        let line = &mut out[(row + r) * w.n..(row + r + 1) * w.n];
        for (p, acc) in acc.iter().enumerate() {
            let start = (first + p) * NR;
            let width = NR.min(w.n - start);
            let mut values = [0.0; NR];
            for (quad, &v) in values.as_chunks_mut::<L>().0.iter_mut().zip(acc) {
                store(v, quad);
            }
            if let Some(bias) = bias {
                for (value, b) in values.iter_mut().zip(&bias[start..start + width]) {
                    *value += b;
                }
            }
            line[start..start + width].copy_from_slice(&values[..width]);
        }
    }
}

/// `out[m, n] = w[m, k] · b[k, n] + bias[m]`: constant weights on the left of
/// channel-major activations (convolutions). The weights come transposed
/// (`wt` is `[k, m]`), so each `k` step reads a block's weights side by side
/// and compilers vectorize across output columns, never across `k`. `b` rows
/// are `ldb` apart.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub fn weights_left<const W: usize>(
    wt: &[f32],
    m: usize,
    k: usize,
    b: &[f32],
    ldb: usize,
    n: usize,
    bias: Option<&[f32]>,
    out: &mut [f32],
) {
    let mut row = 0;
    while row + MR <= m {
        columns::<MR, W>(wt, m, row, k, b, ldb, n, bias, out);
        row += MR;
    }
    while row < m {
        columns::<1, W>(wt, m, row, k, b, ldb, n, bias, out);
        row += 1;
    }
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn columns<const MR: usize, const W: usize>(
    wt: &[f32],
    m: usize,
    row: usize,
    k: usize,
    b: &[f32],
    ldb: usize,
    n: usize,
    bias: Option<&[f32]>,
    out: &mut [f32],
) {
    let add: [f32; MR] = std::array::from_fn(|r| bias.map_or(0.0, |b| b[row + r]));
    let mut col = 0;
    while col + W * NR <= n {
        let mut acc = [[[splat(0.0); Q]; MR]; W];
        for kk in 0..k {
            let x: [Lanes; MR] = std::array::from_fn(|r| splat(wt[kk * m + row + r]));
            let (line, _) = b[kk * ldb + col..][..W * NR].as_chunks::<L>();
            for p in 0..W {
                for q in 0..Q {
                    let values = load(&line[p * Q + q]);
                    for r in 0..MR {
                        acc[p][r][q] = madd(acc[p][r][q], x[r], values);
                    }
                }
            }
        }
        for (p, acc) in acc.iter().enumerate() {
            for (r, acc) in acc.iter().enumerate() {
                let dst = &mut out[(row + r) * n + col + p * NR..][..NR];
                for (quad, &v) in dst.as_chunks_mut::<L>().0.iter_mut().zip(acc) {
                    store(v, quad);
                    for y in quad {
                        *y += add[r];
                    }
                }
            }
        }
        col += W * NR;
    }
    while col < n {
        let width = NR.min(n - col);
        let mut acc = [[0.0f32; NR]; MR];
        for kk in 0..k {
            let line = &b[kk * ldb + col..][..width];
            for (r, acc) in acc.iter_mut().enumerate() {
                let x = wt[kk * m + row + r];
                for (a, &value) in acc.iter_mut().zip(line) {
                    *a += x * value;
                }
            }
        }
        for (r, acc) in acc.iter().enumerate() {
            for (y, &value) in out[(row + r) * n + col..][..width].iter_mut().zip(acc) {
                *y = value + add[r];
            }
        }
        col += width;
    }
}

/// Depthwise convolution over precomputed taps: `out` holds `channels *
/// pixels` values, `index` `taps` source positions per output
/// (`plan::ZERO_TAP` for padding), `w` `taps` weights per channel.
#[inline(always)]
pub fn depthwise(
    src: &[f32],
    index: &[u32],
    taps: usize,
    w: &[f32],
    bias: Option<&[f32]>,
    out: &mut [f32],
) {
    let pixels = out.len() / (w.len() / taps);
    for (o, (y, positions)) in out.iter_mut().zip(index.chunks_exact(taps)).enumerate() {
        let c = o / pixels;
        let weights = &w[c * taps..(c + 1) * taps];
        let mut acc = 0.0;
        for (&i, &weight) in positions.iter().zip(weights) {
            if i != crate::plan::ZERO_TAP {
                acc += src[i as usize] * weight;
            }
        }
        *y = acc + bias.map_or(0.0, |b| b[c]);
    }
}

/// Logistic sigmoid as the rational approximation ONNX Runtime's MLAS uses:
/// within a few float ulps of `1 / (1 + e^-x)`, without `exp`.
#[inline(always)]
pub fn sigmoid(x: f32) -> f32 {
    let x = clamp1(x, -18.0, 18.0);
    let x2 = x * x;
    let mut p = x2 * 4.370_31e-11 + 1.156_273_2e-7;
    p = p * x2 + 6.085_748_6e-5;
    p = p * x2 + 8.513_771e-3;
    p = p * x2 + 2.482_879_5e-1;
    let mut q = x2 * 6.102_474e-13 + 5.761_021_4e-9;
    q = q * x2 + 6.291_068e-6;
    q = q * x2 + 1.701_988_2e-3;
    q = q * x2 + 1.168_176_6e-1;
    q = q * x2 + 9.931_519e-1;
    clamp1(p * x / q + 0.5, 0.0, 1.0)
}

/// Hyperbolic tangent as Eigen's and MLAS's rational approximation.
#[inline(always)]
pub fn tanh(x: f32) -> f32 {
    let x = clamp1(x, -9.0, 9.0);
    let x2 = x * x;
    let mut p = x2 * -2.760_768_6e-16 + 2.000_188e-13;
    p = p * x2 + -8.604_672e-11;
    p = p * x2 + 5.122_297e-8;
    p = p * x2 + 1.485_722_4e-5;
    p = p * x2 + 6.372_619_3e-4;
    p = p * x2 + 4.893_524_6e-3;
    let mut q = x2 * 1.198_258_4e-6 + 1.185_347e-4;
    q = q * x2 + 2.268_434_6e-3;
    q = q * x2 + 4.893_525e-3;
    clamp1(p * x / q, -1.0, 1.0)
}

/// Two independent selects, which every target has as one vector
/// instruction each (`maxps`/`minps`, WebAssembly `pmax`/`pmin`). `f32::max`
/// is not one on WebAssembly, and a chained `if` does not vectorize.
#[inline(always)]
fn clamp1(x: f32, low: f32, high: f32) -> f32 {
    let x = if x < low { low } else { x };
    if x > high { high } else { x }
}

/// `dst[i] = f(src[i])`, written as a plain loop so it vectorizes.
#[inline(always)]
pub fn map(dst: &mut [f32], src: &[f32], f: impl Fn(f32) -> f32) {
    for (y, &x) in dst.iter_mut().zip(src) {
        *y = f(x);
    }
}

/// Per-row layer normalization over contiguous rows of `cols`.
#[inline(always)]
pub fn layer_norm(
    src: &[f32],
    cols: usize,
    scale: &[f32],
    bias: Option<&[f32]>,
    epsilon: f32,
    out: &mut [f32],
) {
    for (row, line) in src.chunks_exact(cols).zip(out.chunks_exact_mut(cols)) {
        let mean = row.iter().sum::<f32>() / cols as f32;
        let variance = row.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / cols as f32;
        let inverse = 1.0 / (variance + epsilon).sqrt();
        for (j, (y, x)) in line.iter_mut().zip(row).enumerate() {
            *y = (x - mean) * inverse * scale[j] + bias.map_or(0.0, |b| b[j]);
        }
    }
}

/// One direction's weights of an ONNX GRU with `linear_before_reset = 1`,
/// columns in ONNX's z, r, h gate order.
pub struct GruDirection {
    /// Input weights `[input, 3H]` and biases `[3H]`.
    pub w: Packed,
    pub wb: Vec<f32>,
    /// Recurrent weights `[H, 3H]` and biases `[3H]`.
    pub r: Packed,
    pub rb: Vec<f32>,
    pub reverse: bool,
}

/// Runs every direction over `x` (`[seq, input]`, contiguous). Directions are
/// interleaved step by step so their independent recurrences overlap.
/// `scratch` holds `dirs * (seq + 1) * 3H + dirs * H` values. `y` is
/// `[seq, dirs, H]`; `last` is `[dirs, H]`.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub fn gru<const W: usize>(
    x: &[f32],
    seq: usize,
    input: usize,
    hidden: usize,
    dirs: &[GruDirection],
    initial: Option<&[f32]>,
    scratch: &mut [f32],
    mut y: Option<&mut [f32]>,
    last: Option<&mut [f32]>,
) {
    let gates = 3 * hidden;
    let count = dirs.len();
    let (projections, rest) = scratch.split_at_mut(count * seq * gates);
    let (recurrent, state) = rest.split_at_mut(count * gates);
    let state = &mut state[..count * hidden];
    for (d, direction) in dirs.iter().enumerate() {
        gemm::<W>(
            x,
            input,
            seq,
            &direction.w,
            Some(&direction.wb),
            &mut projections[d * seq * gates..(d + 1) * seq * gates],
        );
    }
    match initial {
        Some(h) => state.copy_from_slice(&h[..count * hidden]),
        None => state.fill(0.0),
    }
    for step in 0..seq {
        for (d, direction) in dirs.iter().enumerate() {
            let t = if direction.reverse {
                seq - 1 - step
            } else {
                step
            };
            let h = &mut state[d * hidden..(d + 1) * hidden];
            let hp = &mut recurrent[d * gates..(d + 1) * gates];
            gemm::<W>(h, hidden, 1, &direction.r, Some(&direction.rb), hp);
            let xp = &projections[(d * seq + t) * gates..(d * seq + t + 1) * gates];
            let (zr, n) = hp.split_at_mut(2 * hidden);
            for (g, &x) in zr.iter_mut().zip(xp) {
                *g = sigmoid(x + *g);
            }
            for ((g, &x), &r) in n.iter_mut().zip(&xp[2 * hidden..]).zip(&zr[hidden..]) {
                *g = tanh(r * *g + x);
            }
            for ((h, &z), &n) in h.iter_mut().zip(&zr[..hidden]).zip(&*n) {
                *h = z * (*h - n) + n;
            }
            if let Some(y) = y.as_deref_mut() {
                y[(t * count + d) * hidden..(t * count + d + 1) * hidden].copy_from_slice(h);
            }
        }
    }
    if let Some(last) = last {
        last.copy_from_slice(state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rational_activations_track_the_exact_functions() {
        let mut worst = (0.0f32, 0.0f32);
        for i in -20_000..=20_000 {
            let x = i as f32 / 1000.0;
            let exact_sigmoid = (1.0 / (1.0 + (-f64::from(x)).exp())) as f32;
            worst.0 = worst.0.max((sigmoid(x) - exact_sigmoid).abs());
            worst.1 = worst.1.max((tanh(x) - f64::from(x).tanh() as f32).abs());
        }
        assert!(worst.0 < 5e-7 && worst.1 < 5e-7, "{worst:?}");
    }

    #[test]
    fn packed_gemm_matches_naive_product_for_ragged_sizes() {
        for (m, k, n) in [
            (1, 3, 1),
            (5, 7, 33),
            (4, 64, 192),
            (40, 64, 384),
            (3, 256, 70),
        ] {
            let a: Vec<f32> = (0..m * k)
                .map(|i| ((i * 37 % 101) as f32 - 50.0) / 25.0)
                .collect();
            let weight = |r: usize, c: usize| ((r * 13 + c * 7) % 23) as f32 / 11.0 - 1.0;
            let bias: Vec<f32> = (0..n).map(|c| c as f32 * 0.25).collect();
            let mut out = vec![f32::NAN; m * n];
            gemm::<2>(&a, k, m, &Packed::new(k, n, weight), Some(&bias), &mut out);
            for i in 0..m {
                for j in 0..n {
                    let expected: f64 = (0..k)
                        .map(|t| f64::from(a[i * k + t]) * f64::from(weight(t, j)))
                        .sum::<f64>()
                        + f64::from(bias[j]);
                    assert!((f64::from(out[i * n + j]) - expected).abs() < 1e-3);
                }
            }
        }
    }

    #[test]
    fn weights_left_matches_naive_product_for_ragged_sizes() {
        for (m, k, n) in [(1, 1, 1), (5, 9, 40), (64, 64, 160), (7, 3, 21)] {
            let w: Vec<f32> = (0..m * k)
                .map(|i| ((i * 29 % 53) as f32 - 26.0) / 13.0)
                .collect();
            let b: Vec<f32> = (0..k * (n + 3))
                .map(|i| ((i * 17 % 31) as f32 - 15.0) / 7.0)
                .collect();
            let bias: Vec<f32> = (0..m).map(|r| r as f32 - 2.0).collect();
            let mut out = vec![f32::NAN; m * n];
            let wt: Vec<f32> = (0..k * m).map(|i| w[(i % m) * k + i / m]).collect();
            weights_left::<2>(&wt, m, k, &b, n + 3, n, Some(&bias), &mut out);
            for i in 0..m {
                for j in 0..n {
                    let expected: f64 = (0..k)
                        .map(|t| f64::from(w[i * k + t]) * f64::from(b[t * (n + 3) + j]))
                        .sum::<f64>()
                        + f64::from(bias[i]);
                    assert!((f64::from(out[i * n + j]) - expected).abs() < 1e-3);
                }
            }
        }
    }
}
