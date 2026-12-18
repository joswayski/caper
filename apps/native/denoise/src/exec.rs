//! Runs a compiled plan. Each `Session` owns its buffers; the plan and its
//! weights are shared read-only between sessions.

use crate::kernels;
use crate::plan::{At, Base, Iter, MapOp, Plan, Step, ZERO_TAP};
use std::sync::Arc;

/// Panels per register block (`kernels`): AArch64's 32 NEON registers hold
/// two; SSE's and WebAssembly's 16 hold one.
const BASELINE_WIDTH: usize = if cfg!(target_arch = "aarch64") { 2 } else { 1 };

/// Loop nests deeper than this are rejected when the plan is compiled.
pub const MAX_RANK: usize = 8;

pub struct Session {
    plan: Arc<Plan>,
    buffers: Vec<Vec<f32>>,
}

impl Session {
    pub fn new(plan: Arc<Plan>) -> Self {
        let buffers = plan.buffer_sizes.iter().map(|&n| vec![0.0; n]).collect();
        Self { plan, buffers }
    }

    pub fn input_mut(&mut self, index: usize) -> &mut [f32] {
        let (_, buffer, len) = self.plan.inputs[index];
        &mut self.buffers[buffer][..len]
    }

    pub fn output(&self, index: usize) -> &[f32] {
        let (_, buffer, len) = self.plan.outputs[index];
        &self.buffers[buffer][..len]
    }

    /// Copies an output into an input, as a recurrent state's next value.
    pub fn feed_back(&mut self, output: usize, input: usize) {
        let (_, from, len) = self.plan.outputs[output];
        let (_, to, to_len) = self.plan.inputs[input];
        assert!(
            from != to && len == to_len,
            "feedback needs distinct buffers of equal size"
        );
        let source = std::mem::take(&mut self.buffers[from]);
        self.buffers[to][..len].copy_from_slice(&source[..len]);
        self.buffers[from] = source;
    }

    pub fn run(&mut self) {
        #[cfg(target_arch = "x86_64")]
        if avx2() {
            #[allow(unsafe_code)]
            // SAFETY: the CPU reports AVX2 and FMA, the only requirements of `run_avx2`.
            unsafe {
                run_avx2(&self.plan, &mut self.buffers)
            };
            return;
        }
        run_steps::<BASELINE_WIDTH>(&self.plan, &mut self.buffers);
    }
}

#[cfg(target_arch = "x86_64")]
fn avx2() -> bool {
    use std::sync::OnceLock;
    static DETECTED: OnceLock<bool> = OnceLock::new();
    *DETECTED.get_or_init(|| {
        std::env::var_os("CAPER_DENOISE_BASELINE").is_none()
            && std::is_x86_feature_detected!("avx2")
            && std::is_x86_feature_detected!("fma")
    })
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
fn run_avx2(plan: &Plan, buffers: &mut [Vec<f32>]) {
    run_steps::<2>(plan, buffers);
}

#[inline(always)]
fn run_steps<const W: usize>(plan: &Plan, buffers: &mut [Vec<f32>]) {
    for step in &plan.steps {
        run_step::<W>(plan, buffers, step);
    }
}

fn read<'a>(plan: &'a Plan, buffers: &'a [Vec<f32>], at: At) -> &'a [f32] {
    match at.base {
        Base::Buf(b) => &buffers[b][at.offset..],
        Base::Const(c) => &plan.consts[c][at.offset..],
    }
}

/// Moves a destination buffer out so the step can read the others; steps
/// never read the buffer they write.
fn take(buffers: &mut [Vec<f32>], at: At) -> Vec<f32> {
    let Base::Buf(b) = at.base else {
        unreachable!("constant destination")
    };
    std::mem::take(&mut buffers[b])
}

fn put(buffers: &mut [Vec<f32>], at: At, buffer: Vec<f32>) {
    let Base::Buf(b) = at.base else {
        unreachable!()
    };
    buffers[b] = buffer;
}

#[inline(always)]
fn run_step<const W: usize>(plan: &Plan, buffers: &mut [Vec<f32>], step: &Step) {
    match step {
        Step::Map {
            op,
            dst,
            a,
            b,
            iter,
        } => {
            let mut out = take(buffers, *dst);
            map(
                *op,
                &mut out[dst.offset..],
                read(plan, buffers, *a),
                read(plan, buffers, *b),
                iter,
            );
            put(buffers, *dst, out);
        }
        Step::Gemm {
            a,
            lda,
            m,
            w,
            bias,
            dst,
        } => {
            let mut out = take(buffers, *dst);
            let w = &plan.packed[*w];
            let bias = bias.map(|b| &read(plan, buffers, b)[..w.n]);
            kernels::gemm::<W>(
                read(plan, buffers, *a),
                *lda,
                *m,
                w,
                bias,
                &mut out[dst.offset..dst.offset + m * w.n],
            );
            put(buffers, *dst, out);
        }
        Step::WeightsLeft {
            w,
            m,
            k,
            b,
            ldb,
            n,
            bias,
            dst,
        } => {
            let mut out = take(buffers, *dst);
            let bias = bias.map(|bias| &read(plan, buffers, bias)[..*m]);
            kernels::weights_left::<W>(
                read(plan, buffers, *w),
                *m,
                *k,
                read(plan, buffers, *b),
                *ldb,
                *n,
                bias,
                &mut out[dst.offset..dst.offset + m * n],
            );
            put(buffers, *dst, out);
        }
        Step::Gather { src, index, dst } => {
            let mut out = take(buffers, *dst);
            let src = read(plan, buffers, *src);
            for (y, &i) in out[dst.offset..dst.offset + index.len()]
                .iter_mut()
                .zip(index)
            {
                *y = if i == ZERO_TAP { 0.0 } else { src[i as usize] };
            }
            put(buffers, *dst, out);
        }
        Step::Depthwise {
            src,
            index,
            taps,
            w,
            bias,
            dst,
        } => {
            let mut out = take(buffers, *dst);
            let len = index.len() / taps;
            kernels::depthwise(
                read(plan, buffers, *src),
                index,
                *taps,
                read(plan, buffers, *w),
                bias.map(|b| read(plan, buffers, b)),
                &mut out[dst.offset..dst.offset + len],
            );
            put(buffers, *dst, out);
        }
        Step::LayerNorm {
            src,
            cols,
            len,
            scale,
            bias,
            epsilon,
            dst,
        } => {
            let mut out = take(buffers, *dst);
            kernels::layer_norm(
                &read(plan, buffers, *src)[..*len],
                *cols,
                read(plan, buffers, *scale),
                bias.map(|b| read(plan, buffers, b)),
                *epsilon,
                &mut out[dst.offset..dst.offset + len],
            );
            put(buffers, *dst, out);
        }
        Step::Gru {
            x,
            seq,
            input,
            hidden,
            gru,
            initial,
            scratch,
            y,
            last,
        } => {
            let directions = &plan.grus[*gru];
            let dirs = directions.len();
            let mut scratch_buffer = take(buffers, *scratch);
            let mut y_buffer = y.map(|y| take(buffers, y));
            let mut last_buffer = last.map(|l| take(buffers, l));
            kernels::gru::<W>(
                &read(plan, buffers, *x)[..seq * input],
                *seq,
                *input,
                *hidden,
                directions,
                initial.map(|h| read(plan, buffers, h)),
                &mut scratch_buffer[scratch.offset..],
                y_buffer
                    .as_mut()
                    .zip(*y)
                    .map(|(b, at)| &mut b[at.offset..at.offset + seq * dirs * hidden]),
                last_buffer
                    .as_mut()
                    .zip(*last)
                    .map(|(b, at)| &mut b[at.offset..at.offset + dirs * hidden]),
            );
            put(buffers, *scratch, scratch_buffer);
            if let (Some(at), Some(b)) = (y, y_buffer) {
                put(buffers, *at, b);
            }
            if let (Some(at), Some(b)) = (last, last_buffer) {
                put(buffers, *at, b);
            }
        }
    }
}

#[inline(always)]
fn map(op: MapOp, dst: &mut [f32], a: &[f32], b: &[f32], iter: &Iter) {
    match op {
        MapOp::Copy => unary(dst, a, iter, |x| x),
        MapOp::Zero => walk(iter, |inner, [sd, ..], [od, ..]| {
            for i in 0..inner {
                dst[(od as isize + i as isize * sd) as usize] = 0.0;
            }
        }),
        MapOp::Accumulate => binary(dst, a, &[], iter, |x, acc| acc + x, true),
        MapOp::Add => binary(dst, a, b, iter, |x, y| x + y, false),
        MapOp::Sub => binary(dst, a, b, iter, |x, y| x - y, false),
        MapOp::Mul => binary(dst, a, b, iter, |x, y| x * y, false),
        MapOp::Div => binary(dst, a, b, iter, |x, y| x / y, false),
        MapOp::Pow => binary(dst, a, b, iter, f32::powf, false),
        MapOp::Square => unary(dst, a, iter, |x| x * x),
        MapOp::Sqrt => unary(dst, a, iter, f32::sqrt),
        MapOp::Log => unary(dst, a, iter, f32::ln),
        MapOp::Relu => unary(dst, a, iter, |x| if x < 0.0 { 0.0 } else { x }),
        MapOp::Sigmoid => activation(dst, a, iter, kernels::sigmoid, kernels::sigmoid_all),
        MapOp::Tanh => activation(dst, a, iter, kernels::tanh, kernels::tanh_all),
    }
}

/// An activation over a contiguous run (the planner gives every activation a
/// fresh dense destination).
#[inline(always)]
fn activation(
    dst: &mut [f32],
    a: &[f32],
    iter: &Iter,
    f: impl Fn(f32) -> f32,
    all: impl Fn(&mut [f32], Option<&[f32]>),
) {
    walk(iter, |inner, [sd, sa, _], [od, oa, _]| {
        if sd == 1 && sa == 1 {
            all(&mut dst[od..od + inner], Some(&a[oa..oa + inner]));
        } else {
            for i in 0..inner {
                dst[(od as isize + i as isize * sd) as usize] =
                    f(a[(oa as isize + i as isize * sa) as usize]);
            }
        }
    });
}

#[inline(always)]
fn unary(dst: &mut [f32], a: &[f32], iter: &Iter, f: impl Fn(f32) -> f32) {
    walk(iter, |inner, [sd, sa, _], [od, oa, _]| {
        if sd == 1 && sa == 1 {
            for (y, &x) in dst[od..od + inner].iter_mut().zip(&a[oa..oa + inner]) {
                *y = f(x);
            }
        } else {
            for i in 0..inner {
                dst[(od as isize + i as isize * sd) as usize] =
                    f(a[(oa as isize + i as isize * sa) as usize]);
            }
        }
    });
}

/// `dst = f(a, b)`; with `b_is_dst`, `b` is the destination's current value.
#[inline(always)]
fn binary(
    dst: &mut [f32],
    a: &[f32],
    b: &[f32],
    iter: &Iter,
    f: impl Fn(f32, f32) -> f32,
    b_is_dst: bool,
) {
    walk(iter, |inner, [sd, sa, sb], [od, oa, ob]| {
        if b_is_dst {
            if sd == 0 {
                let mut acc = dst[od];
                for i in 0..inner {
                    acc = f(a[(oa as isize + i as isize * sa) as usize], acc);
                }
                dst[od] = acc;
            } else {
                for i in 0..inner {
                    let at = (od as isize + i as isize * sd) as usize;
                    dst[at] = f(a[(oa as isize + i as isize * sa) as usize], dst[at]);
                }
            }
        } else if sd == 1 && sa == 1 && sb == 1 {
            for ((y, &x), &z) in dst[od..od + inner]
                .iter_mut()
                .zip(&a[oa..oa + inner])
                .zip(&b[ob..ob + inner])
            {
                *y = f(x, z);
            }
        } else if sd == 1 && sa == 1 && sb == 0 {
            let z = b[ob];
            for (y, &x) in dst[od..od + inner].iter_mut().zip(&a[oa..oa + inner]) {
                *y = f(x, z);
            }
        } else if sd == 1 && sa == 0 && sb == 1 {
            let x = a[oa];
            for (y, &z) in dst[od..od + inner].iter_mut().zip(&b[ob..ob + inner]) {
                *y = f(x, z);
            }
        } else {
            for i in 0..inner {
                let i = i as isize;
                dst[(od as isize + i * sd) as usize] = f(
                    a[(oa as isize + i * sa) as usize],
                    b[(ob as isize + i * sb) as usize],
                );
            }
        }
    });
}

/// Calls `inner(len, strides, offsets)` for each innermost run of `iter`.
#[inline(always)]
fn walk(iter: &Iter, mut inner: impl FnMut(usize, [isize; 3], [usize; 3])) {
    let rank = iter.dims.len();
    if rank == 0 {
        inner(1, [1, 1, 1], [0, 0, 0]);
        return;
    }
    let len = iter.dims[rank - 1];
    let strides = iter.strides[rank - 1];
    let outer = &iter.dims[..rank - 1];
    let mut index = [0usize; MAX_RANK];
    let mut offsets = [0isize; 3];
    loop {
        inner(len, strides, offsets.map(|o| o as usize));
        let mut d = outer.len();
        loop {
            if d == 0 {
                return;
            }
            d -= 1;
            index[d] += 1;
            for (o, offset) in offsets.iter_mut().enumerate() {
                *offset += iter.strides[d][o];
            }
            if index[d] < outer[d] {
                break;
            }
            for (o, offset) in offsets.iter_mut().enumerate() {
                *offset -= iter.strides[d][o] * outer[d] as isize;
            }
            index[d] = 0;
        }
    }
}
