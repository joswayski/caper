/**
 * Shared spring-physics and malleable Bezier deformation engine for the
 * interactive Squishy Caper loader.
 *
 * Fast-load safety rules (mirrored in Apple, Android, Windows and Linux):
 * - Frames 0..220ms keep the mascot calm at rest so fast loads never jump or flash.
 * - Idle hopping ramps in smoothly over 220ms..570ms.
 * - Playful hint text ("psst — squish me") waits until 2.0s of loading (and hides once poked).
 * - Rotating silly sub-quips start after 2.6s while keeping "Loading your spaces…" intact.
 * - Fixed-step spring integration with clamped dt keeps motion identical at 60Hz/120Hz and
 *   immune to background tab stalls.
 * - Reduced motion disables idle bounce, spring wobble, spins, and particles while still
 *   allowing gentle expression swaps when tapped.
 */

export type SquishyMood =
  | "idle"
  | "squished"
  | "stretched"
  | "happy"
  | "blep"
  | "dizzy"
  | "worried"
  | "love"
  | "starry"
  | "smug"
  | "shy"
  | "giggle"
  | "surprised"
  | "sleepy"
  | "yay"
  | "wink"
  | "cool";

export type ParticleKind = "bubble" | "star" | "heart";

export interface SquishyParticle {
  id: number;
  kind: ParticleKind;
  x: number;
  y: number;
  vx: number;
  vy: number;
  size: number;
  age: number;
  maxAge: number;
  rotation: number;
  spin: number;
}

export interface SquishyCallout {
  id: number;
  text: string;
  x: number;
  y: number;
  age: number;
  maxAge: number;
}

export interface Point2D {
  x: number;
  y: number;
}

export interface CubicSegment {
  c1: Point2D;
  c2: Point2D;
  to: Point2D;
}

/**
 * Authentic Caper body silhouette from apps/web/public/caper-face.svg,
 * normalized around (989.5, 170.5) with radius 70 so coordinates sit in [-1, 1].
 */
export const CAPER_BODY_START: Point2D = { x: -0.1499, y: -0.7697 };

export const CAPER_BODY_SEGMENTS: readonly CubicSegment[] = [
  { c1: { x: -0.2009, y: -0.7586 }, c2: { x: -0.3038, y: -0.7198 }, to: { x: -0.3785, y: -0.6835 } },
  { c1: { x: -0.4429, y: -0.6529 }, c2: { x: -0.4629, y: -0.5729 }, to: { x: -0.53, y: -0.5657 } },
  { c1: { x: -0.5943, y: -0.5586 }, c2: { x: -0.6186, y: -0.58 }, to: { x: -0.6957, y: -0.5057 } },
  { c1: { x: -0.9529, y: -0.28 }, c2: { x: -1.01, y: 0.0486 }, to: { x: -0.8514, y: 0.3271 } },
  { c1: { x: -0.7314, y: 0.6329 }, c2: { x: -0.3957, y: 0.8014 }, to: { x: 0.02, y: 0.79 } },
  { c1: { x: 0.3171, y: 0.8014 }, c2: { x: 0.5709, y: 0.6866 }, to: { x: 0.7647, y: 0.4931 } },
  { c1: { x: 0.9256, y: 0.3325 }, c2: { x: 0.9923, y: 0.1859 }, to: { x: 0.9927, y: -0.0077 } },
  { c1: { x: 0.9934, y: -0.3826 }, c2: { x: 0.726, y: -0.6918 }, to: { x: 0.3327, y: -0.7707 } },
  { c1: { x: 0.1988, y: -0.7976 }, c2: { x: -0.0243, y: -0.7972 }, to: { x: -0.1499, y: -0.7697 } },
];

/** Iconic tilted Caper facial anchor points (matching apps/web/public/caper-face.svg). */
export const CAPER_FACE_ANCHORS = {
  leftEye: { x: -0.286, y: 0.071 } as Point2D,
  rightEye: { x: 0.448, y: -0.143 } as Point2D,
  mouth: { x: 0.095, y: 0.15 } as Point2D,
  leftCheek: { x: -0.45, y: 0.25 } as Point2D,
  rightCheek: { x: 0.56, y: 0.05 } as Point2D,
  shineStart: { x: 0.803, y: 0.226 } as Point2D,
  shineC1: { x: 0.759, y: 0.311 } as Point2D,
  shineC2: { x: 0.674, y: 0.403 } as Point2D,
  shineEnd: { x: 0.582, y: 0.467 } as Point2D,
  topShineStart: { x: -0.34, y: -0.56 } as Point2D,
  topShineC1: { x: -0.12, y: -0.66 } as Point2D,
  topShineC2: { x: 0.18, y: -0.64 } as Point2D,
  topShineEnd: { x: 0.38, y: -0.52 } as Point2D,
};

export const FAST_LOAD_CALM_SEC = 0.22;
export const IDLE_RAMP_DURATION_SEC = 0.35;
export const HINT_DELAY_SEC = 2.0;
export const QUIP_DELAY_SEC = 2.6;
/** Final window of a dizzy spin where spirals slow down and blend smoothly back into normal eyes and smile. */
export const DIZZY_RECOVER_SEC = 0.55;
/** Window over which dizzy spiral spin decelerates smoothly before recovery finishes. */
export const DIZZY_SLOWDOWN_SEC = 0.85;
/**
 * After this long without a touch, hover or reaction, a resting caper winds its
 * idle play down and holds still until touched, so empty screens stop drawing.
 */
export const IDLE_REST_SEC = 8;

export const WAITING_QUIPS = [
  "waking up the capers…",
  "polishing the brine jar…",
  "tuning the voice pipes…",
  "rounding up your channels…",
  "still going — squish away",
] as const;

export const POKE_CALLOUTS = [
  "boing!",
  "squish!",
  "bloop!",
  "plop!",
  "bonk!",
  "giggle!",
  "extra briny!",
  "sparkly!",
] as const;

const RELEASE_MOOD_CYCLE: readonly SquishyMood[] = [
  "happy",
  "giggle",
  "surprised",
  "shy",
  "blep",
  "love",
  "smug",
  "starry",
  "happy",
  "shy",
  "giggle",
  "sleepy",
  "starry",
  "blep",
  "love",
  "smug",
];

/** Faces for a real pull that wasn't hard enough to fling. */
const PULL_MOOD_CYCLE: readonly SquishyMood[] = [
  "yay",
  "wink",
  "cool",
  "giggle",
  "starry",
  "yay",
  "surprised",
  "wink",
  "love",
  "cool",
];

/**
 * Release thresholds, in caper radii. A finger easily moves half a radius on a
 * small mobile caper, so a pull must travel past PULL_TRAVEL to count as one,
 * and only a big stretch (about 1.45 radii straight) or a long drag flings.
 */
export const STRETCHED_FACE_STRETCH = 0.6;
export const PULL_TRAVEL = 0.4;
export const FLING_STRETCH = 0.95;
export const FLING_TRAVEL = 1.6;

const FLING_CALLOUTS = ["wheee!", "spinny!", "woozy!", "weee!"] as const;
const RAPID_DIZZY_CALLOUTS = ["whoaaa!", "too fast!", "so dizzy!"] as const;

function calloutForMood(mood: SquishyMood, pokes: number): string {
  const pick = (words: readonly string[]) => words[(pokes - 1) % words.length] ?? words[0]!;
  switch (mood) {
    case "happy":
      return pick(["boing!", "squish!", "bloop!", "plop!"]);
    case "giggle":
      return pick(["hehehe!", "giggle!", "tickles!"]);
    case "surprised":
      return pick(["oh!", "boop!", "bonk!", "huh?!"]);
    case "shy":
      return pick(["eep!", "heehee", "stahp~"]);
    case "blep":
      return pick(["blep!", "mlem!", "extra briny!"]);
    case "love":
      return pick(["aww ♥", "luv u!", "sweet!"]);
    case "smug":
      return pick(["heh.", "smooth.", "nice."]);
    case "starry":
      return pick(["sparkly!", "ooh!", "shiny!"]);
    case "sleepy":
      return pick(["yawn…", "cozy…", "zzz"]);
    case "yay":
      return pick(["yay!", "sproing!", "again!"]);
    case "wink":
      return pick(["wink!", "gotcha~", "hehe ;)"]);
    case "cool":
      return pick(["cool.", "chill.", "no sweat."]);
    case "dizzy":
      return pick(FLING_CALLOUTS);
    default:
      return pick(POKE_CALLOUTS);
  }
}

export type SquishyIdleStyle = "bounce" | "sway" | "breathe" | "waddle" | "buzz" | "tilt";

export interface SquishyCaperState {
  elapsed: number;
  reducedMotion: boolean;
  error: boolean;
  /** False for loading indicators, whose idle play never rests. */
  restsWhenIdle: boolean;
  /** Distinct idle choreography so sibling platform Capers don't all do the same hop. */
  idleStyle: SquishyIdleStyle;
  /** `elapsed` at the last touch, hover or reaction. */
  activeAt: number;

  // Pointer & malleable drag
  pressed: boolean;
  hovering: boolean;
  dragTargetX: number;
  dragTargetY: number;
  dragStartX: number;
  dragStartY: number;
  dragTravel: number;
  /** `elapsed` when the current press began, for how long it was held. */
  pressedAt: number;
  hoverX: number;
  hoverY: number;

  // Damped spring state
  pullX: number;
  pullY: number;
  pullVx: number;
  pullVy: number;
  squish: number;
  squishV: number;
  spin: number;
  spinV: number;

  // Idle bounce & gaze
  hopPhase: number;
  hopY: number;
  idleSquish: number;
  lookX: number;
  lookY: number;
  blinkTimer: number;
  blinkProgress: number;

  // Goofy mood & reactions
  pokes: number;
  rapidPokes: number;
  lastPokeElapsed: number;
  mood: SquishyMood;
  moodTimer: number;
  /** Monotonically integrated dizzy eye spiral angle (degrees) so spin decelerates smoothly without reversing. */
  dizzySpin: number;
  ambientSparkleTimer: number;
  nextId: number;
  particles: SquishyParticle[];
  callout: SquishyCallout | null;
}

export function createSquishyState(options?: {
  reducedMotion?: boolean;
  error?: boolean;
  restsWhenIdle?: boolean;
  idleStyle?: SquishyIdleStyle;
}): SquishyCaperState {
  return {
    elapsed: 0,
    reducedMotion: options?.reducedMotion ?? false,
    error: options?.error ?? false,
    restsWhenIdle: options?.restsWhenIdle ?? true,
    idleStyle: options?.idleStyle ?? "bounce",
    activeAt: 0,
    pressed: false,
    hovering: false,
    dragTargetX: 0,
    dragTargetY: 0,
    dragStartX: 0,
    dragStartY: 0,
    dragTravel: 0,
    pressedAt: 0,
    hoverX: 0,
    hoverY: 0,
    pullX: 0,
    pullY: 0,
    pullVx: 0,
    pullVy: 0,
    squish: 0,
    squishV: 0,
    spin: 0,
    spinV: 0,
    hopPhase: 0,
    hopY: 0,
    idleSquish: 0,
    lookX: 0,
    lookY: 0,
    blinkTimer: 2.2,
    blinkProgress: 0,
    pokes: 0,
    rapidPokes: 0,
    lastPokeElapsed: -10,
    mood: options?.error ? "worried" : "idle",
    moodTimer: 0,
    dizzySpin: 0,
    ambientSparkleTimer: 0.72,
    nextId: 1,
    particles: [],
    callout: null,
  };
}

/**
 * Sneaky "crossing the street" left/right eye look when idle:
 * peeks left, peeks right, sneaks one quick re-check left, then faces forward.
 */
export function sneakyPeekGaze(elapsed: number): { lookX: number; lookY: number; lean: number } {
  if (elapsed <= FAST_LOAD_CALM_SEC) return { lookX: 0, lookY: 0, lean: 0 };
  const t = (elapsed - FAST_LOAD_CALM_SEC) % 3.5;
  if (t < 0.14) return { lookX: 0, lookY: -0.04, lean: 0 };
  if (t < 0.68) return { lookX: -1.18, lookY: -0.08, lean: -0.038 }; // peek left!
  if (t < 1.24) return { lookX: 1.18, lookY: -0.08, lean: 0.038 }; // peek right!
  if (t < 1.6) return { lookX: -0.92, lookY: -0.05, lean: -0.028 }; // quick re-check left!
  if (t < 2.02) return { lookX: 0, lookY: 0.04, lean: 0 }; // coast is clear!
  const rest = t - 2.02;
  return {
    lookX: Math.sin(rest * 2.1) * 0.34,
    lookY: Math.cos(rest * 1.6) * 0.14,
    lean: 0,
  };
}

/**
 * Smooth 0..1 recovery blend during the tail of a dizzy mood so spiral eyes,
 * wavy mouth, and rosy blush ease back into the normal idle face instead of snapping.
 */
export function squishyDizzyRecovery(state: SquishyCaperState): number {
  if (state.mood !== "dizzy" || state.error || state.moodTimer >= DIZZY_RECOVER_SEC) return 0;
  return smoothstep(1 - state.moodTimer / DIZZY_RECOVER_SEC);
}

/** Soft rosy blush opacity: bright on joyful/squished/shy/love moods, warm and subtle while idling or hovering. */
export function squishyBlushOpacity(state: SquishyCaperState): number {
  if (state.error) return 0;
  if (state.mood === "shy" || state.mood === "love") return 0.78;
  const ramp = idleMotionRamp(state.elapsed);
  const idleBlush = state.hovering ? 0.44 : 0.28 * ramp;
  if (state.mood === "dizzy") {
    const recover = squishyDizzyRecovery(state);
    return 0.62 + (idleBlush - 0.62) * recover;
  }
  if (
    state.mood === "squished" ||
    state.mood === "happy" ||
    state.mood === "blep" ||
    state.mood === "giggle" ||
    state.mood === "starry" ||
    state.mood === "yay" ||
    state.mood === "wink"
  ) {
    return 0.62;
  }
  return idleBlush;
}

function clamp(v: number, lo: number, hi: number): number {
  return v < lo ? lo : v > hi ? hi : v;
}

function smoothstep(t: number): number {
  const c = clamp(t, 0, 1);
  return c * c * (3 - 2 * c);
}

/** Rubber-band curve so pulling far stretches softly instead of snapping harshly. */
export function rubberBand(value: number, limit = 1.15): number {
  const sign = value < 0 ? -1 : 1;
  const abs = Math.abs(value);
  return sign * limit * Math.tanh(abs / limit);
}

/**
 * 0 during the first 220ms so ultra-fast loads remain completely calm,
 * then smoothly ramps to 1 over 350ms.
 */
export function idleMotionRamp(elapsed: number): number {
  return smoothstep((elapsed - FAST_LOAD_CALM_SEC) / IDLE_RAMP_DURATION_SEC);
}

/** 1 while the idle play runs; winds to 0 once a resting caper has gone `IDLE_REST_SEC` without interaction. */
function restRamp(state: SquishyCaperState): number {
  if (!state.restsWhenIdle) return 1;
  return 1 - smoothstep((state.elapsed - state.activeAt - IDLE_REST_SEC) / IDLE_RAMP_DURATION_SEC);
}

/** A resting caper whose idle play has wound down: nothing moves until it is touched or hovered. */
export function squishyAtRest(state: SquishyCaperState): boolean {
  return (
    !state.pressed &&
    !state.hovering &&
    state.mood === "idle" &&
    state.particles.length === 0 &&
    state.callout === null &&
    restRamp(state) === 0 &&
    state.blinkProgress === 0 &&
    [
      state.squish,
      state.squishV,
      state.hopY,
      state.idleSquish,
      state.lookX,
      state.lookY,
      state.spin,
      state.spinV,
      state.pullX,
      state.pullY,
      state.pullVx,
      state.pullVy,
    ].every((value) => Math.abs(value) < 0.002)
  );
}

/**
 * Hint opacity: stays hidden on fast loads and fades in softly after 2.0s
 * if the user hasn't already discovered that the Caper is squishy.
 */
export function squishyHintOpacity(state: SquishyCaperState): number {
  if (state.error || state.pokes > 0 || state.pressed) return 0;
  return smoothstep((state.elapsed - HINT_DELAY_SEC) / 0.45);
}

/**
 * Secondary playful caption shown softly beneath "Loading your spaces…".
 * Returns null on fast loads (< 2.6s unless poked) so fast loads stay clean.
 */
export function squishySubCaption(state: SquishyCaperState): string | null {
  if (state.error) return null;
  if (state.pokes > 0) {
    if (state.mood === "dizzy") return "whoaaa—dizzy!!";
    if (state.mood === "blep") return "blep.";
    if (state.mood === "love") return "aww, thanks!";
    if (state.mood === "starry") return "oooh, shiny!";
    if (state.mood === "smug") return "too smooth.";
    if (state.mood === "shy") return "heehee, stop it~";
    if (state.mood === "giggle") return "hey, that tickles!";
    if (state.mood === "surprised") return "whoa, boop!";
    if (state.mood === "sleepy") return "five more minutes…";
    if (state.mood === "yay") return "again, again!";
    if (state.mood === "wink") return "you're fun ;)";
    if (state.mood === "cool") return "stretched, not stirred.";
    if (state.pokes >= 10) return `${state.pokes} squishes! new record?`;
    if (state.pokes >= 6) return "okay okay, still loading!";
    if (state.pokes >= 3) return "hey, that tickles!";
    if (state.pokes === 2) return "squishy, right?";
    return "boing!";
  }
  if (state.elapsed < QUIP_DELAY_SEC) return null;
  const idx = Math.floor((state.elapsed - QUIP_DELAY_SEC) / 3.4) % WAITING_QUIPS.length;
  return WAITING_QUIPS[idx] ?? WAITING_QUIPS[0];
}

export function setSquishyOptions(
  state: SquishyCaperState,
  options: { reducedMotion?: boolean; error?: boolean },
): void {
  if (options.reducedMotion !== undefined) {
    state.reducedMotion = options.reducedMotion;
    if (state.reducedMotion) {
      state.pullX = 0;
      state.pullY = 0;
      state.pullVx = 0;
      state.pullVy = 0;
      state.squish = 0;
      state.squishV = 0;
      state.spin = 0;
      state.spinV = 0;
      state.hopY = 0;
      state.idleSquish = 0;
      state.particles = [];
    }
  }
  if (options.error !== undefined && options.error !== state.error) {
    state.error = options.error;
    state.mood = state.error ? "worried" : "idle";
    state.moodTimer = 0;
  }
}

/** Pointer pressed at normalized coordinates relative to caper center ([-1, 1] is the body radius). */
export function pressSquishy(state: SquishyCaperState, nx: number, ny: number): void {
  state.pressed = true;
  state.dragStartX = clamp(nx, -1.5, 1.5);
  state.dragStartY = clamp(ny, -1.5, 1.5);
  state.dragTargetX = clamp(nx * 0.25, -0.35, 0.35);
  state.dragTargetY = clamp(ny * 0.25, -0.35, 0.35);
  state.dragTravel = 0;
  state.pressedAt = state.elapsed;

  if (state.reducedMotion) {
    state.pokes += 1;
    state.mood = pickReducedMotionMood(state.pokes);
    state.moodTimer = 1.6;
    spawnCallout(state, calloutForMood(state.mood, state.pokes), 0, -0.95);
    return;
  }

  state.squishV += 4.2;
  state.mood = "squished";
  state.moodTimer = 0;
}

/**
 * How hard a squish was, 0 to 1: how far it was stretched (full at 1.2
 * caper radii) or how long it was held (full at 2 s), whichever is more.
 * A quick tap is 0.
 */
export function squishPower(stretch: number, holdSec: number): number {
  const byStretch = stretch / 1.2;
  const byHold = (holdSec - 0.25) / 1.75;
  const power = Math.max(byStretch, byHold);
  return Number.isFinite(power) ? clamp(power, 0, 1) : 0;
}

/** Pointer moved while pressed or hovering (normalized coordinates relative to center). */
export function moveSquishy(state: SquishyCaperState, nx: number, ny: number): void {
  state.hovering = true;
  state.hoverX = clamp(nx, -2.5, 2.5);
  state.hoverY = clamp(ny, -2.5, 2.5);

  if (!state.pressed || state.reducedMotion) return;

  const dx = nx - state.dragStartX;
  const dy = ny - state.dragStartY;
  const nextX = rubberBand(dx * 0.95, 1.15);
  const nextY = rubberBand(dy * 0.95, 1.15);
  state.dragTravel = Math.max(state.dragTravel, Math.hypot(dx, dy));
  state.dragTargetX = nextX;
  state.dragTargetY = nextY;

  const stretchMag = Math.hypot(nextX, nextY);
  state.mood = stretchMag > STRETCHED_FACE_STRETCH ? "stretched" : "squished";
}

export function leaveSquishy(state: SquishyCaperState): void {
  state.hovering = false;
}

/** Pointer released — snaps back with jelly spring overshoot, bursts particles, and updates mood! */
export function releaseSquishy(state: SquishyCaperState): { flung: boolean; pokes: number; power: number } {
  if (!state.pressed) return { flung: false, pokes: state.pokes, power: 0 };
  state.pressed = false;

  const stretchMag = Math.hypot(state.pullX, state.pullY);
  const power = squishPower(Math.max(stretchMag, state.dragTravel * 0.8), state.elapsed - state.pressedAt);
  if (state.reducedMotion) {
    return { flung: false, pokes: state.pokes, power };
  }

  const flung = stretchMag > FLING_STRETCH || state.dragTravel > FLING_TRAVEL;
  const pulled = state.dragTravel > PULL_TRAVEL;

  // Record poke cadence
  const sinceLast = state.elapsed - state.lastPokeElapsed;
  state.rapidPokes = sinceLast < 0.85 ? state.rapidPokes + 1 : 1;
  state.lastPokeElapsed = state.elapsed;
  state.pokes += 1;

  // Spring pop impulse on release
  state.squishV -= flung ? 9.5 : 7.4;
  state.pullVx -= state.pullX * 5.2;
  state.pullVy -= state.pullY * 5.2;

  const rapidBurst = !flung && state.rapidPokes >= 9;
  if (flung || rapidBurst) {
    // Reset cadence after a dizzy burst so fast clicking keeps cycling emotions instead of repeating "whoaaa!".
    state.rapidPokes = 0;
    const dir = state.pullX >= 0 ? 1 : -1;
    state.spinV += dir * (flung ? 14.5 : 12.0);
    state.mood = "dizzy";
    state.moodTimer = 2.1;
    spawnParticles(state, 8, "star");
    const words = flung ? FLING_CALLOUTS : RAPID_DIZZY_CALLOUTS;
    const word = words[(state.pokes - 1) % words.length] ?? words[0];
    spawnCallout(state, word, clamp(state.pullX * 0.4, -0.5, 0.5), -1.12);
  } else {
    const dir = state.pokes % 2 === 0 ? 1 : -1;
    const cycle = pulled ? PULL_MOOD_CYCLE : RELEASE_MOOD_CYCLE;
    const mood = cycle[(state.pokes - 1) % cycle.length] ?? "happy";
    const spinBoost = pulled ? 5.2 : mood === "blep" || mood === "starry" ? 4.5 : mood === "sleepy" ? 1.8 : 3.2;
    state.spinV += dir * spinBoost;
    state.mood = mood;
    state.moodTimer = pulled || mood === "blep" || mood === "love" || mood === "starry" ? 1.9 : 1.6;
    const particleBias: ParticleKind | null =
      mood === "love" || mood === "shy"
        ? "heart"
        : mood === "starry" || mood === "yay" || mood === "wink"
          ? "star"
          : null;
    spawnParticles(state, mood === "love" || mood === "starry" || mood === "yay" ? 6 : 4, particleBias);
    spawnCallout(state, calloutForMood(mood, state.pokes), dir * 0.18, -1.08);
  }

  state.dragTargetX = 0;
  state.dragTargetY = 0;
  return { flung, pokes: state.pokes, power };
}

/** Keyboard or scripted tap-poke (press + immediate lively bounce). */
export function pokeSquishy(state: SquishyCaperState, fling = false): void {
  pressSquishy(state, fling ? 0.8 : 0, fling ? -0.3 : 0.1);
  if (!state.reducedMotion) {
    if (fling) {
      state.pullX = 1.0;
      state.pullY = -0.42;
      state.dragTravel = 1.8;
    } else {
      state.squish = 0.36;
      state.pullX = state.pokes % 2 === 0 ? 0.16 : -0.16;
      state.pullY = 0.12;
    }
  }
  releaseSquishy(state);
}

/** Anticipation crouch right before bursting into the live demo window. */
export function crouchSquishy(state: SquishyCaperState): void {
  state.pressed = false;
  state.mood = "happy";
  state.moodTimer = 0.8;
  if (state.reducedMotion) return;
  state.squishV += 8.6;
  spawnParticles(state, 5, "star");
}

const NUDGE_MOODS: readonly SquishyMood[] = ["happy", "giggle", "surprised", "yay", "wink", "starry"];

/** Physical jelly bounce + glance when a network message hits a Caper mascot (silent, no poke inflation). */
export function nudgeSquishy(state: SquishyCaperState, dirX = 0, dirY = 0, strength = 1): void {
  state.activeAt = state.elapsed;
  const clamped = Math.max(0.4, Math.min(1.6, strength));
  if (!state.pressed && state.mood !== "dizzy") {
    const idx = Math.abs(Math.floor(state.elapsed * 7 + dirX * 3 + dirY * 5)) % NUDGE_MOODS.length;
    state.mood = clamped >= 1.2 ? "yay" : (NUDGE_MOODS[idx] ?? "happy");
    state.moodTimer = Math.max(state.moodTimer, 0.55 + clamped * 0.22);
  }
  if (state.reducedMotion) return;
  state.squishV += 5.8 * clamped;
  state.pullVx += dirX * 4.4 * clamped;
  state.pullVy += dirY * 4.4 * clamped;
  state.spinV += dirX * 2.2 * clamped;
  state.lookX = Math.max(-1, Math.min(1, dirX * 0.95));
  state.lookY = Math.max(-1, Math.min(1, dirY * 0.95));
  if (clamped >= 1.15) {
    spawnParticles(state, 3, "star");
  }
}

function pickReducedMotionMood(pokes: number): SquishyMood {
  const cycle: SquishyMood[] = [
    "happy",
    "giggle",
    "blep",
    "love",
    "starry",
    "shy",
    "smug",
    "surprised",
    "sleepy",
    "yay",
    "wink",
    "cool",
  ];
  return cycle[(pokes - 1) % cycle.length] ?? "happy";
}

function spawnCallout(state: SquishyCaperState, text: string, x: number, y: number): void {
  state.callout = {
    id: state.nextId++,
    text,
    x,
    y,
    age: 0,
    maxAge: 0.95,
  };
}

function spawnParticles(state: SquishyCaperState, count: number, bias: ParticleKind | null): void {
  const kinds: ParticleKind[] =
    bias === "heart"
      ? ["heart", "heart", "bubble", "star"]
      : bias === "star"
        ? ["star", "bubble", "star", "bubble", "heart"]
        : ["bubble", "bubble", "star", "heart"];
  for (let i = 0; i < count; i++) {
    const angle =
      -Math.PI * 0.88 + (Math.PI * 0.76 * i) / Math.max(1, count - 1) + (((state.nextId * 37) % 10) - 5) * 0.04;
    const speed = 1.45 + ((state.nextId * 53) % 10) * 0.12;
    state.particles.push({
      id: state.nextId++,
      kind: kinds[(state.nextId + i) % kinds.length] ?? "bubble",
      x: state.pullX * 0.35 + Math.cos(angle) * 0.55,
      y: state.pullY * 0.35 + Math.sin(angle) * 0.45,
      vx: Math.cos(angle) * speed,
      vy: Math.sin(angle) * speed - 0.55,
      size: 0.085 + ((state.nextId * 19) % 5) * 0.018,
      age: 0,
      maxAge: 0.65 + ((state.nextId * 29) % 5) * 0.08,
      rotation: angle,
      spin: (i % 2 === 0 ? 1 : -1) * 3.8,
    });
  }
  if (state.particles.length > 16) {
    state.particles.splice(0, state.particles.length - 16);
  }
}

function spawnAmbientSparkle(state: SquishyCaperState): void {
  const kinds: ParticleKind[] = ["star", "bubble", "heart", "bubble"];
  const side = state.nextId % 2 === 0 ? 1 : -1;
  const angle = -Math.PI / 2 + side * (0.45 + ((state.nextId * 17) % 5) * 0.12);
  state.particles.push({
    id: state.nextId++,
    kind: kinds[state.nextId % kinds.length] ?? "bubble",
    x: side * (0.62 + ((state.nextId * 13) % 4) * 0.08),
    y: -0.35 + ((state.nextId * 11) % 4) * 0.12,
    vx: Math.cos(angle) * 0.62,
    vy: Math.sin(angle) * 0.78 - 0.25,
    size: 0.072 + ((state.nextId * 7) % 3) * 0.014,
    age: 0,
    maxAge: 0.85,
    rotation: angle,
    spin: side * 2.4,
  });
  if (state.particles.length > 16) {
    state.particles.splice(0, state.particles.length - 16);
  }
}

/**
 * Advances simulation by `rawDt` seconds.
 * Clamps large gaps and substeps at <= 1/60s so springs are frame-rate independent
 * and never explode after a stalled frame or background tab wake-up.
 */
export function stepSquishy(state: SquishyCaperState, rawDt: number): void {
  const dt = clamp(Number.isFinite(rawDt) ? rawDt : 0, 0, 0.05);
  if (dt <= 0) return;

  state.elapsed += dt;

  // Mood recovery timer & decelerating dizzy eye spin
  if (!state.pressed && state.mood === "dizzy") {
    const slowdown = state.moodTimer < DIZZY_SLOWDOWN_SEC ? smoothstep(1 - state.moodTimer / DIZZY_SLOWDOWN_SEC) : 0;
    const speedFactor = 0.12 + 0.88 * (1 - slowdown);
    state.dizzySpin = (state.dizzySpin + dt * 320 * speedFactor) % 360;
  }
  if (!state.pressed && state.moodTimer > 0) {
    state.moodTimer = Math.max(0, state.moodTimer - dt);
    if (state.moodTimer === 0) {
      state.mood = state.error ? "worried" : "idle";
    }
  }

  // Callout lifetime
  if (state.callout) {
    state.callout.age += dt;
    if (state.callout.age >= state.callout.maxAge) {
      state.callout = null;
    }
  }

  if (state.pressed || state.hovering || state.moodTimer > 0 || state.callout) state.activeAt = state.elapsed;

  if (state.reducedMotion) {
    state.hopY = 0;
    state.idleSquish = 0;
    state.blinkProgress = 0;
    state.lookX = 0;
    state.lookY = 0;
    return;
  }

  // Fixed substeps for rock-solid spring stability across 60Hz/120Hz/240Hz
  let remaining = dt;
  const maxStep = 1 / 60;
  while (remaining > 1e-5) {
    const h = Math.min(remaining, maxStep);
    stepSub(state, h);
    remaining -= h;
  }
}

function stepSub(state: SquishyCaperState, dt: number): void {
  const rest = restRamp(state);
  const ramp = state.error ? 0 : idleMotionRamp(state.elapsed) * rest;
  const sneaky = !state.pressed && !state.hovering && !state.error ? sneakyPeekGaze(state.elapsed) : null;

  // Pull spring (stiff & responsive while grabbed, bouncy jelly on release)
  const pullK = state.pressed ? 340 : 250;
  const pullC = state.pressed ? 24 : 11.2;
  const targetX = state.pressed ? state.dragTargetX : 0;
  const targetY = state.pressed ? state.dragTargetY : 0;
  state.pullVx += ((targetX - state.pullX) * pullK - state.pullVx * pullC) * dt;
  state.pullVy += ((targetY - state.pullY) * pullK - state.pullVy * pullC) * dt;
  state.pullX = clamp(state.pullX + state.pullVx * dt, -1.45, 1.45);
  state.pullY = clamp(state.pullY + state.pullVy * dt, -1.45, 1.45);

  // Squish spring
  const squishTarget = state.pressed
    ? Math.max(0.14, 0.44 - Math.hypot(state.dragTargetX, state.dragTargetY) * 0.25)
    : 0;
  const squishK = state.pressed ? 310 : 285;
  const squishC = state.pressed ? 22 : 11.6;
  state.squishV += ((squishTarget - state.squish) * squishK - state.squishV * squishC) * dt;
  state.squish = clamp(state.squish + state.squishV * dt, -0.65, 0.72);

  // Subtle, distinct tilt & spin spring per platform
  const style = state.idleStyle;
  const t = state.elapsed;
  let idleSpin = (sneaky?.lean ?? 0) * ramp;
  if (style === "sway") {
    // Mac: calm, buoyant apple rock
    idleSpin = (Math.sin(t * 1.45) * 0.1 + Math.sin(t * 0.72) * 0.03) * ramp;
  } else if (style === "breathe") {
    // Windows: subtle grounded tilt
    idleSpin = Math.sin(t * 1.1) * 0.035 * ramp;
  } else if (style === "waddle") {
    // Linux: cozy, gentle penguin waddle
    idleSpin = Math.sin(t * 2.7) * 0.13 * ramp;
  } else if (style === "buzz") {
    // iPhone: poised, with a gentle notification buzz every 3.4s
    const cycle = t % 3.4;
    const buzzing = cycle < 0.42 ? Math.sin((cycle / 0.42) * Math.PI) : 0;
    idleSpin = Math.sin(t * 48) * 0.095 * buzzing * ramp;
  } else if (style === "tilt") {
    // Android: gentle curious head-tilt left-hold-right
    const wave = Math.sin(t * 1.15);
    idleSpin = Math.tanh(wave * 2.2) * 0.15 * ramp;
  }

  const spinTarget = state.pressed
    ? clamp(state.pullX * 0.28, -0.35, 0.35)
    : state.hovering && !state.error
      ? clamp(state.hoverX * 0.045, -0.06, 0.06)
      : idleSpin;
  const spinK = state.pressed ? 180 : style === "buzz" ? 340 : 145;
  const spinC = state.pressed ? 18 : style === "buzz" ? 13 : 8.6;
  state.spinV += ((spinTarget - state.spin) * spinK - state.spinV * spinC) * dt;
  state.spin = clamp(state.spin + state.spinV * dt, -Math.PI * 3, Math.PI * 3);

  // Idle vertical & squish choreography (5 unmistakably different motions!)
  if (!state.pressed && !state.error && ramp > 0) {
    let targetHopY = 0;
    let targetIdleSquish = 0;

    if (style === "bounce") {
      state.hopPhase += dt * 4.35;
      const rawWave = Math.sin(state.hopPhase);
      const bounce = Math.max(0, rawWave);
      const landSquish = Math.max(0, -rawWave);
      targetHopY = -bounce * bounce * 0.24 * ramp;
      targetIdleSquish = (landSquish * 0.14 - bounce * 0.09) * ramp;

      state.ambientSparkleTimer -= dt;
      if (state.ambientSparkleTimer <= 0) {
        state.ambientSparkleTimer = 1.05 + ((state.nextId * 23) % 5) * 0.14;
        if (state.particles.length < 4) {
          spawnAmbientSparkle(state);
        }
      }
    } else if (style === "sway") {
      // Mac: slow, buoyant hover-rock
      targetHopY = -(0.5 + 0.5 * Math.sin(t * 1.45 - Math.PI / 2)) * 0.055 * ramp;
      targetIdleSquish = Math.sin(t * 1.45) * 0.045 * ramp;
    } else if (style === "breathe") {
      // Windows: subtle grounded breathing pulse
      const pulse = Math.sin(t * 1.9);
      targetHopY = 0;
      targetIdleSquish = pulse * 0.055 * ramp;
    } else if (style === "waddle") {
      // Linux: cozy little penguin step
      const step = Math.abs(Math.sin(t * 2.7));
      targetHopY = -step * 0.065 * ramp;
      targetIdleSquish = (0.04 - step * 0.055) * ramp;
    } else if (style === "buzz") {
      // iPhone: still until a gentle notification lift every 3.4s
      const cycle = t % 3.4;
      const ping = cycle < 0.46 ? Math.sin((cycle / 0.46) * Math.PI) : 0;
      targetHopY = -ping * 0.095 * ramp;
      targetIdleSquish = -ping * 0.055 * ramp;
    } else if (style === "tilt") {
      // Android: subtle curious stretch on head tilt
      const curiosity = Math.abs(Math.sin(t * 1.15));
      targetHopY = -curiosity * 0.05 * ramp;
      targetIdleSquish = (0.03 - curiosity * 0.06) * ramp;
    }

    const blend = Math.min(1, dt * 13);
    state.hopY += (targetHopY - state.hopY) * blend;
    state.idleSquish += (targetIdleSquish - state.idleSquish) * blend;
  } else {
    const blend = Math.min(1, dt * 14);
    state.hopY += (0 - state.hopY) * blend;
    state.idleSquish += (0 - state.idleSquish) * blend;
  }

  // Smooth eye gaze tracking (custom idle gaze per platform!)
  let targetLookX = 0;
  let targetLookY = 0;
  if (state.pressed) {
    targetLookX = clamp(state.pullX * 0.95, -1.2, 1.2);
    targetLookY = clamp(state.pullY * 0.95, -1.0, 1.0);
  } else if (state.hovering) {
    targetLookX = clamp(state.hoverX * 0.72, -1.25, 1.25);
    targetLookY = clamp(state.hoverY * 0.65, -1.0, 1.0);
  } else if (ramp > 0) {
    if (style === "buzz") {
      // iPhone glances softly up at its expanding Dynamic Island on each notification
      const cycle = t % 3.4;
      const lookingUp = cycle < 1.15 ? Math.sin((cycle / 1.15) * Math.PI) : 0;
      targetLookX = Math.sin(t * 0.8) * 0.18 * ramp;
      targetLookY = -lookingUp * 0.62 * ramp;
    } else if (style === "tilt") {
      // Android glances gently left & right in sync with its tilt
      targetLookX = Math.tanh(Math.sin(t * 1.15) * 2.2) * 0.55 * ramp;
      targetLookY = -0.1 * ramp;
    } else if (style === "waddle") {
      targetLookX = Math.sin(t * 1.35) * 0.42 * ramp;
      targetLookY = Math.cos(t * 2.7) * 0.1 * ramp;
    } else if (style === "sway") {
      targetLookX = Math.sin(t * 1.45) * 0.35 * ramp;
      targetLookY = -0.05 * ramp;
    } else if (style === "breathe") {
      // Windows scans calmly around the 4 quadrants
      targetLookX = Math.cos(t * 1.15) * 0.36 * ramp;
      targetLookY = Math.sin(t * 1.15) * 0.26 * ramp;
    } else if (sneaky) {
      targetLookX = sneaky.lookX * ramp;
      targetLookY = sneaky.lookY * ramp;
    }
  }
  const gazeBlend = Math.min(1, dt * 14);
  state.lookX += (targetLookX - state.lookX) * gazeBlend;
  state.lookY += (targetLookY - state.lookY) * gazeBlend;

  // Natural blinking; resting eyes stay open: a blink in progress finishes, the next waits.
  if (rest > 0 || state.blinkTimer < 0.14) {
    state.blinkTimer -= dt;
    if (state.blinkTimer <= 0) {
      state.blinkTimer = 2.6 + (Math.floor(state.elapsed * 13) % 7) * 0.28;
    }
  }
  state.blinkProgress = state.blinkTimer < 0.14 ? Math.sin((state.blinkTimer / 0.14) * Math.PI) : 0;

  // Particles
  for (let i = state.particles.length - 1; i >= 0; i--) {
    const p = state.particles[i]!;
    p.age += dt;
    if (p.age >= p.maxAge) {
      state.particles.splice(i, 1);
      continue;
    }
    p.vy += 1.65 * dt;
    p.x += p.vx * dt;
    p.y += p.vy * dt;
    p.vx *= Math.pow(0.25, dt);
    p.rotation += p.spin * dt;
  }
}

/**
 * Deforms a normalized Caper coordinate (nx, ny) using volume-preserving
 * squash/stretch, directional malleable putty pull, rotation, and idle hop.
 */
export function deformCaperPoint(state: SquishyCaperState, nx: number, ny: number, faceParallax = 0): Point2D {
  const totalSquish = clamp(state.squish + state.idleSquish, -0.58, 0.65);

  // 1. Volume-preserving squash & stretch + plump tummy flare when flattened
  const sy = clamp(1 - totalSquish * 0.4, 0.58, 1.45);
  let sx = 1 / Math.sqrt(sy);
  if (totalSquish > 0 && ny > 0) {
    sx += ny * totalSquish * 0.18;
  }

  let x = nx * sx;
  let y = ny * sy;

  // 2. Malleable directional putty pull (the grabbed side stretches further!)
  const px = state.pullX;
  const py = state.pullY;
  const pullMag = Math.hypot(px, py);
  if (pullMag > 0.001) {
    const ux = px / pullMag;
    const uy = py / pullMag;
    const along = nx * ux + ny * uy;
    const perp = -nx * uy + ny * ux;

    // Points aligned with pull stretch more; perpendicular waist cinches softly
    const pullWeight = 0.42 + 0.58 * clamp(along, -0.45, 1.0);
    const cinch = 1 - 0.14 * Math.min(pullMag, 1.15);
    const stretchAlong = along + pullMag * 0.56 * pullWeight;
    const cinchedPerp = perp * cinch;

    const pulledX = stretchAlong * ux - cinchedPerp * uy;
    const pulledY = stretchAlong * uy + cinchedPerp * ux;

    // Blend cleanly from squash coordinates so small pulls stay silky smooth
    const blend = Math.min(1, pullMag * 1.4);
    x = x + (pulledX - nx) * blend;
    y = y + (pulledY - ny) * blend;
  }

  // Slight extra shift for facial features so they feel sculpted on a 3D berry
  if (faceParallax > 0) {
    x += px * faceParallax;
    y += py * faceParallax;
  }

  // 3. Playful tilt / spin
  if (Math.abs(state.spin) > 0.0005) {
    const cos = Math.cos(state.spin);
    const sin = Math.sin(state.spin);
    const rx = x * cos - y * sin;
    const ry = x * sin + y * cos;
    x = rx;
    y = ry;
  }

  // 4. Idle bounce offset (lifts up on hop, settles onto shadow on squish)
  const settleY = totalSquish > 0 ? totalSquish * 0.14 : 0;
  y += state.hopY + settleY;

  return { x, y };
}

/** Generates the deformed SVG path `d` attribute centered at `(cx, cy)` with `radius`. */
export function buildCaperBodyPath(state: SquishyCaperState, cx: number, cy: number, radius: number): string {
  const map = (p: Point2D): string => {
    const d = deformCaperPoint(state, p.x, p.y);
    return `${(cx + d.x * radius).toFixed(2)} ${(cy + d.y * radius).toFixed(2)}`;
  };

  let d = `M ${map(CAPER_BODY_START)}`;
  for (const seg of CAPER_BODY_SEGMENTS) {
    d += ` C ${map(seg.c1)}, ${map(seg.c2)}, ${map(seg.to)}`;
  }
  return `${d} Z`;
}

/** Generates the deformed glossy lower-right cheek shine curve. */
export function buildCaperShinePath(state: SquishyCaperState, cx: number, cy: number, radius: number): string {
  const map = (p: Point2D): string => {
    const d = deformCaperPoint(state, p.x, p.y, 0.03);
    return `${(cx + d.x * radius).toFixed(2)} ${(cy + d.y * radius).toFixed(2)}`;
  };
  return `M ${map(CAPER_FACE_ANCHORS.shineStart)} C ${map(CAPER_FACE_ANCHORS.shineC1)}, ${map(CAPER_FACE_ANCHORS.shineC2)}, ${map(CAPER_FACE_ANCHORS.shineEnd)}`;
}

/** Generates the deformed soft top-left specular highlight curve. */
export function buildCaperTopShinePath(state: SquishyCaperState, cx: number, cy: number, radius: number): string {
  const map = (p: Point2D): string => {
    const d = deformCaperPoint(state, p.x, p.y, 0.02);
    return `${(cx + d.x * radius).toFixed(2)} ${(cy + d.y * radius).toFixed(2)}`;
  };
  return `M ${map(CAPER_FACE_ANCHORS.topShineStart)} C ${map(CAPER_FACE_ANCHORS.topShineC1)}, ${map(CAPER_FACE_ANCHORS.topShineC2)}, ${map(CAPER_FACE_ANCHORS.topShineEnd)}`;
}
