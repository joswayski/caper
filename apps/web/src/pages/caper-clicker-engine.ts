/**
 * Pure Cookie-Clicker-style Caper Clicker game engine.
 * Mirrored in Rust (caper_client::clicker), Swift (CaperClickerEngine), and Kotlin (CaperClickerEngine).
 */

export interface GeneratorDef {
  readonly id: string;
  readonly name: string;
  readonly tagline: string;
  readonly baseCost: number;
  readonly baseCps: number;
}

export type UpgradeEffect =
  | { kind: "clickMultiplier"; factor: number }
  | { kind: "clickCpsPercent"; percent: number }
  | { kind: "flingMultiplier"; factor: number }
  | { kind: "generatorMultiplier"; generatorId: string; factor: number }
  | { kind: "globalMultiplier"; factor: number };

export interface UpgradeDef {
  readonly id: string;
  readonly name: string;
  readonly description: string;
  readonly cost: number;
  readonly effect: UpgradeEffect;
  readonly unlock: (state: ClickerState) => boolean;
}

export interface AchievementDef {
  readonly id: string;
  readonly name: string;
  readonly description: string;
  readonly check: (state: ClickerState) => boolean;
}

export interface GoldenCaper {
  readonly id: number;
  readonly x: number; // 0.12..0.88 normalized within stage
  readonly y: number; // 0.14..0.82 normalized within stage
  readonly kind: "frenzy" | "lucky";
  remainingSec: number;
}

export interface ClickerState {
  capers: number;
  lifetimeCapers: number;
  totalClicks: number;
  totalFlings: number;
  goldenCaught: number;
  owned: Record<string, number>;
  upgrades: string[];
  achievements: string[];
  combo: number;
  comboTimerSec: number;
  frenzySec: number;
  golden: GoldenCaper | null;
  nextGoldenSec: number;
  nextGoldenId: number;
}

export const CLICKER_STORAGE_KEY = "caper.clicker.v1";
export const CLICKER_UNLOCKED_KEY = "caper.clicker.unlocked";
export const COST_GROWTH = 1.15;
/** Share of normal production the Brine Works keep while the game is closed. */
export const OFFLINE_RATE = 0.5;
/** Longest absence that still pays out (8 hours). */
export const OFFLINE_CAP_SEC = 28_800;
/** Shorter absences (a reopen, a reload) pay nothing. */
export const OFFLINE_MIN_SEC = 60;
/** How long a banner stays up after it was last set. */
export const BANNER_MS = 4_000;

export const GENERATORS: readonly GeneratorDef[] = [
  {
    id: "dropper",
    name: "Brine Dropper",
    tagline: "Drips artisanal salt water onto a single bud.",
    baseCost: 15,
    baseCps: 0.2,
  },
  {
    id: "jar",
    name: "Pickling Jar",
    tagline: "A mason jar humming with quiet fermentation.",
    baseCost: 100,
    baseCps: 1,
  },
  {
    id: "bush",
    name: "Caper Bush",
    tagline: "Sun-baked Mediterranean foliage sprouting fresh buds.",
    baseCost: 1_100,
    baseCps: 8,
  },
  {
    id: "press",
    name: "Brine Press",
    tagline: "Gently squishes capers at industrial cadence.",
    baseCost: 12_000,
    baseCps: 47,
  },
  {
    id: "orchard",
    name: "Coastal Orchard",
    tagline: "Terraced cliffside groves overlooking the Aegean.",
    baseCost: 130_000,
    baseCps: 260,
  },
  {
    id: "factory",
    name: "Pickle Factory",
    tagline: "Conveyor belts of endlessly bouncing berries.",
    baseCost: 1_400_000,
    baseCps: 1_400,
  },
  {
    id: "reactor",
    name: "Brine Reactor",
    tagline: "Harnesses pure spring-physics oscillation.",
    baseCost: 20_000_000,
    baseCps: 7_800,
  },
  {
    id: "cosmic",
    name: "Cosmic Caper",
    tagline: "Bends spacetime into one giant squishy bud.",
    baseCost: 330_000_000,
    baseCps: 44_000,
  },
];

export const UPGRADES: readonly UpgradeDef[] = [
  {
    id: "plump-fingers",
    name: "Plump Fingers",
    description: "Manual squishes earn 2× capers.",
    cost: 50,
    effect: { kind: "clickMultiplier", factor: 2 },
    unlock: (s) => s.totalClicks >= 10,
  },
  {
    id: "extra-briny",
    name: "Extra Briny",
    description: "Brine Droppers produce 2× faster.",
    cost: 250,
    effect: { kind: "generatorMultiplier", generatorId: "dropper", factor: 2 },
    unlock: (s) => (s.owned.dropper ?? 0) >= 1,
  },
  {
    id: "spring-thumbs",
    name: "Spring-Loaded Thumbs",
    description: "Each squish adds +2% of your capers/sec.",
    cost: 500,
    effect: { kind: "clickCpsPercent", percent: 0.02 },
    unlock: (s) => s.totalClicks >= 40,
  },
  {
    id: "mason-lids",
    name: "Heirloom Mason Lids",
    description: "Pickling Jars produce 2× faster.",
    cost: 1_000,
    effect: { kind: "generatorMultiplier", generatorId: "jar", factor: 2 },
    unlock: (s) => (s.owned.jar ?? 0) >= 5,
  },
  {
    id: "dizzy-slingshot",
    name: "Dizzy Slingshot",
    description: "Dizzy flings pay 10× instead of 5×.",
    cost: 2_500,
    effect: { kind: "flingMultiplier", factor: 10 },
    unlock: (s) => s.totalFlings >= 1,
  },
  {
    id: "sea-salt-mist",
    name: "Sea-Salt Mist",
    description: "Caper Bushes produce 2× faster.",
    cost: 11_000,
    effect: { kind: "generatorMultiplier", generatorId: "bush", factor: 2 },
    unlock: (s) => (s.owned.bush ?? 0) >= 5,
  },
  {
    id: "mochi-physics",
    name: "Mochi Physics",
    description: "Manual squishes earn another 2× capers.",
    cost: 25_000,
    effect: { kind: "clickMultiplier", factor: 2 },
    unlock: (s) => s.totalClicks >= 150,
  },
  {
    id: "hydraulic-jelly",
    name: "Hydraulic Jelly",
    description: "Brine Presses produce 2× faster.",
    cost: 120_000,
    effect: { kind: "generatorMultiplier", generatorId: "press", factor: 2 },
    unlock: (s) => (s.owned.press ?? 0) >= 5,
  },
  {
    id: "golden-harvest",
    name: "Golden Harvest",
    description: "All caper production +50%.",
    cost: 500_000,
    effect: { kind: "globalMultiplier", factor: 1.5 },
    unlock: (s) => s.lifetimeCapers >= 50_000,
  },
  {
    id: "eternal-brine",
    name: "Eternal Brine",
    description: "All caper production 2×.",
    cost: 5_000_000,
    effect: { kind: "globalMultiplier", factor: 2 },
    unlock: (s) => s.lifetimeCapers >= 1_000_000,
  },
];

export const ACHIEVEMENTS: readonly AchievementDef[] = [
  {
    id: "first-squish",
    name: "First Squish",
    description: "Poke the Caper once.",
    check: (s) => s.totalClicks >= 1,
  },
  {
    id: "hundred-squishes",
    name: "Hundred Club",
    description: "Squish the Caper 100 times.",
    check: (s) => s.totalClicks >= 100,
  },
  {
    id: "dizzy-spinner",
    name: "Dizzy Spinner",
    description: "Fling the Caper into a dizzy spin.",
    check: (s) => s.totalFlings >= 1,
  },
  {
    id: "jar-collector",
    name: "Jar Collector",
    description: "Own 10 Pickling Jars.",
    check: (s) => (s.owned.jar ?? 0) >= 10,
  },
  {
    id: "thousand-capers",
    name: "A Thousand Capers",
    description: "Harvest 1,000 lifetime capers.",
    check: (s) => s.lifetimeCapers >= 1_000,
  },
  {
    id: "golden-catch",
    name: "Golden Catch",
    description: "Catch a shimmering Golden Caper.",
    check: (s) => s.goldenCaught >= 1,
  },
  {
    id: "brine-baron",
    name: "Brine Baron",
    description: "Reach 100 capers per second.",
    check: (s) => computeCps(s) >= 100,
  },
  {
    id: "millionaire",
    name: "Caper Millionaire",
    description: "Harvest 1,000,000 lifetime capers.",
    check: (s) => s.lifetimeCapers >= 1_000_000,
  },
];

export function createClickerState(): ClickerState {
  return {
    capers: 0,
    lifetimeCapers: 0,
    totalClicks: 0,
    totalFlings: 0,
    goldenCaught: 0,
    owned: {},
    upgrades: [],
    achievements: [],
    combo: 0,
    comboTimerSec: 0,
    frenzySec: 0,
    golden: null,
    nextGoldenSec: 45,
    nextGoldenId: 1,
  };
}

export function generatorCost(def: GeneratorDef, ownedCount: number): number {
  return Math.ceil(def.baseCost * Math.pow(COST_GROWTH, ownedCount));
}

export function bulkPurchaseCost(def: GeneratorDef, ownedCount: number, quantity: number): number {
  let total = 0;
  for (let i = 0; i < quantity; i++) {
    total += generatorCost(def, ownedCount + i);
  }
  return total;
}

export function maxAffordable(def: GeneratorDef, ownedCount: number, bank: number): { count: number; cost: number } {
  let count = 0;
  let cost = 0;
  while (count < 100) {
    const next = generatorCost(def, ownedCount + count);
    if (cost + next > bank) break;
    cost += next;
    count += 1;
  }
  return { count, cost };
}

export function generatorCpsEach(state: ClickerState, def: GeneratorDef): number {
  let mult = 1;
  for (const id of state.upgrades) {
    const up = UPGRADES.find((u) => u.id === id);
    if (!up) continue;
    if (up.effect.kind === "generatorMultiplier" && up.effect.generatorId === def.id) {
      mult *= up.effect.factor;
    } else if (up.effect.kind === "globalMultiplier") {
      mult *= up.effect.factor;
    }
  }
  if (state.frenzySec > 0) mult *= 7;
  return def.baseCps * mult;
}

export function computeCps(state: ClickerState): number {
  let total = 0;
  for (const def of GENERATORS) {
    const count = state.owned[def.id] ?? 0;
    if (count > 0) total += count * generatorCpsEach(state, def);
  }
  return total;
}

export function comboMultiplier(combo: number): number {
  if (combo < 5) return 1;
  if (combo < 15) return 1.5;
  if (combo < 30) return 2;
  return 3;
}

export function computePerClick(state: ClickerState): number {
  let base = 1;
  let cpsBonusPct = 0;
  let globalMult = 1;
  for (const id of state.upgrades) {
    const up = UPGRADES.find((u) => u.id === id);
    if (!up) continue;
    if (up.effect.kind === "clickMultiplier") base *= up.effect.factor;
    else if (up.effect.kind === "clickCpsPercent") cpsBonusPct += up.effect.percent;
    else if (up.effect.kind === "globalMultiplier") globalMult *= up.effect.factor;
  }
  const cps = computeCps(state);
  const frenzyMult = state.frenzySec > 0 ? 7 : 1;
  return Math.max(1, (base * globalMult * frenzyMult + cps * cpsBonusPct) * comboMultiplier(state.combo));
}

export function flingMultiplier(state: ClickerState): number {
  let mult = 5;
  for (const id of state.upgrades) {
    const up = UPGRADES.find((u) => u.id === id);
    if (up?.effect.kind === "flingMultiplier") mult = Math.max(mult, up.effect.factor);
  }
  return mult;
}

/**
 * What a squish's strength multiplies it by: a tap 1×, a long hold or full
 * stretch up to 4×; a fling pays its fling multiplier, doubled at full strength.
 */
export function squishStrengthMultiplier(state: ClickerState, flung: boolean, power: number): number {
  const p = Number.isFinite(power) ? Math.min(1, Math.max(0, power)) : 0;
  return flung ? flingMultiplier(state) * (1 + p) : 1 + 3 * p;
}

/** The hint under the mascot, with the current bonuses. */
export function clickerTip(state: ClickerState): string {
  return `Squish to harvest capers · Hold or stretch for up to 4× · Fling for up to ${flingMultiplier(state) * 2}×`;
}

/** The floating reward text after a squish. */
export function squishPopText(earned: number, flung: boolean, power: number): string {
  if (flung) return `+${formatCapers(earned)} FLING!`;
  return power >= 0.5 ? `+${formatCapers(earned)} BIG SQUISH!` : `+${formatCapers(earned)}`;
}

export function applySquish(
  state: ClickerState,
  flung: boolean,
  power = 0,
): { state: ClickerState; earned: number; unlockedAchievements: AchievementDef[] } {
  const nextCombo = Math.min(40, state.combo + 1);
  const working: ClickerState = {
    ...state,
    totalClicks: state.totalClicks + 1,
    totalFlings: state.totalFlings + (flung ? 1 : 0),
    combo: nextCombo,
    comboTimerSec: 2.2,
  };
  const baseEarned = computePerClick(working);
  const earned = Math.round(baseEarned * squishStrengthMultiplier(working, flung, power));
  working.capers += earned;
  working.lifetimeCapers += earned;
  const unlocked = checkAchievements(working);
  return { state: working, earned, unlockedAchievements: unlocked };
}

export function buyGenerator(state: ClickerState, generatorId: string, mode: 1 | 10 | "max"): ClickerState {
  const def = GENERATORS.find((g) => g.id === generatorId);
  if (!def) return state;
  const ownedCount = state.owned[def.id] ?? 0;
  let qty = 0;
  let cost = 0;
  if (mode === "max") {
    const m = maxAffordable(def, ownedCount, state.capers);
    qty = m.count;
    cost = m.cost;
  } else {
    qty = mode;
    cost = bulkPurchaseCost(def, ownedCount, qty);
  }
  if (qty <= 0 || state.capers < cost) return state;
  const next: ClickerState = {
    ...state,
    capers: state.capers - cost,
    owned: { ...state.owned, [def.id]: ownedCount + qty },
  };
  checkAchievements(next);
  return next;
}

export function buyUpgrade(state: ClickerState, upgradeId: string): ClickerState {
  if (state.upgrades.includes(upgradeId)) return state;
  const up = UPGRADES.find((u) => u.id === upgradeId);
  if (!up || !up.unlock(state) || state.capers < up.cost) return state;
  const next: ClickerState = {
    ...state,
    capers: state.capers - up.cost,
    upgrades: [...state.upgrades, up.id],
  };
  checkAchievements(next);
  return next;
}

export function claimGoldenCaper(
  state: ClickerState,
): { state: ClickerState; banner: string; unlockedAchievements: AchievementDef[] } | null {
  if (!state.golden) return null;
  const golden = state.golden;
  const working: ClickerState = {
    ...state,
    golden: null,
    goldenCaught: state.goldenCaught + 1,
    nextGoldenSec: 48 + ((state.nextGoldenId * 17) % 28),
  };
  let banner = "";
  if (golden.kind === "frenzy") {
    working.frenzySec = Math.max(working.frenzySec, 15);
    banner = "Brine Frenzy! 7× production & clicks for 15s!";
  } else {
    const cps = computeCps(working);
    const bonus = Math.max(25, Math.round(working.capers * 0.15 + cps * 60));
    working.capers += bonus;
    working.lifetimeCapers += bonus;
    banner = `Lucky Harvest! +${formatCapers(bonus)} capers!`;
  }
  const unlocked = checkAchievements(working);
  return { state: working, banner, unlockedAchievements: unlocked };
}

export function tickClicker(
  state: ClickerState,
  rawDtSec: number,
): {
  state: ClickerState;
  unlockedAchievements: AchievementDef[];
} {
  const dt = Number.isFinite(rawDtSec) ? Math.max(0, Math.min(rawDtSec, 3_600)) : 0;
  if (dt <= 0) return { state, unlockedAchievements: [] };

  const cps = computeCps(state);
  const gained = cps * dt;

  let comboTimerSec = Math.max(0, state.comboTimerSec - dt);
  let combo = state.combo;
  if (comboTimerSec === 0) combo = 0;

  const frenzySec = Math.max(0, state.frenzySec - dt);

  let golden = state.golden ? { ...state.golden, remainingSec: state.golden.remainingSec - dt } : null;
  let nextGoldenSec = state.nextGoldenSec;
  let nextGoldenId = state.nextGoldenId;
  if (golden && golden.remainingSec <= 0) {
    golden = null;
    nextGoldenSec = 45 + ((nextGoldenId * 19) % 25);
  } else if (!golden && state.lifetimeCapers >= 25) {
    nextGoldenSec = Math.max(0, nextGoldenSec - dt);
    if (nextGoldenSec === 0) {
      const id = nextGoldenId++;
      golden = {
        id,
        x: 0.16 + ((id * 37) % 68) / 100,
        y: 0.16 + ((id * 53) % 62) / 100,
        kind: id % 2 === 1 ? "frenzy" : "lucky",
        remainingSec: 12,
      };
    }
  }

  if (
    gained === 0 &&
    combo === state.combo &&
    comboTimerSec === state.comboTimerSec &&
    frenzySec === state.frenzySec &&
    golden === state.golden &&
    nextGoldenSec === state.nextGoldenSec &&
    nextGoldenId === state.nextGoldenId
  ) {
    return { state, unlockedAchievements: [] };
  }

  const next: ClickerState = {
    ...state,
    capers: state.capers + gained,
    lifetimeCapers: state.lifetimeCapers + gained,
    combo,
    comboTimerSec,
    frenzySec,
    golden,
    nextGoldenSec,
    nextGoldenId,
  };
  const unlocked = checkAchievements(next);
  return { state: next, unlockedAchievements: unlocked };
}

function checkAchievements(state: ClickerState): AchievementDef[] {
  const newlyUnlocked: AchievementDef[] = [];
  for (const ach of ACHIEVEMENTS) {
    if (!state.achievements.includes(ach.id) && ach.check(state)) {
      state.achievements = [...state.achievements, ach.id];
      newlyUnlocked.push(ach);
    }
  }
  return newlyUnlocked;
}

export function visibleUpgrades(state: ClickerState): UpgradeDef[] {
  return UPGRADES.filter((up) => !state.upgrades.includes(up.id) && up.unlock(state));
}

/** `Combo 1.5×` while a combo multiplies squishes, otherwise null. */
export function comboLabel(combo: number): string | null {
  const mult = comboMultiplier(combo);
  return mult > 1 ? `Combo ${mult}×` : null;
}

export function welcomeBackBanner(earned: number): string {
  return `Welcome back! Your Brine Works pickled ${formatCapers(earned)} capers while you were away.`;
}

export function formatCapers(value: number): string {
  if (!Number.isFinite(value) || value < 0) return "0";
  if (value < 1_000) return Math.floor(value).toLocaleString("en-US");
  const units = [
    { limit: 1e12, suffix: "T" },
    { limit: 1e9, suffix: "B" },
    { limit: 1e6, suffix: "M" },
    { limit: 1e3, suffix: "K" },
  ];
  for (const u of units) {
    if (value >= u.limit) {
      const scaled = value / u.limit;
      return `${scaled >= 100 ? scaled.toFixed(1) : scaled.toFixed(2)}${u.suffix}`;
    }
  }
  return Math.floor(value).toLocaleString("en-US");
}

export function formatRate(value: number): string {
  if (!Number.isFinite(value) || value <= 0) return "0";
  if (value < 10) return value.toFixed(1);
  return formatCapers(value);
}

export function serializeClickerState(state: ClickerState, nowMs = Date.now()): string {
  return JSON.stringify({
    v: 1,
    capers: state.capers,
    lifetimeCapers: state.lifetimeCapers,
    totalClicks: state.totalClicks,
    totalFlings: state.totalFlings,
    goldenCaught: state.goldenCaught,
    owned: state.owned,
    upgrades: state.upgrades,
    achievements: state.achievements,
    savedAt: nowMs,
  });
}

export function deserializeClickerState(raw: string | null): ClickerState {
  if (!raw) return createClickerState();
  try {
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    const base = createClickerState();
    const num = (k: string) =>
      typeof parsed[k] === "number" && Number.isFinite(parsed[k]) && parsed[k] >= 0 ? (parsed[k] as number) : 0;
    base.capers = num("capers");
    base.lifetimeCapers = Math.max(base.capers, num("lifetimeCapers"));
    base.totalClicks = Math.floor(num("totalClicks"));
    base.totalFlings = Math.floor(num("totalFlings"));
    base.goldenCaught = Math.floor(num("goldenCaught"));
    if (parsed.owned && typeof parsed.owned === "object") {
      for (const def of GENERATORS) {
        const val = (parsed.owned as Record<string, unknown>)[def.id];
        if (typeof val === "number" && Number.isFinite(val) && val > 0) {
          base.owned[def.id] = Math.floor(val);
        }
      }
    }
    if (Array.isArray(parsed.upgrades)) {
      const valid = new Set(UPGRADES.map((u) => u.id));
      base.upgrades = parsed.upgrades.filter((id): id is string => typeof id === "string" && valid.has(id));
    }
    if (Array.isArray(parsed.achievements)) {
      const valid = new Set(ACHIEVEMENTS.map((a) => a.id));
      base.achievements = parsed.achievements.filter((id): id is string => typeof id === "string" && valid.has(id));
    }
    checkAchievements(base);
    return base;
  } catch {
    return createClickerState();
  }
}

/**
 * Restores a save and pays what the Brine Works made while the game was
 * closed: half their production for up to 8 hours, nothing under a minute.
 */
export function loadClickerSave(
  raw: string | null,
  nowMs = Date.now(),
): { state: ClickerState; offlineEarned: number; unlockedAchievements: AchievementDef[] } {
  const state = deserializeClickerState(raw);
  let savedAt: unknown;
  try {
    savedAt = raw ? (JSON.parse(raw) as Record<string, unknown>).savedAt : undefined;
  } catch {
    savedAt = undefined;
  }
  const awaySec = typeof savedAt === "number" && Number.isFinite(savedAt) ? (nowMs - savedAt) / 1000 : 0;
  if (awaySec < OFFLINE_MIN_SEC) return { state, offlineEarned: 0, unlockedAchievements: [] };
  const earned = computeCps(state) * Math.min(awaySec, OFFLINE_CAP_SEC) * OFFLINE_RATE;
  state.capers += earned;
  state.lifetimeCapers += earned;
  return { state, offlineEarned: earned, unlockedAchievements: checkAchievements(state) };
}
