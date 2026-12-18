/**
 * The reply string as a real thread: a chain of point masses joined by slightly
 * elastic links (XPBD distance constraints), pinned at both cup backs. It is
 * longer than the gap, so it hangs under gravity. Moving its frame only matters
 * when the frame speeds up or slows down: that acceleration acts on the thread
 * like extra (or less) gravity, so it stretches a little and gives a small
 * bounce, then settles under air drag. Every reply's thread has its own feel.
 */

export type Point = { x: number; y: number };
/** A solid disc the rope drapes over, such as an avatar. */
export type Circle = Point & { r: number };

/** One thread's physical character, derived from its reply. */
export type RopeFeel = {
  /** Length over the straight gap between the pins. */
  slack: number;
  /** Pixels per second squared. */
  gravity: number;
  /** Linear air drag, per second. */
  drag: number;
  /** Quadratic air drag, per pixel per second of speed. */
  air: number;
  /** Link stretchiness: higher stretches and bounces more. */
  compliance: number;
  /** Bending stiffness, 0 (limp) to about 0.04 (wiry, arches more). */
  bend: number;
  /** Strongest frame acceleration felt, as a multiple of gravity: below 1, so the thread never floats. */
  cap: number;
};

export type Rope = {
  x: Float64Array;
  y: Float64Array;
  px: Float64Array;
  py: Float64Array;
  /** Reusable XPBD Lagrange multipliers per link (avoids per-step allocation). */
  lambda: Float64Array;
  segment: number;
  feel: RopeFeel;
  /** Seconds not yet simulated; physics runs in fixed substeps. */
  pending: number;
};

const SEGMENTS = 16;
const SUBSTEP = 1 / 240;
const ITERATIONS = 10;
const ROPE_ENCODER = new TextEncoder();

/**
 * A stable feel for one reply: FNV-1a of its key (UTF-8), then a xorshift
 * stream, so replies to the same original still differ and keep their feel.
 */
export function ropeFeel(key: string): RopeFeel {
  let seed = 2166136261;
  for (const byte of ROPE_ENCODER.encode(key)) seed = Math.imul(seed ^ byte, 16777619) >>> 0;
  seed ||= 1;
  const next = () => {
    seed ^= seed << 13;
    seed >>>= 0;
    seed ^= seed >>> 17;
    seed ^= seed << 5;
    seed >>>= 0;
    return seed / 4294967296;
  };
  const between = (low: number, high: number) => low + next() * (high - low);
  return {
    slack: between(1.04, 1.6),
    gravity: between(2600, 4200),
    drag: between(3.5, 5),
    air: between(0.0025, 0.004),
    compliance: between(0.000001, 0.000003),
    bend: between(0, 0.04),
    cap: between(0.85, 0.98),
  };
}

export function createRope(start: Point, end: Point, feel: RopeFeel): Rope {
  const n = SEGMENTS + 1;
  const length = Math.hypot(end.x - start.x, end.y - start.y) * feel.slack + 6;
  const rope: Rope = {
    x: new Float64Array(n),
    y: new Float64Array(n),
    px: new Float64Array(n),
    py: new Float64Array(n),
    lambda: new Float64Array(SEGMENTS),
    segment: length / SEGMENTS,
    feel,
    pending: 0,
  };
  for (let i = 0; i < n; i++) {
    const t = i / SEGMENTS;
    rope.x[i] = rope.px[i] = start.x + (end.x - start.x) * t;
    // Start straight and let gravity drop it, so it settles on the near side of any avatar.
    rope.y[i] = rope.py[i] = start.y + (end.y - start.y) * t;
  }
  return rope;
}

/** Advance `dt` seconds with the ends pinned. Returns the largest per-substep movement. */
export function stepRope(
  rope: Rope,
  start: Point,
  end: Point,
  dt: number,
  obstacles: readonly Circle[] = [],
  /** The frame's own acceleration (px/s²), felt by the thread as an opposite force. */
  frame: Point = { x: 0, y: 0 },
  /** Extra drag, such as while settling before the first paint. */
  extraDrag = 0,
): number {
  const { x, y, px, py, segment, feel } = rope;
  const last = x.length - 1;
  const keep = Math.exp(-(feel.drag + extraDrag) * SUBSTEP);
  const limit = feel.cap * feel.gravity;
  const fx = -Math.max(-limit, Math.min(limit, frame.x));
  const fy = feel.gravity - Math.max(-limit, Math.min(limit, frame.y));
  // XPBD: compliance scaled by the substep, with one multiplier per link.
  const softness = feel.compliance / (SUBSTEP * SUBSTEP);
  const lambda = rope.lambda;
  let moved = 0;
  rope.pending = Math.min(rope.pending + dt, 0.05);
  while (rope.pending >= SUBSTEP) {
    rope.pending -= SUBSTEP;
    moved = 0;
    lambda.fill(0);
    for (let i = 1; i < last; i++) {
      const dx = x[i] - px[i];
      const dy = y[i] - py[i];
      const speed = Math.sqrt(dx * dx + dy * dy) / SUBSTEP;
      const slow = keep / (1 + feel.air * speed * SUBSTEP);
      const vx = dx * slow;
      const vy = dy * slow;
      px[i] = x[i];
      py[i] = y[i];
      x[i] += vx + fx * SUBSTEP * SUBSTEP;
      y[i] += vy + fy * SUBSTEP * SUBSTEP;
      moved = Math.max(moved, Math.abs(vx), Math.abs(vy));
    }
    x[0] = px[0] = start.x;
    y[0] = py[0] = start.y;
    x[last] = px[last] = end.x;
    y[last] = py[last] = end.y;
    // Bending: each point leans toward its neighbours' midpoint, once per
    // substep, so the links below restore the thread's length.
    for (let i = 1; i < last; i++) {
      x[i] += ((x[i - 1] + x[i + 1]) / 2 - x[i]) * feel.bend;
      y[i] += ((y[i - 1] + y[i + 1]) / 2 - y[i]) * feel.bend;
    }
    for (let pass = 0; pass < ITERATIONS; pass++) {
      // Alternate direction so neither pin is favoured.
      const forward = pass % 2 === 0;
      for (let k = 0; k < last; k++) {
        const i = forward ? k : last - 1 - k;
        const dx = x[i + 1] - x[i];
        const dy = y[i + 1] - y[i];
        const distance = Math.sqrt(dx * dx + dy * dy) || 1e-6;
        const wa = i === 0 ? 0 : 1;
        const wb = i + 1 === last ? 0 : 1;
        const delta = (-(distance - segment) - softness * lambda[i]) / (wa + wb + softness);
        lambda[i] += delta;
        const nx = (dx / distance) * delta;
        const ny = (dy / distance) * delta;
        x[i] -= nx * wa;
        y[i] -= ny * wa;
        x[i + 1] += nx * wb;
        y[i + 1] += ny * wb;
      }
      for (const { x: cx, y: cy, r } of obstacles) {
        const r2 = r * r;
        for (let i = 1; i < last; i++) {
          const dx = x[i] - cx;
          const dy = y[i] - cy;
          const dist2 = dx * dx + dy * dy;
          if (dist2 < r2 && dist2 > 1e-12) {
            const scale = r / Math.sqrt(dist2);
            x[i] = cx + dx * scale;
            y[i] = cy + dy * scale;
          }
        }
      }
    }
  }
  return moved;
}

/** Run until the rope hangs still, so it mounts at rest with no idle motion. */
export function settleRope(rope: Rope, start: Point, end: Point, obstacles: readonly Circle[] = []) {
  // Moderate extra drag: enough to finish quickly, not so much that a slow
  // fall reads as still. Stop only once a full second has passed calmly.
  let calm = 0;
  for (let i = 0; i < 600 && calm < 60; i++)
    calm = stepRope(rope, start, end, 1 / 60, obstacles, undefined, 4) < 0.0005 ? calm + 1 : 0;
}

/** Direction the rope leaves a pin at, in radians: from the first (or last) point toward its neighbour. */
export function ropeAngle(rope: Rope, atEnd: boolean): number {
  const last = rope.x.length - 1;
  const [i, j] = atEnd ? [last, last - 1] : [0, 1];
  return Math.atan2(rope.y[j] - rope.y[i], rope.x[j] - rope.x[i]);
}

/** A smooth SVG path through the rope's points. */
export function ropePath(rope: Rope): string {
  const { x, y } = rope;
  const last = x.length - 1;
  let d = `M${x[0].toFixed(2)} ${y[0].toFixed(2)}`;
  for (let i = 1; i < last; i++) {
    d += `Q${x[i].toFixed(2)} ${y[i].toFixed(2)} ${((x[i] + x[i + 1]) / 2).toFixed(2)} ${((y[i] + y[i + 1]) / 2).toFixed(2)}`;
  }
  return `${d}L${x[last].toFixed(2)} ${y[last].toFixed(2)}`;
}
