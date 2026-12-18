//! The arithmetic. Everything here is `#[inline(always)]` so that the
//! executor's one dispatch point (`exec.rs`) compiles all of it once for the
//! baseline target and, on x86-64, once more with AVX2. Loops run over
//! fixed-size arrays so the compiler vectorizes them for SSE/AVX and
//! WebAssembly SIMD; the matrix products use explicit NEON on AArch64
//! (`lanes`), and the matrix products and activations NEON assembly on
//! 32-bit ARM (`neon32`).
//!
//! Every accumulator sums over `k` in order, one output per SIMD lane, so
//! vector width changes speed, not the arithmetic. `W` is how many `NR`-wide
//! panels one register block spans: 1 where the target has 16 vector
//! registers of 4 lanes (SSE, WebAssembly, 32-bit ARM), 2 with AVX2 and on
//! AArch64. The `W = 2` targets also fuse each multiply and add, as ONNX
//! Runtime does there (AVX2 runs with FMA); the others round after both.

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
    pub fn madd<const W: usize>(acc: Lanes, a: Lanes, b: Lanes) -> Lanes {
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

    /// `acc + a * b`: fused for `W = 2` (only ever compiled with FMA
    /// enabled), otherwise rounded after the product and after the sum.
    #[inline(always)]
    pub fn madd<const W: usize>(acc: Lanes, a: Lanes, b: Lanes) -> Lanes {
        if W == 2 {
            std::array::from_fn(|i| a[i].mul_add(b[i], acc[i]))
        } else {
            std::array::from_fn(|i| acc[i] + a[i] * b[i])
        }
    }

    #[inline(always)]
    pub fn store(v: Lanes, out: &mut [f32; L]) {
        *out = v;
    }
}

use lanes::{L, Lanes, load, madd, splat, store};

/// 32-bit ARM (Android's armeabi-v7a): stable Rust has no NEON intrinsics
/// there and the target leaves NEON off, so without this the matrix products
/// run one float at a time. These register blocks, which carry nearly all of
/// the arithmetic, are NEON assembly instead: four lanes per `vmla.f32`,
/// multiplied and added separately and summed in `k` order as on x86. The
/// only arithmetic difference is that NEON flushes subnormals to zero.
///
/// The accumulators live in q8–q15 (d16–d31). Code compiled without the `d32`
/// feature never uses those registers and the ARM calling convention lets
/// callers clobber them, so they are not declared to the compiler (which
/// cannot name them without `neon`); `available` refuses `d32` builds.
#[cfg(target_arch = "arm")]
mod neon32 {
    use super::NR;
    use std::arch::asm;

    /// Whether this CPU has NEON (every armeabi-v7a phone Android 8 runs on
    /// does). `CAPER_DENOISE_BASELINE=1` turns the blocks off for comparison.
    pub fn available() -> bool {
        static NEON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *NEON.get_or_init(|| {
            #[cfg(any(target_os = "android", target_os = "linux"))]
            {
                #[allow(unsafe_code)]
                unsafe extern "C" {
                    fn getauxval(kind: core::ffi::c_ulong) -> core::ffi::c_ulong;
                }
                const AT_HWCAP: core::ffi::c_ulong = 16;
                const HWCAP_NEON: core::ffi::c_ulong = 1 << 12;
                #[allow(unsafe_code)]
                // SAFETY: getauxval only reads the process's auxiliary vector.
                let hwcap = unsafe { getauxval(AT_HWCAP) };
                !cfg!(target_feature = "d32")
                    && std::env::var_os("CAPER_DENOISE_BASELINE").is_none()
                    && hwcap & HWCAP_NEON != 0
            }
            #[cfg(not(any(target_os = "android", target_os = "linux")))]
            false
        })
    }

    /// `gemm`'s 4-row by one-panel block: `out[r * 8 + j] = Σ rows[r][kk] *
    /// panel[kk][j]`.
    #[allow(unsafe_code)]
    pub fn rows_4x8(rows: &[&[f32]; 4], panel: &[[f32; NR]], out: &mut [f32]) {
        let k = panel.len();
        assert!(k > 0 && rows.iter().all(|r| r.len() >= k) && out.len() == 32);
        // SAFETY: NEON is present (`available`); the loads read `k` floats of
        // each row and `k` panel rows, all in bounds (asserted above); the
        // stores write the 32 floats of `out`.
        unsafe {
            asm!(
                ".fpu neon",
                "vmov.i32 q8, #0",
                "vmov.i32 q9, #0",
                "vmov.i32 q10, #0",
                "vmov.i32 q11, #0",
                "vmov.i32 q12, #0",
                "vmov.i32 q13, #0",
                "vmov.i32 q14, #0",
                "vmov.i32 q15, #0",
                "2:",
                "vld1.32 {{d0[0]}}, [{x0}]!",
                "vld1.32 {{d0[1]}}, [{x1}]!",
                "vld1.32 {{d1[0]}}, [{x2}]!",
                "vld1.32 {{d1[1]}}, [{x3}]!",
                "vld1.32 {{d2-d5}}, [{w}]!",
                "vmla.f32 q8, q1, d0[0]",
                "vmla.f32 q9, q2, d0[0]",
                "vmla.f32 q10, q1, d0[1]",
                "vmla.f32 q11, q2, d0[1]",
                "vmla.f32 q12, q1, d1[0]",
                "vmla.f32 q13, q2, d1[0]",
                "vmla.f32 q14, q1, d1[1]",
                "vmla.f32 q15, q2, d1[1]",
                "subs {k}, {k}, #1",
                "bne 2b",
                "vst1.32 {{d16-d19}}, [{out}]!",
                "vst1.32 {{d20-d23}}, [{out}]!",
                "vst1.32 {{d24-d27}}, [{out}]!",
                "vst1.32 {{d28-d31}}, [{out}]",
                k = inout(reg) k => _,
                x0 = inout(reg) rows[0].as_ptr() => _,
                x1 = inout(reg) rows[1].as_ptr() => _,
                x2 = inout(reg) rows[2].as_ptr() => _,
                x3 = inout(reg) rows[3].as_ptr() => _,
                w = inout(reg) panel.as_ptr() => _,
                out = inout(reg) out.as_mut_ptr() => _,
                out("d0") _, out("d1") _, out("d2") _, out("d3") _, out("d4") _, out("d5") _,
                options(nostack),
            );
        }
    }

    /// `gemm`'s one-row by four-panel block (the GRU recurrences):
    /// `out[p * 8 + j] = Σ x[kk] * panels[p][kk][j]`.
    #[allow(unsafe_code)]
    pub fn row_1x32(x: &[f32], panels: &[&[[f32; NR]]; 4], out: &mut [f32]) {
        let k = x.len();
        assert!(k > 0 && panels.iter().all(|p| p.len() >= k) && out.len() == 32);
        // SAFETY: as `rows_4x8`: `k` floats of `x` and `k` rows of each panel.
        unsafe {
            asm!(
                ".fpu neon",
                "vmov.i32 q8, #0",
                "vmov.i32 q9, #0",
                "vmov.i32 q10, #0",
                "vmov.i32 q11, #0",
                "vmov.i32 q12, #0",
                "vmov.i32 q13, #0",
                "vmov.i32 q14, #0",
                "vmov.i32 q15, #0",
                "2:",
                "vld1.32 {{d0[0]}}, [{x}]!",
                "vld1.32 {{d2-d5}}, [{w0}]!",
                "vld1.32 {{d6-d9}}, [{w1}]!",
                "vmla.f32 q8, q1, d0[0]",
                "vmla.f32 q9, q2, d0[0]",
                "vld1.32 {{d2-d5}}, [{w2}]!",
                "vmla.f32 q10, q3, d0[0]",
                "vmla.f32 q11, q4, d0[0]",
                "vld1.32 {{d6-d9}}, [{w3}]!",
                "vmla.f32 q12, q1, d0[0]",
                "vmla.f32 q13, q2, d0[0]",
                "vmla.f32 q14, q3, d0[0]",
                "vmla.f32 q15, q4, d0[0]",
                "subs {k}, {k}, #1",
                "bne 2b",
                "vst1.32 {{d16-d19}}, [{out}]!",
                "vst1.32 {{d20-d23}}, [{out}]!",
                "vst1.32 {{d24-d27}}, [{out}]!",
                "vst1.32 {{d28-d31}}, [{out}]",
                k = inout(reg) k => _,
                x = inout(reg) x.as_ptr() => _,
                w0 = inout(reg) panels[0].as_ptr() => _,
                w1 = inout(reg) panels[1].as_ptr() => _,
                w2 = inout(reg) panels[2].as_ptr() => _,
                w3 = inout(reg) panels[3].as_ptr() => _,
                out = inout(reg) out.as_mut_ptr() => _,
                out("d0") _, out("d1") _, out("d2") _, out("d3") _, out("d4") _,
                out("d5") _, out("d6") _, out("d7") _, out("d8") _, out("d9") _,
                options(nostack),
            );
        }
    }

    /// The sigmoid's coefficients, then its clamps, as `activation!` reads
    /// them from d8–d15: P0–P4, Q0–Q5, -18, 18, 0.5, 0, 1.
    const SIGMOID: [f32; 16] = {
        let (p, q) = (super::SIGMOID_P, super::SIGMOID_Q);
        [
            p[0], p[1], p[2], p[3], p[4], q[0], q[1], q[2], q[3], q[4], q[5], -18.0, 18.0, 0.5,
            0.0, 1.0,
        ]
    };
    /// T0–T6, U0–U3, -9, 9, -1, 1.
    const TANH: [f32; 16] = {
        let (p, q) = (super::TANH_P, super::TANH_Q);
        [
            p[0], p[1], p[2], p[3], p[4], p[5], p[6], q[0], q[1], q[2], q[3], -9.0, 9.0, -1.0, 1.0,
            0.0,
        ]
    };

    /// Four lanes at a time: load and clamp `x` (q0), square it (q1), run
    /// `$body`, which leaves the result in q3, and store it. The polynomials
    /// multiply and add separately as the scalar versions do; the division
    /// is a reciprocal estimate refined twice (AArch32 NEON has no divide), as
    /// in ONNX Runtime's 32-bit ARM kernels.
    macro_rules! activation {
        ($table:expr, $dst:expr, $src:expr, $($body:literal),* $(,)?) => {{
            let len = $dst.len();
            let groups = $src.map_or(len, |s: &[f32]| s.len().min(len)) / 4;
            if groups > 0 {
                let to = $dst.as_mut_ptr();
                let from = $src.map_or(to.cast_const(), |s: &[f32]| s.as_ptr());
                #[allow(unsafe_code)]
                // SAFETY: NEON is present (`available`); `groups * 4` floats
                // are read from `from` and written to `to`, both in bounds;
                // `to` may equal `from` (in place), never otherwise overlap.
                unsafe {
                    asm!(
                        ".fpu neon",
                        "vld1.32 {{d8-d11}}, [{c}]!",
                        "vld1.32 {{d12-d15}}, [{c}]",
                        "2:",
                        "vld1.32 {{d0-d1}}, [{src}]!",
                        "vdup.32 q1, d13[1]",
                        "vmax.f32 q0, q0, q1",
                        "vdup.32 q1, d14[0]",
                        "vmin.f32 q0, q0, q1",
                        "vmul.f32 q1, q0, q0",
                        $($body,)*
                        "vst1.32 {{d6-d7}}, [{dst}]!",
                        "subs {n}, {n}, #1",
                        "bne 2b",
                        c = inout(reg) $table.as_ptr() => _,
                        src = inout(reg) from => _,
                        dst = inout(reg) to => _,
                        n = inout(reg) groups => _,
                        out("d0") _, out("d1") _, out("d2") _, out("d3") _, out("d4") _,
                        out("d5") _, out("d6") _, out("d7") _, out("d8") _, out("d9") _,
                        out("d10") _, out("d11") _, out("d12") _, out("d13") _,
                        out("d14") _, out("d15") _,
                        options(nostack),
                    );
                }
            }
            groups * 4
        }};
    }

    /// `kernels::sigmoid` over the longest multiple of 4 floats; returns how
    /// many it did.
    pub fn sigmoid(dst: &mut [f32], src: Option<&[f32]>) -> usize {
        activation!(
            SIGMOID,
            dst,
            src,
            "vdup.32 q2, d8[1]",
            "vmla.f32 q2, q1, d8[0]",
            "vdup.32 q3, d9[0]",
            "vmla.f32 q3, q2, q1",
            "vdup.32 q2, d9[1]",
            "vmla.f32 q2, q3, q1",
            "vdup.32 q3, d10[0]",
            "vmla.f32 q3, q2, q1",
            "vdup.32 q2, d11[0]",
            "vmla.f32 q2, q1, d10[1]",
            "vdup.32 q8, d11[1]",
            "vmla.f32 q8, q2, q1",
            "vdup.32 q2, d12[0]",
            "vmla.f32 q2, q8, q1",
            "vdup.32 q8, d12[1]",
            "vmla.f32 q8, q2, q1",
            "vdup.32 q2, d13[0]",
            "vmla.f32 q2, q8, q1",
            "vmul.f32 q3, q3, q0",
            "vrecpe.f32 q8, q2",
            "vrecps.f32 q9, q2, q8",
            "vmul.f32 q8, q8, q9",
            "vrecps.f32 q9, q2, q8",
            "vmul.f32 q8, q8, q9",
            "vmul.f32 q3, q3, q8",
            "vdup.32 q9, d14[1]",
            "vadd.f32 q3, q3, q9",
            "vdup.32 q9, d15[0]",
            "vmax.f32 q3, q3, q9",
            "vdup.32 q9, d15[1]",
            "vmin.f32 q3, q3, q9",
        )
    }

    /// `kernels::tanh`, as `sigmoid`.
    pub fn tanh(dst: &mut [f32], src: Option<&[f32]>) -> usize {
        activation!(
            TANH,
            dst,
            src,
            "vdup.32 q2, d8[1]",
            "vmla.f32 q2, q1, d8[0]",
            "vdup.32 q3, d9[0]",
            "vmla.f32 q3, q2, q1",
            "vdup.32 q2, d9[1]",
            "vmla.f32 q2, q3, q1",
            "vdup.32 q3, d10[0]",
            "vmla.f32 q3, q2, q1",
            "vdup.32 q2, d10[1]",
            "vmla.f32 q2, q3, q1",
            "vdup.32 q3, d11[0]",
            "vmla.f32 q3, q2, q1",
            "vdup.32 q2, d12[0]",
            "vmla.f32 q2, q1, d11[1]",
            "vdup.32 q8, d12[1]",
            "vmla.f32 q8, q2, q1",
            "vdup.32 q2, d13[0]",
            "vmla.f32 q2, q8, q1",
            "vmul.f32 q3, q3, q0",
            "vrecpe.f32 q8, q2",
            "vrecps.f32 q9, q2, q8",
            "vmul.f32 q8, q8, q9",
            "vrecps.f32 q9, q2, q8",
            "vmul.f32 q8, q8, q9",
            "vmul.f32 q3, q3, q8",
            "vdup.32 q9, d14[1]",
            "vmax.f32 q3, q3, q9",
            "vdup.32 q9, d15[0]",
            "vmin.f32 q3, q3, q9",
        )
    }

    /// `weights_left`'s 4-row by 8-column block: `out[r * 8 + j] =
    /// Σ wt[kk * m + r] * b[kk * ldb + j]`, with `wt` and `b` starting at the
    /// block.
    #[allow(unsafe_code)]
    pub fn columns_4x8(wt: &[f32], m: usize, b: &[f32], ldb: usize, k: usize, out: &mut [f32]) {
        assert!(k > 0 && out.len() == 32);
        let wt = &wt[..(k - 1) * m + 4];
        let b = &b[..(k - 1) * ldb + NR];
        // SAFETY: as `rows_4x8`: the loads read 4 floats every `m` and 8 every
        // `ldb`, `k` times, inside the slices just bounded.
        unsafe {
            asm!(
                ".fpu neon",
                "vmov.i32 q8, #0",
                "vmov.i32 q9, #0",
                "vmov.i32 q10, #0",
                "vmov.i32 q11, #0",
                "vmov.i32 q12, #0",
                "vmov.i32 q13, #0",
                "vmov.i32 q14, #0",
                "vmov.i32 q15, #0",
                "2:",
                "vld1.32 {{d0-d1}}, [{x}], {xs}",
                "vld1.32 {{d2-d5}}, [{w}], {ws}",
                "vmla.f32 q8, q1, d0[0]",
                "vmla.f32 q9, q2, d0[0]",
                "vmla.f32 q10, q1, d0[1]",
                "vmla.f32 q11, q2, d0[1]",
                "vmla.f32 q12, q1, d1[0]",
                "vmla.f32 q13, q2, d1[0]",
                "vmla.f32 q14, q1, d1[1]",
                "vmla.f32 q15, q2, d1[1]",
                "subs {k}, {k}, #1",
                "bne 2b",
                "vst1.32 {{d16-d19}}, [{out}]!",
                "vst1.32 {{d20-d23}}, [{out}]!",
                "vst1.32 {{d24-d27}}, [{out}]!",
                "vst1.32 {{d28-d31}}, [{out}]",
                k = inout(reg) k => _,
                x = inout(reg) wt.as_ptr() => _,
                xs = in(reg) m * 4,
                w = inout(reg) b.as_ptr() => _,
                ws = in(reg) ldb * 4,
                out = inout(reg) out.as_mut_ptr() => _,
                out("d0") _, out("d1") _, out("d2") _, out("d3") _, out("d4") _, out("d5") _,
                options(nostack),
            );
        }
    }
}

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
            block::<MR, W, W>(a, lda, row, w, p, bias, out);
            p += W;
        }
        while p < panels {
            block::<MR, 1, W>(a, lda, row, w, p, bias, out);
            p += 1;
        }
        row += MR;
    }
    while row < m {
        let mut p = 0;
        while p + ROW_PANELS <= panels {
            block::<1, ROW_PANELS, W>(a, lda, row, w, p, bias, out);
            p += ROW_PANELS;
        }
        while p < panels {
            block::<1, 1, W>(a, lda, row, w, p, bias, out);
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
fn block<const MR: usize, const P: usize, const W: usize>(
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
    #[cfg(target_arch = "arm")]
    let done = k > 0
        && neon32::available()
        && match (
            <&[&[f32]; 4]>::try_from(&rows[..]),
            <&[_; 4]>::try_from(&panels[..]),
        ) {
            (Ok(rows), _) if P == 1 => {
                let out = acc.as_flattened_mut().as_flattened_mut();
                neon32::rows_4x8(rows, panels[0], out.as_flattened_mut());
                true
            }
            (_, Ok(four)) if MR == 1 => {
                let out = acc.as_flattened_mut().as_flattened_mut();
                neon32::row_1x32(rows[0], four, out.as_flattened_mut());
                true
            }
            _ => false,
        };
    #[cfg(not(target_arch = "arm"))]
    let done = false;
    if !done {
        for kk in 0..k {
            let x: [Lanes; MR] = std::array::from_fn(|r| splat(rows[r][kk]));
            for p in 0..P {
                let (weights, _) = panels[p][kk].as_chunks::<L>();
                for q in 0..Q {
                    let weights = load(&weights[q]);
                    for r in 0..MR {
                        acc[r][p][q] = madd::<W>(acc[r][p][q], x[r], weights);
                    }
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
        #[cfg(target_arch = "arm")]
        let done = MR == 4 && W == 1 && k > 0 && neon32::available() && {
            let out = acc.as_flattened_mut().as_flattened_mut();
            neon32::columns_4x8(&wt[row..], m, &b[col..], ldb, k, out.as_flattened_mut());
            true
        };
        #[cfg(not(target_arch = "arm"))]
        let done = false;
        if !done {
            for kk in 0..k {
                let x: [Lanes; MR] = std::array::from_fn(|r| splat(wt[kk * m + row + r]));
                let (line, _) = b[kk * ldb + col..][..W * NR].as_chunks::<L>();
                for p in 0..W {
                    for q in 0..Q {
                        let values = load(&line[p * Q + q]);
                        for r in 0..MR {
                            acc[p][r][q] = madd::<W>(acc[p][r][q], x[r], values);
                        }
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
    let channels = out
        .chunks_exact_mut(pixels)
        .zip(index.chunks_exact(pixels * taps));
    for (c, ((out, index), weights)) in channels.zip(w.chunks_exact(taps)).enumerate() {
        let add = bias.map_or(0.0, |b| b[c]);
        for (y, positions) in out.iter_mut().zip(index.chunks_exact(taps)) {
            let mut acc = 0.0;
            for (&i, &weight) in positions.iter().zip(weights) {
                if i != crate::plan::ZERO_TAP {
                    acc += src[i as usize] * weight;
                }
            }
            *y = acc + add;
        }
    }
}

/// Sigmoid's rational approximation, as ONNX Runtime's MLAS: numerator and
/// denominator coefficients in `x²`, highest power first.
const SIGMOID_P: [f32; 5] = [
    4.370_31e-11,
    1.156_273_2e-7,
    6.085_748_6e-5,
    8.513_771e-3,
    2.482_879_5e-1,
];
const SIGMOID_Q: [f32; 6] = [
    6.102_474e-13,
    5.761_021_4e-9,
    6.291_068e-6,
    1.701_988_2e-3,
    1.168_176_6e-1,
    9.931_519e-1,
];
/// The hyperbolic tangent's, as Eigen's and MLAS's.
const TANH_P: [f32; 7] = [
    -2.760_768_6e-16,
    2.000_188e-13,
    -8.604_672e-11,
    5.122_297e-8,
    1.485_722_4e-5,
    6.372_619_3e-4,
    4.893_524_6e-3,
];
const TANH_Q: [f32; 4] = [1.198_258_4e-6, 1.185_347e-4, 2.268_434_6e-3, 4.893_525e-3];

/// `c[0] x2^(n-1) + … + c[n-1]`, multiplying and adding separately.
#[inline(always)]
fn horner(x2: f32, c: &[f32]) -> f32 {
    let mut p = x2 * c[0] + c[1];
    for &c in &c[2..] {
        p = p * x2 + c;
    }
    p
}

/// Logistic sigmoid: within a few float ulps of `1 / (1 + e^-x)`, without
/// `exp`.
#[inline(always)]
pub fn sigmoid(x: f32) -> f32 {
    let x = clamp1(x, -18.0, 18.0);
    let x2 = x * x;
    clamp1(
        horner(x2, &SIGMOID_P) * x / horner(x2, &SIGMOID_Q) + 0.5,
        0.0,
        1.0,
    )
}

/// Hyperbolic tangent.
#[inline(always)]
pub fn tanh(x: f32) -> f32 {
    let x = clamp1(x, -9.0, 9.0);
    let x2 = x * x;
    clamp1(horner(x2, &TANH_P) * x / horner(x2, &TANH_Q), -1.0, 1.0)
}

/// `sigmoid` over `src` into `dst`, or over `dst` in place.
#[inline(always)]
pub fn sigmoid_all(dst: &mut [f32], src: Option<&[f32]>) {
    #[cfg(target_arch = "arm")]
    let done = if neon32::available() {
        neon32::sigmoid(dst, src)
    } else {
        0
    };
    #[cfg(not(target_arch = "arm"))]
    let done = 0;
    match src {
        Some(src) => map(&mut dst[done..], &src[done..], sigmoid),
        None => dst[done..].iter_mut().for_each(|v| *v = sigmoid(*v)),
    }
}

/// `tanh` over `src` into `dst`, or over `dst` in place.
#[inline(always)]
pub fn tanh_all(dst: &mut [f32], src: Option<&[f32]>) {
    #[cfg(target_arch = "arm")]
    let done = if neon32::available() {
        neon32::tanh(dst, src)
    } else {
        0
    };
    #[cfg(not(target_arch = "arm"))]
    let done = 0;
    match src {
        Some(src) => map(&mut dst[done..], &src[done..], tanh),
        None => dst[done..].iter_mut().for_each(|v| *v = tanh(*v)),
    }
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

/// Runs every direction over `x` (`[seq, input]`, contiguous). Directions
/// run one after the other, so one direction's recurrent weights stay in the
/// L1 cache.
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
    for (d, direction) in dirs.iter().enumerate() {
        for step in 0..seq {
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
                *g += x;
            }
            sigmoid_all(zr, None);
            for ((g, &x), &r) in n.iter_mut().zip(&xp[2 * hidden..]).zip(&zr[hidden..]) {
                *g = r * *g + x;
            }
            tanh_all(n, None);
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
        let xs: Vec<f32> = (-20_000..=20_000).map(|i| i as f32 / 1000.0).collect();
        // The slice versions (NEON on 32-bit ARM) in place and from a source.
        let mut sigmoids = xs.clone();
        sigmoid_all(&mut sigmoids, None);
        let mut tanhs = vec![f32::NAN; xs.len()];
        tanh_all(&mut tanhs, Some(&xs));
        let mut worst = [0.0f32; 4];
        for (i, &x) in xs.iter().enumerate() {
            let exact_sigmoid = (1.0 / (1.0 + (-f64::from(x)).exp())) as f32;
            let exact_tanh = f64::from(x).tanh() as f32;
            worst[0] = worst[0].max((sigmoid(x) - exact_sigmoid).abs());
            worst[1] = worst[1].max((tanh(x) - exact_tanh).abs());
            worst[2] = worst[2].max((sigmoids[i] - exact_sigmoid).abs());
            worst[3] = worst[3].max((tanhs[i] - exact_tanh).abs());
        }
        assert!(worst.iter().all(|&w| w < 5e-7), "{worst:?}");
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
            let packed = Packed::new(k, n, weight);
            let mut out = vec![f32::NAN; m * n];
            gemm::<1>(&a, k, m, &packed, Some(&bias), &mut out);
            let mut wide = vec![f32::NAN; m * n];
            gemm::<2>(&a, k, m, &packed, Some(&bias), &mut wide);
            for i in 0..m {
                for j in 0..n {
                    let expected: f64 = (0..k)
                        .map(|t| f64::from(a[i * k + t]) * f64::from(weight(t, j)))
                        .sum::<f64>()
                        + f64::from(bias[j]);
                    for got in [out[i * n + j], wide[i * n + j]] {
                        assert!((f64::from(got) - expected).abs() < 1e-3);
                    }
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
            weights_left::<1>(&wt, m, k, &b, n + 3, n, Some(&bias), &mut out);
            let mut wide = vec![f32::NAN; m * n];
            weights_left::<2>(&wt, m, k, &b, n + 3, n, Some(&bias), &mut wide);
            for i in 0..m {
                for j in 0..n {
                    let expected: f64 = (0..k)
                        .map(|t| f64::from(w[i * k + t]) * f64::from(b[t * (n + 3) + j]))
                        .sum::<f64>()
                        + f64::from(bias[i]);
                    for got in [out[i * n + j], wide[i * n + j]] {
                        assert!((f64::from(got) - expected).abs() < 1e-3);
                    }
                }
            }
        }
    }
}
