//! Compiles a static ONNX graph into a flat list of steps over reusable
//! buffers. Shapes are fixed at load, so every layout decision is made once:
//! Transpose, Slice, Split, Gather, Squeeze and Unsqueeze become strided views
//! of existing data, Reshape is free when its input is contiguous, weights are
//! packed for the kernels, and intermediate buffers are shared by liveness.

use crate::kernels::{GruDirection, Packed};
use crate::onnx::{self, Data};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Base {
    Buf(usize),
    Const(usize),
}

/// A buffer position the kernels read or write.
#[derive(Clone, Copy, Debug)]
pub struct At {
    pub base: Base,
    pub offset: usize,
}

#[derive(Clone, Debug)]
struct View {
    base: Base,
    offset: usize,
    shape: Vec<usize>,
    strides: Vec<isize>,
}

impl View {
    fn dense(base: Base, offset: usize, shape: Vec<usize>) -> Self {
        let strides = dense_strides(&shape);
        Self {
            base,
            offset,
            shape,
            strides,
        }
    }

    fn len(&self) -> usize {
        self.shape.iter().product()
    }

    fn is_dense(&self) -> bool {
        let mut expected = 1isize;
        for (&dim, &stride) in self.shape.iter().zip(&self.strides).rev() {
            if dim != 1 && stride != expected {
                return false;
            }
            expected *= dim as isize;
        }
        true
    }

    fn at(&self) -> At {
        At {
            base: self.base,
            offset: self.offset,
        }
    }
}

fn dense_strides(shape: &[usize]) -> Vec<isize> {
    let mut strides = vec![1isize; shape.len()];
    for i in (0..shape.len().saturating_sub(1)).rev() {
        strides[i] = strides[i + 1] * shape[i + 1] as isize;
    }
    strides
}

enum Value {
    F32(View),
    /// Constant integers (shapes, axes, indices) with their dimensions.
    I64(Vec<i64>, Vec<usize>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapOp {
    Copy,
    Zero,
    Accumulate,
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Square,
    Sqrt,
    Log,
    Relu,
    Sigmoid,
    Tanh,
}

impl MapOp {
    fn inputs(self) -> usize {
        match self {
            Self::Zero => 0,
            Self::Add | Self::Sub | Self::Mul | Self::Div | Self::Pow => 2,
            _ => 1,
        }
    }
}

/// An elementwise loop nest: `dims` with one stride per operand
/// (destination, a, b), innermost last, adjacent dimensions merged.
#[derive(Clone, Debug)]
pub struct Iter {
    pub dims: Vec<usize>,
    pub strides: Vec<[isize; 3]>,
}

impl Iter {
    fn new(shape: &[usize], strides: [&[isize]; 3]) -> Self {
        let mut dims: Vec<usize> = Vec::new();
        let mut merged: Vec<[isize; 3]> = Vec::new();
        for (i, &dim) in shape.iter().enumerate() {
            if dim == 1 {
                continue;
            }
            let here = [strides[0][i], strides[1][i], strides[2][i]];
            if let (Some(last_dim), Some(last)) = (dims.last_mut(), merged.last_mut())
                && (0..3).all(|o| last[o] == here[o] * dim as isize)
            {
                *last_dim *= dim;
                *last = here;
                continue;
            }
            dims.push(dim);
            merged.push(here);
        }
        Self {
            dims,
            strides: merged,
        }
    }
}

/// A `Gather` index that reads 0.0 instead of the source.
pub const ZERO_TAP: u32 = u32::MAX;

pub enum Step {
    Map {
        op: MapOp,
        dst: At,
        a: At,
        b: At,
        iter: Iter,
    },
    Gemm {
        a: At,
        lda: usize,
        m: usize,
        w: usize,
        bias: Option<At>,
        dst: At,
    },
    WeightsLeft {
        w: At,
        m: usize,
        k: usize,
        b: At,
        ldb: usize,
        n: usize,
        bias: Option<At>,
        dst: At,
    },
    Gather {
        src: At,
        index: Vec<u32>,
        dst: At,
    },
    /// `dst[c, p] = bias[c] + Σ_t w[c, t] · src[index[(c, p, t)]]`.
    Depthwise {
        src: At,
        index: Vec<u32>,
        taps: usize,
        w: At,
        bias: Option<At>,
        dst: At,
    },
    LayerNorm {
        src: At,
        cols: usize,
        len: usize,
        scale: At,
        bias: Option<At>,
        epsilon: f32,
        dst: At,
    },
    Gru {
        x: At,
        seq: usize,
        input: usize,
        hidden: usize,
        gru: usize,
        initial: Option<At>,
        scratch: At,
        y: Option<At>,
        last: Option<At>,
    },
}

impl Step {
    /// The buffers the step reads and the ones it writes.
    fn access(&mut self) -> (Vec<usize>, Vec<usize>) {
        let (written, reads_written) = match self {
            Step::Map { op, dst, .. } => (vec![dst.base], *op == MapOp::Accumulate),
            Step::Gemm { dst, .. }
            | Step::WeightsLeft { dst, .. }
            | Step::Gather { dst, .. }
            | Step::Depthwise { dst, .. }
            | Step::LayerNorm { dst, .. } => (vec![dst.base], false),
            Step::Gru {
                scratch, y, last, ..
            } => (
                [Some(*scratch), *y, *last]
                    .into_iter()
                    .flatten()
                    .map(|at| at.base)
                    .collect(),
                false,
            ),
        };
        let (mut reads, mut writes) = (Vec::new(), Vec::new());
        for at in self.buffers() {
            let Base::Buf(v) = at.base else { continue };
            if !written.contains(&at.base) {
                reads.push(v);
            } else if !writes.contains(&v) {
                writes.push(v);
            }
        }
        if reads_written {
            reads.extend_from_slice(&writes);
        }
        (reads, writes)
    }

    /// Roughly proportional to the step's run time, to balance forks.
    fn cost(&self, packed: &[Packed], grus: &[Vec<GruDirection>]) -> usize {
        match self {
            Step::Gemm { m, w, .. } => m * packed[*w].k * packed[*w].n,
            Step::WeightsLeft { m, k, n, .. } => m * k * n,
            Step::Gru {
                seq,
                input,
                hidden,
                gru,
                ..
            } => grus[*gru].len() * seq * (input + hidden) * 3 * hidden * 3 / 2,
            Step::Map { op, iter, .. } => {
                let per = match op {
                    MapOp::Sigmoid | MapOp::Tanh | MapOp::Log | MapOp::Pow => 32,
                    _ => 16,
                };
                per * iter.dims.iter().product::<usize>()
            }
            Step::Depthwise { index, .. } => 32 * index.len(),
            Step::LayerNorm { len, .. } => 40 * len,
            Step::Gather { index, .. } => 16 * index.len(),
        }
    }

    /// Every buffer the step touches, for liveness and allocation.
    fn buffers(&mut self) -> Vec<&mut At> {
        let mut all = self.all();
        all.retain(|at| matches!(at.base, Base::Buf(_)));
        all
    }

    /// Every position the step reads or writes.
    fn all(&mut self) -> Vec<&mut At> {
        match self {
            Step::Map { op, dst, a, b, .. } => match op.inputs() {
                0 => vec![dst],
                1 => vec![dst, a],
                _ => vec![dst, a, b],
            },
            Step::Gemm { a, bias, dst, .. } => [Some(a), bias.as_mut(), Some(dst)]
                .into_iter()
                .flatten()
                .collect(),
            Step::WeightsLeft {
                w, b, bias, dst, ..
            } => [Some(w), Some(b), bias.as_mut(), Some(dst)]
                .into_iter()
                .flatten()
                .collect(),
            Step::Gather { src, dst, .. } => vec![src, dst],
            Step::Depthwise {
                src, w, bias, dst, ..
            } => [Some(src), Some(w), bias.as_mut(), Some(dst)]
                .into_iter()
                .flatten()
                .collect(),
            Step::LayerNorm {
                src,
                scale,
                bias,
                dst,
                ..
            } => [Some(src), Some(scale), bias.as_mut(), Some(dst)]
                .into_iter()
                .flatten()
                .collect(),
            Step::Gru {
                x,
                initial,
                scratch,
                y,
                last,
                ..
            } => [
                Some(x),
                initial.as_mut(),
                Some(scratch),
                y.as_mut(),
                last.as_mut(),
            ]
            .into_iter()
            .flatten()
            .collect(),
        }
    }
}

/// Two adjacent step ranges, `start..split` and `split..end`, that can run
/// at the same time: no step of the second depends on the first, and no
/// buffer one side writes is touched by the other. The second side runs on
/// its own buffer set: `moved` buffers only it touches, `copied` the ones
/// it reads that the first side reads too.
pub struct Fork {
    pub start: usize,
    pub split: usize,
    pub end: usize,
    pub moved: Vec<usize>,
    pub copied: Vec<usize>,
}

/// A fork is worth a thread handoff only when its smaller side holds at
/// least this fraction of the whole plan's work.
const FORK_SHARE: usize = 8;

pub struct Plan {
    pub consts: Vec<Vec<f32>>,
    pub packed: Vec<Packed>,
    pub grus: Vec<Vec<GruDirection>>,
    pub steps: Vec<Step>,
    pub forks: Vec<Fork>,
    pub buffer_sizes: Vec<usize>,
    /// Graph inputs and outputs: name, buffer, length.
    pub inputs: Vec<(String, usize, usize)>,
    pub outputs: Vec<(String, usize, usize)>,
    pub metadata: HashMap<String, String>,
}

struct Builder {
    consts: Vec<Vec<f32>>,
    packed: Vec<Packed>,
    grus: Vec<Vec<GruDirection>>,
    steps: Vec<Step>,
    sizes: Vec<usize>,
    values: HashMap<String, Value>,
}

pub fn compile(bytes: &[u8]) -> Result<Plan, String> {
    compile_with(bytes, &[])
}

/// `compile` with additional intermediate tensors kept as outputs (debugging).
pub fn compile_with(bytes: &[u8], extra_outputs: &[String]) -> Result<Plan, String> {
    let mut model = onnx::parse(bytes)?;
    model.graph.outputs.extend(extra_outputs.iter().cloned());
    let mut b = Builder {
        consts: Vec::new(),
        packed: Vec::new(),
        grus: Vec::new(),
        steps: Vec::new(),
        sizes: Vec::new(),
        values: HashMap::new(),
    };
    for tensor in &model.graph.initializers {
        let shape: Vec<usize> = tensor.dims.iter().map(|&d| d as usize).collect();
        let value = match tensor.data()? {
            Data::F32(data) => {
                b.consts.push(data);
                Value::F32(View::dense(Base::Const(b.consts.len() - 1), 0, shape))
            }
            Data::I64(data) => Value::I64(data, shape),
        };
        b.values.insert(tensor.name.clone(), value);
    }
    let mut inputs = Vec::new();
    for input in &model.graph.inputs {
        if b.values.contains_key(&input.name) {
            continue;
        }
        if input.shape.iter().any(|&d| d <= 0) {
            return Err(format!("input {} has no static shape", input.name));
        }
        let shape: Vec<usize> = input.shape.iter().map(|&d| d as usize).collect();
        let len = shape.iter().product();
        let buf = b.buffer(len);
        inputs.push((input.name.clone(), buf, len));
        b.values.insert(
            input.name.clone(),
            Value::F32(View::dense(Base::Buf(buf), 0, shape)),
        );
    }
    for node in &model.graph.nodes {
        b.node(node).map_err(|e| format!("{} node: {e}", node.op))?;
    }
    let mut outputs = Vec::new();
    for name in &model.graph.outputs {
        let view = b.view(name)?;
        let view = if matches!(view.base, Base::Buf(_)) && view.offset == 0 && view.is_dense() {
            view
        } else {
            b.copy(&view)
        };
        let Base::Buf(buf) = view.base else {
            unreachable!()
        };
        outputs.push((name.clone(), buf, view.len()));
    }
    if b.steps
        .iter()
        .any(|s| matches!(s, Step::Map { iter, .. } if iter.dims.len() > crate::exec::MAX_RANK))
    {
        return Err("tensor rank is too high".into());
    }
    // The browser runs each capture's model in one worker: no forks there.
    let ranges = if cfg!(target_family = "wasm") {
        Vec::new()
    } else {
        let costs: Vec<usize> = b.steps.iter().map(|s| s.cost(&b.packed, &b.grus)).collect();
        find_forks(&mut b.steps, b.sizes.len(), &costs)
    };
    let (mut steps, buffer_sizes, inputs, outputs) =
        allocate(b.steps, &b.sizes, &ranges, inputs, outputs);
    let forks = ranges
        .into_iter()
        .map(|(start, split, end)| {
            let [(first_reads, first_writes), (reads, writes)] =
                [start..split, split..end].map(|range| {
                    let (mut reads, mut writes) = (Vec::new(), Vec::new());
                    for step in &mut steps[range] {
                        let (r, w) = step.access();
                        reads.extend(r);
                        writes.extend(w);
                    }
                    for list in [&mut reads, &mut writes] {
                        list.sort_unstable();
                        list.dedup();
                    }
                    (reads, writes)
                });
            let shared = |v: &usize| first_reads.contains(v) || first_writes.contains(v);
            debug_assert!(!writes.iter().any(shared));
            debug_assert!(!reads.iter().any(|v| first_writes.contains(v)));
            let (copied, mut moved): (Vec<usize>, Vec<usize>) = reads
                .into_iter()
                .filter(|v| !writes.contains(v))
                .partition(shared);
            moved.extend(writes);
            Fork {
                start,
                split,
                end,
                moved,
                copied,
            }
        })
        .collect();
    // Weights now live packed; keep only the constants steps still read.
    let mut used = vec![false; b.consts.len()];
    for step in &mut steps {
        for at in step.all() {
            if let Base::Const(c) = at.base {
                used[c] = true;
            }
        }
    }
    for (data, used) in b.consts.iter_mut().zip(used) {
        if !used {
            *data = Vec::new();
        }
    }
    Ok(Plan {
        consts: b.consts,
        packed: b.packed,
        grus: b.grus,
        steps,
        forks,
        buffer_sizes,
        inputs,
        outputs,
        metadata: model.metadata,
    })
}

/// The forks (`start`, `split`, `end`), best first and without overlap:
/// each maximizes the smaller side's cost, the time a second thread saves.
fn find_forks(steps: &mut [Step], buffers: usize, costs: &[usize]) -> Vec<(usize, usize, usize)> {
    // Step `j` depends on every earlier step that writes a buffer it reads
    // or writes, or reads a buffer it writes.
    let mut writers = vec![Vec::new(); buffers];
    let mut readers = vec![Vec::new(); buffers];
    let mut deps: Vec<Vec<usize>> = Vec::with_capacity(steps.len());
    for (j, step) in steps.iter_mut().enumerate() {
        let (reads, writes) = step.access();
        let mut on = Vec::new();
        for &v in &reads {
            on.extend_from_slice(&writers[v]);
        }
        for &v in &writes {
            on.extend_from_slice(&writers[v]);
            on.extend_from_slice(&readers[v]);
        }
        on.sort_unstable();
        on.dedup();
        deps.push(on);
        for v in reads {
            readers[v].push(j);
        }
        for v in writes {
            writers[v].push(j);
        }
    }
    let mut before = vec![0; costs.len() + 1];
    for (i, &c) in costs.iter().enumerate() {
        before[i + 1] = before[i] + c;
    }
    let total = before[costs.len()];
    let mut open = vec![(0, steps.len())];
    let mut forks = Vec::new();
    loop {
        let mut best = (0, 0, 0, 0);
        for &(lo, hi) in &open {
            for split in lo + 1..hi {
                // The first side starts after everything the second needs.
                let mut start = lo;
                for end in split + 1..=hi {
                    if let Some(&d) = deps[end - 1].iter().rev().find(|&&d| d < split) {
                        start = start.max(d + 1);
                    }
                    if start >= split {
                        break;
                    }
                    let saved = (before[split] - before[start]).min(before[end] - before[split]);
                    if saved > best.0 {
                        best = (saved, start, split, end);
                    }
                }
            }
        }
        let (saved, start, split, end) = best;
        if saved == 0 || saved * FORK_SHARE < total {
            break;
        }
        forks.push((start, split, end));
        open = open
            .into_iter()
            .flat_map(|(lo, hi)| {
                if lo <= start && end <= hi {
                    vec![(lo, start), (end, hi)]
                } else {
                    vec![(lo, hi)]
                }
            })
            .filter(|(lo, hi)| hi - lo > 1)
            .collect();
    }
    forks.sort_unstable();
    forks
}

/// Maps the builder's one-buffer-per-tensor onto shared buffers: each
/// tensor lives from the first step that touches it to the last, and a
/// buffer is reused once its tensor is dead. A tensor a fork touches lives
/// through the whole fork, so its two sides never share a buffer. Graph
/// inputs and outputs keep their own buffers.
#[allow(clippy::type_complexity)]
fn allocate(
    mut steps: Vec<Step>,
    sizes: &[usize],
    forks: &[(usize, usize, usize)],
    inputs: Vec<(String, usize, usize)>,
    outputs: Vec<(String, usize, usize)>,
) -> (
    Vec<Step>,
    Vec<usize>,
    Vec<(String, usize, usize)>,
    Vec<(String, usize, usize)>,
) {
    let mut first = vec![usize::MAX; sizes.len()];
    let mut last = vec![0usize; sizes.len()];
    for (i, step) in steps.iter_mut().enumerate() {
        for at in step.buffers() {
            let Base::Buf(v) = at.base else { continue };
            first[v] = first[v].min(i);
            last[v] = last[v].max(i);
        }
    }
    for &(start, _, end) in forks {
        for v in 0..sizes.len() {
            if first[v] < end && last[v] >= start {
                first[v] = first[v].min(start);
                last[v] = last[v].max(end - 1);
            }
        }
    }
    let mut physical: Vec<usize> = Vec::new();
    let mut map = vec![usize::MAX; sizes.len()];
    for &(_, v, _) in inputs.iter().chain(&outputs) {
        if map[v] == usize::MAX {
            map[v] = physical.len();
            physical.push(sizes[v]);
        }
    }
    let mut free: Vec<usize> = Vec::new();
    let mut ending: Vec<Vec<usize>> = vec![Vec::new(); steps.len()];
    for v in 0..sizes.len() {
        if map[v] == usize::MAX && first[v] != usize::MAX {
            ending[last[v]].push(v);
        }
    }
    let mut by_start: Vec<Vec<usize>> = vec![Vec::new(); steps.len()];
    for v in 0..sizes.len() {
        if map[v] == usize::MAX && first[v] != usize::MAX {
            by_start[first[v]].push(v);
        }
    }
    for i in 0..steps.len() {
        for &v in &by_start[i] {
            // Best fit among free buffers, else grow the largest, else a new one.
            let pick = free
                .iter()
                .enumerate()
                .filter(|&(_, &p)| physical[p] >= sizes[v])
                .min_by_key(|&(_, &p)| physical[p])
                .or_else(|| free.iter().enumerate().max_by_key(|&(_, &p)| physical[p]))
                .map(|(slot, _)| slot);
            map[v] = match pick {
                Some(slot) => free.swap_remove(slot),
                None => {
                    physical.push(0);
                    physical.len() - 1
                }
            };
            physical[map[v]] = physical[map[v]].max(sizes[v]);
        }
        for &v in &ending[i] {
            free.push(map[v]);
        }
    }
    for step in &mut steps {
        for at in step.buffers() {
            if let Base::Buf(v) = at.base {
                at.base = Base::Buf(map[v]);
            }
        }
    }
    let remap = |list: Vec<(String, usize, usize)>| {
        list.into_iter().map(|(n, v, l)| (n, map[v], l)).collect()
    };
    (steps, physical, remap(inputs), remap(outputs))
}

fn attribute<'a>(node: &'a onnx::Node, name: &str) -> Option<&'a onnx::Attribute> {
    node.attributes.iter().find(|a| a.name == name)
}

fn int_attribute(node: &onnx::Node, name: &str, default: i64) -> i64 {
    attribute(node, name).map_or(default, |a| a.i)
}

fn axis(axis: i64, rank: usize) -> Result<usize, String> {
    let resolved = if axis < 0 { axis + rank as i64 } else { axis };
    usize::try_from(resolved)
        .ok()
        .filter(|&a| a < rank)
        .ok_or_else(|| format!("axis {axis} out of range"))
}

fn broadcast(a: &[usize], b: &[usize]) -> Result<Vec<usize>, String> {
    let rank = a.len().max(b.len());
    (0..rank)
        .map(|i| {
            let x = if i + a.len() >= rank {
                a[i + a.len() - rank]
            } else {
                1
            };
            let y = if i + b.len() >= rank {
                b[i + b.len() - rank]
            } else {
                1
            };
            match (x, y) {
                (x, y) if x == y => Ok(x),
                (1, y) => Ok(y),
                (x, 1) => Ok(x),
                _ => Err(format!("cannot broadcast {a:?} with {b:?}")),
            }
        })
        .collect()
}

/// `view`'s strides seen through `shape` (right-aligned, size-1 dims as 0).
fn broadcast_strides(view: &View, shape: &[usize]) -> Vec<isize> {
    let pad = shape.len() - view.shape.len();
    (0..shape.len())
        .map(|i| {
            if i < pad || view.shape[i - pad] == 1 {
                0
            } else {
                view.strides[i - pad]
            }
        })
        .collect()
}

impl Builder {
    fn buffer(&mut self, len: usize) -> usize {
        self.sizes.push(len);
        self.sizes.len() - 1
    }

    fn view(&self, name: &str) -> Result<View, String> {
        match self.values.get(name) {
            Some(Value::F32(view)) => Ok(view.clone()),
            Some(Value::I64(..)) => Err(format!("{name} is an integer tensor")),
            None => Err(format!("unknown tensor {name}")),
        }
    }

    fn ints(&self, name: &str) -> Result<Vec<i64>, String> {
        match self.values.get(name) {
            Some(Value::I64(v, _)) => Ok(v.clone()),
            _ => Err(format!("{name} must be a constant integer tensor")),
        }
    }

    fn constant(&self, view: &View) -> Result<Vec<f32>, String> {
        let Base::Const(id) = view.base else {
            return Err("weights must be constant".into());
        };
        let data = &self.consts[id];
        let mut out = Vec::with_capacity(view.len());
        let mut index = vec![0usize; view.shape.len()];
        for _ in 0..view.len() {
            let at = view.offset as isize
                + index
                    .iter()
                    .zip(&view.strides)
                    .map(|(&i, &s)| i as isize * s)
                    .sum::<isize>();
            out.push(data[at as usize]);
            for d in (0..index.len()).rev() {
                index[d] += 1;
                if index[d] < view.shape[d] {
                    break;
                }
                index[d] = 0;
            }
        }
        Ok(out)
    }

    fn add_const(&mut self, data: Vec<f32>) -> At {
        self.consts.push(data);
        At {
            base: Base::Const(self.consts.len() - 1),
            offset: 0,
        }
    }

    fn set(&mut self, name: &str, view: View) {
        self.values.insert(name.to_string(), Value::F32(view));
    }

    fn fresh(&mut self, shape: Vec<usize>) -> View {
        let len = shape.iter().product();
        let buf = self.buffer(len);
        View::dense(Base::Buf(buf), 0, shape)
    }

    fn map(&mut self, op: MapOp, dst: &View, a: Option<&View>, b: Option<&View>) {
        let shape = &dst.shape;
        let none = vec![0isize; shape.len()];
        let sa = a.map_or(none.clone(), |a| broadcast_strides(a, shape));
        let sb = b.map_or(none.clone(), |b| broadcast_strides(b, shape));
        let iter = Iter::new(shape, [&dst.strides, &sa, &sb]);
        let at = |v: Option<&View>| {
            v.map_or(
                At {
                    base: Base::Const(0),
                    offset: 0,
                },
                View::at,
            )
        };
        self.steps.push(Step::Map {
            op,
            dst: dst.at(),
            a: at(a),
            b: at(b),
            iter,
        });
    }

    /// A dense copy of `view`.
    fn copy(&mut self, view: &View) -> View {
        let out = self.fresh(view.shape.clone());
        self.map(MapOp::Copy, &out, Some(view), None);
        out
    }

    fn dense(&mut self, view: View) -> View {
        if view.is_dense() {
            view
        } else {
            self.copy(&view)
        }
    }

    fn node(&mut self, node: &onnx::Node) -> Result<(), String> {
        let input = |i: usize| node.inputs.get(i).filter(|n| !n.is_empty());
        let out = &node.outputs[0];
        match node.op.as_str() {
            "Identity" => {
                let v = self.view(&node.inputs[0])?;
                self.set(out, v);
            }
            "Reshape" => {
                let v = self.view(&node.inputs[0])?;
                let spec = self.ints(&node.inputs[1])?;
                let mut shape: Vec<i64> = spec
                    .iter()
                    .enumerate()
                    .map(|(i, &d)| {
                        if d == 0 && int_attribute(node, "allowzero", 0) == 0 {
                            v.shape[i] as i64
                        } else {
                            d
                        }
                    })
                    .collect();
                let known: i64 = shape.iter().filter(|&&d| d != -1).product();
                if let Some(d) = shape.iter_mut().find(|d| **d == -1) {
                    *d = v.len() as i64 / known.max(1);
                }
                let shape: Vec<usize> = shape.iter().map(|&d| d as usize).collect();
                if shape.iter().product::<usize>() != v.len() {
                    return Err(format!("cannot reshape {:?} to {shape:?}", v.shape));
                }
                let v = self.dense(v);
                self.set(out, View::dense(v.base, v.offset, shape));
            }
            "Flatten" => {
                let v = self.dense(self.view(&node.inputs[0])?);
                let at = axis(int_attribute(node, "axis", 1), v.shape.len() + 1)?;
                let shape = vec![
                    v.shape[..at].iter().product(),
                    v.shape[at..].iter().product(),
                ];
                self.set(out, View::dense(v.base, v.offset, shape));
            }
            "Squeeze" => {
                let v = self.view(&node.inputs[0])?;
                let axes = match input(1) {
                    Some(name) => self
                        .ints(name)?
                        .iter()
                        .map(|&a| axis(a, v.shape.len()))
                        .collect::<Result<Vec<_>, _>>()?,
                    None => (0..v.shape.len()).filter(|&i| v.shape[i] == 1).collect(),
                };
                let keep = |i: &usize| !axes.contains(i);
                let shape = (0..v.shape.len())
                    .filter(keep)
                    .map(|i| v.shape[i])
                    .collect();
                let strides = (0..v.shape.len())
                    .filter(keep)
                    .map(|i| v.strides[i])
                    .collect();
                self.set(
                    out,
                    View {
                        shape,
                        strides,
                        ..v
                    },
                );
            }
            "Unsqueeze" => {
                let v = self.view(&node.inputs[0])?;
                let rank = v.shape.len() + self.ints(&node.inputs[1])?.len();
                let axes = self
                    .ints(&node.inputs[1])?
                    .iter()
                    .map(|&a| axis(a, rank))
                    .collect::<Result<Vec<_>, _>>()?;
                let (mut shape, mut strides) = (Vec::new(), Vec::new());
                let mut source = 0;
                for i in 0..rank {
                    if axes.contains(&i) {
                        shape.push(1);
                        strides.push(0);
                    } else {
                        shape.push(v.shape[source]);
                        strides.push(v.strides[source]);
                        source += 1;
                    }
                }
                self.set(
                    out,
                    View {
                        shape,
                        strides,
                        ..v
                    },
                );
            }
            "Transpose" => {
                let v = self.view(&node.inputs[0])?;
                let perm: Vec<usize> = match attribute(node, "perm") {
                    Some(a) => a.ints.iter().map(|&p| p as usize).collect(),
                    None => (0..v.shape.len()).rev().collect(),
                };
                let shape = perm.iter().map(|&p| v.shape[p]).collect();
                let strides = perm.iter().map(|&p| v.strides[p]).collect();
                self.set(
                    out,
                    View {
                        shape,
                        strides,
                        ..v
                    },
                );
            }
            "Slice" => {
                let mut v = self.view(&node.inputs[0])?;
                let starts = self.ints(&node.inputs[1])?;
                let ends = self.ints(&node.inputs[2])?;
                let axes = match input(3) {
                    Some(name) => self.ints(name)?,
                    None => (0..starts.len() as i64).collect(),
                };
                let steps = match input(4) {
                    Some(name) => self.ints(name)?,
                    None => vec![1; starts.len()],
                };
                for i in 0..starts.len() {
                    let a = axis(axes[i], v.shape.len())?;
                    let dim = v.shape[a] as i64;
                    if steps[i] <= 0 {
                        return Err("only positive slice steps are supported".into());
                    }
                    let clamp = |x: i64| (if x < 0 { x + dim } else { x }).clamp(0, dim);
                    let (start, end) = (clamp(starts[i]), clamp(ends[i]));
                    let count = if end > start {
                        (end - start + steps[i] - 1) / steps[i]
                    } else {
                        0
                    };
                    v.offset = (v.offset as isize + start as isize * v.strides[a]) as usize;
                    v.shape[a] = count as usize;
                    v.strides[a] *= steps[i] as isize;
                }
                self.set(out, v);
            }
            "Gather" => {
                let v = self.view(&node.inputs[0])?;
                let a = axis(int_attribute(node, "axis", 0), v.shape.len())?;
                let indices = self.ints(&node.inputs[1])?;
                let resolve = |i: i64| if i < 0 { i + v.shape[a] as i64 } else { i } as usize;
                let Some(Value::I64(_, dims)) = self.values.get(&node.inputs[1]) else {
                    unreachable!()
                };
                if indices.len() != 1 || dims.len() > 1 {
                    return Err("only single Gather indices are supported".into());
                }
                let mut shape = v.shape.clone();
                let mut strides = v.strides.clone();
                let offset =
                    (v.offset as isize + resolve(indices[0]) as isize * v.strides[a]) as usize;
                if dims.is_empty() {
                    shape.remove(a);
                    strides.remove(a);
                } else {
                    shape[a] = 1;
                }
                self.set(
                    out,
                    View {
                        base: v.base,
                        offset,
                        shape,
                        strides,
                    },
                );
            }
            "Split" => {
                let v = self.view(&node.inputs[0])?;
                let a = axis(int_attribute(node, "axis", 0), v.shape.len())?;
                let sizes = match input(1) {
                    Some(name) => self.ints(name)?.iter().map(|&s| s as usize).collect(),
                    None => vec![v.shape[a] / node.outputs.len(); node.outputs.len()],
                };
                let mut start = 0;
                for (name, size) in node.outputs.iter().zip(sizes) {
                    let mut part = v.clone();
                    part.offset = (v.offset as isize + start as isize * v.strides[a]) as usize;
                    part.shape[a] = size;
                    self.set(name, part);
                    start += size;
                }
            }
            "Concat" => {
                let parts = node
                    .inputs
                    .iter()
                    .map(|n| self.view(n))
                    .collect::<Result<Vec<_>, _>>()?;
                let a = axis(int_attribute(node, "axis", 0), parts[0].shape.len())?;
                let mut shape = parts[0].shape.clone();
                shape[a] = parts.iter().map(|p| p.shape[a]).sum();
                let dst = self.fresh(shape);
                let mut start = 0;
                for part in &parts {
                    if part.len() > 0 {
                        let slot = View {
                            offset: dst.offset + start * dst.strides[a] as usize,
                            shape: part.shape.clone(),
                            ..dst.clone()
                        };
                        self.map(MapOp::Copy, &slot, Some(part), None);
                    }
                    start += part.shape[a];
                }
                self.set(out, dst);
            }
            "Add" | "Sub" | "Mul" | "Div" | "Pow" => {
                let a = self.view(&node.inputs[0])?;
                let b = self.view(&node.inputs[1])?;
                if matches!(a.base, Base::Const(_)) && matches!(b.base, Base::Const(_)) {
                    return Err("constant subgraphs are not supported".into());
                }
                let squares = node.op == "Pow" && b.len() == 1 && self.constant(&b)? == [2.0];
                let op = match node.op.as_str() {
                    "Add" => MapOp::Add,
                    "Sub" => MapOp::Sub,
                    "Mul" => MapOp::Mul,
                    "Div" => MapOp::Div,
                    _ if squares => MapOp::Square,
                    _ => MapOp::Pow,
                };
                let dst = self.fresh(broadcast(&a.shape, &b.shape)?);
                if squares {
                    self.map(op, &dst, Some(&a), None);
                } else {
                    self.map(op, &dst, Some(&a), Some(&b));
                }
                self.set(out, dst);
            }
            "Sqrt" | "Log" | "Relu" | "Sigmoid" | "Tanh" => {
                let a = self.view(&node.inputs[0])?;
                let op = match node.op.as_str() {
                    "Sqrt" => MapOp::Sqrt,
                    "Log" => MapOp::Log,
                    "Relu" => MapOp::Relu,
                    "Sigmoid" => MapOp::Sigmoid,
                    _ => MapOp::Tanh,
                };
                let dst = self.fresh(a.shape.clone());
                self.map(op, &dst, Some(&a), None);
                self.set(out, dst);
            }
            "ReduceSum" => {
                let v = self.view(&node.inputs[0])?;
                let rank = v.shape.len();
                let axes: Vec<usize> = match input(1) {
                    Some(name) => self
                        .ints(name)?
                        .iter()
                        .map(|&a| axis(a, rank))
                        .collect::<Result<_, _>>()?,
                    None if int_attribute(node, "noop_with_empty_axes", 0) != 0 => {
                        self.set(out, v);
                        return Ok(());
                    }
                    None => (0..rank).collect(),
                };
                let kept: Vec<usize> = (0..rank)
                    .map(|i| if axes.contains(&i) { 1 } else { v.shape[i] })
                    .collect();
                let dst = self.fresh(kept.clone());
                self.map(MapOp::Zero, &dst, None, None);
                // Walk the input with a zero destination stride on summed axes.
                let mut strides = dst.strides.clone();
                for &a in &axes {
                    strides[a] = 0;
                }
                let acc = View {
                    shape: v.shape.clone(),
                    strides,
                    ..dst.clone()
                };
                self.map(MapOp::Accumulate, &acc, Some(&v), None);
                let result = if int_attribute(node, "keepdims", 1) != 0 {
                    dst
                } else {
                    let shape = (0..rank)
                        .filter(|i| !axes.contains(i))
                        .map(|i| v.shape[i])
                        .collect();
                    View::dense(dst.base, dst.offset, shape)
                };
                self.set(out, result);
            }
            "Pad" => {
                let v = self.view(&node.inputs[0])?;
                let pads = self.ints(&node.inputs[1])?;
                let mode = attribute(node, "mode").map_or(b"constant".to_vec(), |a| a.s.clone());
                if input(2).is_some() || input(3).is_some() || mode != b"reflect" {
                    return Err("only reflect padding is supported".into());
                }
                let rank = v.shape.len();
                let shape: Vec<usize> = (0..rank)
                    .map(|i| (v.shape[i] as i64 + pads[i] + pads[i + rank]) as usize)
                    .collect();
                let dst = self.fresh(shape.clone());
                let mut index = Vec::with_capacity(dst.len());
                let mut position = vec![0usize; rank];
                for _ in 0..dst.len() {
                    let mut at = v.offset as isize;
                    for d in 0..rank {
                        let n = v.shape[d] as i64;
                        let mut i = position[d] as i64 - pads[d];
                        while i < 0 || i >= n {
                            i = if i < 0 { -i } else { 2 * (n - 1) - i };
                        }
                        at += i as isize * v.strides[d];
                    }
                    index.push(at as u32);
                    for d in (0..rank).rev() {
                        position[d] += 1;
                        if position[d] < shape[d] {
                            break;
                        }
                        position[d] = 0;
                    }
                }
                self.steps.push(Step::Gather {
                    src: At {
                        base: v.base,
                        offset: 0,
                    },
                    index,
                    dst: dst.at(),
                });
                self.set(out, dst);
            }
            "LayerNormalization" => {
                let v = self.dense(self.view(&node.inputs[0])?);
                let a = axis(int_attribute(node, "axis", -1), v.shape.len())?;
                let cols: usize = v.shape[a..].iter().product();
                let scale = self.constant(&self.view(&node.inputs[1])?)?;
                let bias = input(2)
                    .map(|b| self.view(b).and_then(|b| self.constant(&b)))
                    .transpose()?;
                if node.outputs.iter().skip(1).any(|o| !o.is_empty()) || scale.len() != cols {
                    return Err("unsupported LayerNormalization form".into());
                }
                let epsilon = attribute(node, "epsilon").map_or(1e-5, |a| a.f);
                let dst = self.fresh(v.shape.clone());
                let scale = self.add_const(scale);
                let bias = bias.map(|b| self.add_const(b));
                self.steps.push(Step::LayerNorm {
                    src: v.at(),
                    cols,
                    len: v.len(),
                    scale,
                    bias,
                    epsilon,
                    dst: dst.at(),
                });
                self.set(out, dst);
            }
            "Gemm" => {
                let a = self.view(&node.inputs[0])?;
                let w = self.view(&node.inputs[1])?;
                if int_attribute(node, "transA", 0) != 0
                    || attribute(node, "alpha").is_some_and(|x| x.f != 1.0)
                    || attribute(node, "beta").is_some_and(|x| x.f != 1.0)
                    || a.shape.len() != 2
                {
                    return Err("unsupported Gemm form".into());
                }
                let (m, k) = (a.shape[0], a.shape[1]);
                let data = self.constant(&w)?;
                let packed = if int_attribute(node, "transB", 0) != 0 {
                    Packed::new(k, w.shape[0], |r, c| data[c * k + r])
                } else {
                    let n = w.shape[1];
                    Packed::new(k, n, |r, c| data[r * n + c])
                };
                let n = packed.n;
                let bias = match input(2) {
                    Some(name) => {
                        let c = self.constant(&self.view(name)?)?;
                        Some(self.add_const(if c.len() == 1 { vec![c[0]; n] } else { c }))
                    }
                    None => None,
                };
                if bias.is_some_and(
                    |b| matches!(b.base, Base::Const(id) if self.consts[id].len() != n),
                ) {
                    return Err("Gemm bias must broadcast along rows".into());
                }
                let (a, lda) = self.rows(a);
                self.packed.push(packed);
                let dst = self.fresh(vec![m, n]);
                self.steps.push(Step::Gemm {
                    a,
                    lda,
                    m,
                    w: self.packed.len() - 1,
                    bias,
                    dst: dst.at(),
                });
                self.set(out, dst);
            }
            "MatMul" => {
                let a = self.view(&node.inputs[0])?;
                let w = self.view(&node.inputs[1])?;
                if a.shape.len() < 2 || w.shape.len() < 2 {
                    return Err("MatMul needs matrices".into());
                }
                let (m, k) = (a.shape[a.shape.len() - 2], a.shape[a.shape.len() - 1]);
                let n = w.shape[w.shape.len() - 1];
                if w.shape[w.shape.len() - 2] != k {
                    return Err("MatMul inner dimensions differ".into());
                }
                let batch =
                    broadcast(&a.shape[..a.shape.len() - 2], &w.shape[..w.shape.len() - 2])?;
                let mut shape = batch.clone();
                shape.extend([m, n]);
                let dst = self.fresh(shape);
                let a_batch = View {
                    shape: a.shape[..a.shape.len() - 2].to_vec(),
                    strides: a.strides[..a.strides.len() - 2].to_vec(),
                    ..a.clone()
                };
                let w_batch = View {
                    shape: w.shape[..w.shape.len() - 2].to_vec(),
                    strides: w.strides[..w.strides.len() - 2].to_vec(),
                    ..w.clone()
                };
                let a_strides = broadcast_strides(&a_batch, &batch);
                let w_strides = broadcast_strides(&w_batch, &batch);
                let count: usize = batch.iter().product();
                let mut position = vec![0usize; batch.len()];
                let mut packed_for: HashMap<isize, usize> = HashMap::new();
                for i in 0..count {
                    let a_off: isize = position
                        .iter()
                        .zip(&a_strides)
                        .map(|(&p, &s)| p as isize * s)
                        .sum();
                    let w_off: isize = position
                        .iter()
                        .zip(&w_strides)
                        .map(|(&p, &s)| p as isize * s)
                        .sum();
                    let matrix = View {
                        offset: (a.offset as isize + a_off) as usize,
                        shape: vec![m, k],
                        strides: a.strides[a.strides.len() - 2..].to_vec(),
                        base: a.base,
                    };
                    let packed = match packed_for.get(&w_off) {
                        Some(&p) => p,
                        None => {
                            let weights = View {
                                offset: (w.offset as isize + w_off) as usize,
                                shape: vec![k, n],
                                strides: w.strides[w.strides.len() - 2..].to_vec(),
                                base: w.base,
                            };
                            let data = self.constant(&weights)?;
                            self.packed.push(Packed::new(k, n, |r, c| data[r * n + c]));
                            packed_for.insert(w_off, self.packed.len() - 1);
                            self.packed.len() - 1
                        }
                    };
                    let (a_at, lda) = self.rows(matrix);
                    let dst_at = At {
                        base: dst.base,
                        offset: dst.offset + i * m * n,
                    };
                    self.steps.push(Step::Gemm {
                        a: a_at,
                        lda,
                        m,
                        w: packed,
                        bias: None,
                        dst: dst_at,
                    });
                    for d in (0..position.len()).rev() {
                        position[d] += 1;
                        if position[d] < batch[d] {
                            break;
                        }
                        position[d] = 0;
                    }
                }
                self.set(out, dst);
            }
            "Conv" => self.conv(node)?,
            "GRU" => self.gru(node)?,
            op => return Err(format!("unsupported operator {op}")),
        }
        Ok(())
    }

    /// A matrix view whose rows are contiguous, with their spacing.
    fn rows(&mut self, v: View) -> (At, usize) {
        let (m, k) = (v.shape[0], v.shape[1]);
        if (k == 1 || v.strides[1] == 1) && (m == 1 || v.strides[0] >= k as isize) {
            (v.at(), if m == 1 { k } else { v.strides[0] as usize })
        } else {
            let v = self.copy(&v);
            (v.at(), k)
        }
    }

    fn conv(&mut self, node: &onnx::Node) -> Result<(), String> {
        let x = self.view(&node.inputs[0])?;
        let w = self.view(&node.inputs[1])?;
        if x.shape.len() != 4 || x.shape[0] != 1 || w.shape.len() != 4 {
            return Err("only single 2-D images are supported".into());
        }
        let ints = |name: &str, default: Vec<i64>| {
            attribute(node, name).map_or(default, |a| a.ints.clone())
        };
        let group = int_attribute(node, "group", 1) as usize;
        let kernel = [w.shape[2], w.shape[3]];
        let strides = ints("strides", vec![1, 1]);
        let dilations = ints("dilations", vec![1, 1]);
        let pads = ints("pads", vec![0; 4]);
        if attribute(node, "auto_pad").is_some_and(|a| !a.s.is_empty() && a.s != b"NOTSET") {
            return Err("auto_pad is not supported".into());
        }
        let (cin, h, wid) = (x.shape[1], x.shape[2], x.shape[3]);
        let cout = w.shape[0];
        let out_dim = |i: usize, size: usize| {
            (size as i64 + pads[i] + pads[i + 2] - dilations[i] * (kernel[i] as i64 - 1) - 1)
                / strides[i]
                + 1
        };
        let (oh, ow) = (out_dim(0, h) as usize, out_dim(1, wid) as usize);
        let weights = self.constant(&w)?;
        let bias = match node.inputs.get(2).filter(|n| !n.is_empty()) {
            Some(name) => Some(self.constant(&self.view(name)?)?),
            None => None,
        };
        let dst = self.fresh(vec![1, cout, oh, ow]);
        // The dense input index of channel c's tap (i, j) for output (y, xo), or ZERO_TAP.
        let tap = |c: usize, y: usize, xo: usize, i: usize, j: usize| {
            let iy = y as i64 * strides[0] + i as i64 * dilations[0] - pads[0];
            let ix = xo as i64 * strides[1] + j as i64 * dilations[1] - pads[1];
            if iy < 0 || ix < 0 || iy >= h as i64 || ix >= wid as i64 {
                ZERO_TAP
            } else {
                (c * h * wid + iy as usize * wid + ix as usize) as u32
            }
        };
        if group == 1 && w.shape[1] == cin {
            let k = cin * kernel[0] * kernel[1];
            let pointwise = kernel == [1, 1] && strides == [1, 1] && pads.iter().all(|&p| p == 0);
            let (cols, ldb) = if pointwise {
                // A 1x1 convolution reads the channel rows in place.
                let rows = View {
                    shape: vec![cin, h * wid],
                    strides: vec![x.strides[1], 1],
                    ..x.clone()
                };
                if x.strides[3] == 1 && (h == 1 || x.strides[2] == wid as isize) {
                    (rows.at(), x.strides[1] as usize)
                } else {
                    let dense = self.copy(&x);
                    (dense.at(), h * wid)
                }
            } else {
                // im2col through a precomputed gather; taps outside the image read zero.
                let x = self.dense(x);
                let mut index = Vec::with_capacity(k * oh * ow);
                for c in 0..cin {
                    for i in 0..kernel[0] {
                        for j in 0..kernel[1] {
                            for y in 0..oh {
                                for xo in 0..ow {
                                    index.push(tap(c, y, xo, i, j));
                                }
                            }
                        }
                    }
                }
                let cols = self.fresh(vec![k, oh * ow]);
                self.steps.push(Step::Gather {
                    src: x.at(),
                    index,
                    dst: cols.at(),
                });
                (cols.at(), oh * ow)
            };
            // Transposed to `[k, cout]` (kernels::weights_left).
            let transposed = (0..k * cout)
                .map(|i| weights[(i % cout) * k + i / cout])
                .collect();
            let w = self.add_const(transposed);
            let bias = bias.map(|b| self.add_const(b));
            self.steps.push(Step::WeightsLeft {
                w,
                m: cout,
                k,
                b: cols,
                ldb,
                n: oh * ow,
                bias,
                dst: dst.at(),
            });
        } else if group == cin && cout == cin && w.shape[1] == 1 {
            // Depthwise: each output tap is a gathered input sample times one weight.
            // Expressed as im2col per channel followed by a per-channel dot product.
            let taps = kernel[0] * kernel[1];
            let x = self.dense(x);
            let mut index = Vec::with_capacity(cin * taps * oh * ow);
            for c in 0..cin {
                for y in 0..oh {
                    for xo in 0..ow {
                        for i in 0..kernel[0] {
                            for j in 0..kernel[1] {
                                index.push(tap(c, y, xo, i, j));
                            }
                        }
                    }
                }
            }
            let w = self.add_const(weights);
            let bias = bias.map(|b| self.add_const(b));
            self.steps.push(Step::Depthwise {
                src: x.at(),
                index,
                taps,
                w,
                bias,
                dst: dst.at(),
            });
        } else {
            return Err(format!("unsupported convolution groups {group}"));
        }
        self.set(&node.outputs[0], dst);
        Ok(())
    }

    fn gru(&mut self, node: &onnx::Node) -> Result<(), String> {
        let x = self.view(&node.inputs[0])?;
        let hidden = int_attribute(node, "hidden_size", 0) as usize;
        let direction = attribute(node, "direction").map_or(b"forward".to_vec(), |a| a.s.clone());
        if int_attribute(node, "linear_before_reset", 0) != 1
            || int_attribute(node, "layout", 0) != 0
            || attribute(node, "clip").is_some()
            || attribute(node, "activations").is_some()
            || node.inputs.get(4).is_some_and(|n| !n.is_empty())
            || x.shape.len() != 3
            || x.shape[1] != 1
        {
            return Err("unsupported GRU form".into());
        }
        let (seq, input) = (x.shape[0], x.shape[2]);
        let w = self.constant(&self.view(&node.inputs[1])?)?;
        let r = self.constant(&self.view(&node.inputs[2])?)?;
        let gates = 3 * hidden;
        let b = match node.inputs.get(3).filter(|n| !n.is_empty()) {
            Some(name) => self.constant(&self.view(name)?)?,
            None => vec![0.0; 2 * gates * w.len() / (gates * input)],
        };
        let reverse_flags: &[bool] = match direction.as_slice() {
            b"forward" => &[false],
            b"reverse" => &[true],
            b"bidirectional" => &[false, true],
            _ => return Err("unknown GRU direction".into()),
        };
        let dirs = reverse_flags.len();
        if w.len() != dirs * gates * input
            || r.len() != dirs * gates * hidden
            || b.len() != dirs * 2 * gates
        {
            return Err("GRU weights do not match its shape".into());
        }
        let directions = reverse_flags
            .iter()
            .enumerate()
            .map(|(d, &reverse)| {
                let col = |c| d * gates + c;
                GruDirection {
                    w: Packed::new(input, gates, |k, c| w[col(c) * input + k]),
                    wb: (0..gates).map(|c| b[d * gates + col(c)]).collect(),
                    r: Packed::new(hidden, gates, |k, c| r[col(c) * hidden + k]),
                    rb: (0..gates).map(|c| b[d * gates + gates + col(c)]).collect(),
                    reverse,
                }
            })
            .collect();
        self.grus.push(directions);
        let x = self.dense(x);
        let initial = match node.inputs.get(5).filter(|n| !n.is_empty()) {
            Some(name) => Some(self.dense(self.view(name)?).at()),
            None => None,
        };
        let scratch = self.fresh(vec![dirs * (seq + 1) * gates + dirs * hidden]);
        let y = node
            .outputs
            .first()
            .filter(|n| !n.is_empty())
            .map(|_| self.fresh(vec![seq, dirs, 1, hidden]));
        let last = node
            .outputs
            .get(1)
            .filter(|n| !n.is_empty())
            .map(|_| self.fresh(vec![dirs, 1, hidden]));
        self.steps.push(Step::Gru {
            x: x.at(),
            seq,
            input,
            hidden,
            gru: self.grus.len() - 1,
            initial,
            scratch: scratch.at(),
            y: y.as_ref().map(View::at),
            last: last.as_ref().map(View::at),
        });
        if let Some(y) = y {
            self.set(&node.outputs[0], y);
        }
        if let Some(last) = last {
            self.set(&node.outputs[1], last);
        }
        Ok(())
    }
}
