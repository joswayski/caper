import { expect, test } from "vitest";
import {
  applySquish,
  buyGenerator,
  buyUpgrade,
  claimGoldenCaper,
  computeCps,
  computePerClick,
  createClickerState,
  deserializeClickerState,
  formatCapers,
  GENERATORS,
  serializeClickerState,
  tickClicker,
  visibleUpgrades,
} from "./caper-clicker-engine";

test("squishing earns capers, builds combo, unlocks First Squish, and flings pay 5x", () => {
  let state = createClickerState();
  const first = applySquish(state, false);
  state = first.state;
  expect(first.earned).toBe(1);
  expect(state.capers).toBe(1);
  expect(first.unlockedAchievements.map((a) => a.id)).toContain("first-squish");

  const fling = applySquish(state, true);
  state = fling.state;
  expect(fling.earned).toBe(5);
  expect(state.totalFlings).toBe(1);
  expect(fling.unlockedAchievements.map((a) => a.id)).toContain("dizzy-spinner");
});

test("buying generators produces passive capers per second and upgrades multiply output", () => {
  let state = createClickerState();
  state.capers = 500;
  state.lifetimeCapers = 500;
  state.totalClicks = 15;

  state = buyGenerator(state, "dropper", 1);
  expect(state.owned.dropper).toBe(1);
  expect(computeCps(state)).toBeCloseTo(0.2, 5);

  expect(visibleUpgrades(state).map((u) => u.id)).toContain("extra-briny");
  state = buyUpgrade(state, "extra-briny");
  expect(computeCps(state)).toBeCloseTo(0.4, 5);

  const before = state.capers;
  state = tickClicker(state, 10).state;
  expect(state.capers - before).toBeCloseTo(4, 5);

  const beforeClick = computePerClick(state);
  state = buyUpgrade(state, "plump-fingers");
  expect(computePerClick(state)).toBe(beforeClick * 2);
});

test("Golden Caper spawns after progress and grants frenzy or lucky harvest", () => {
  let state = createClickerState();
  state.capers = 200;
  state.lifetimeCapers = 200;
  state.nextGoldenSec = 1;

  state = tickClicker(state, 2).state;
  expect(state.golden).not.toBeNull();
  const claimed = claimGoldenCaper(state);
  expect(claimed).not.toBeNull();
  expect(claimed!.state.golden).toBeNull();
  expect(claimed!.state.goldenCaught).toBe(1);
  expect(claimed!.state.frenzySec).toBe(15);
  expect(claimed!.unlockedAchievements.map((a) => a.id)).toContain("golden-catch");
});

test("save/load serialization round-trips safely and tolerates malformed data", () => {
  let state = createClickerState();
  state.capers = 4_200;
  state.lifetimeCapers = 9_900;
  state.totalClicks = 42;
  state = buyGenerator(state, GENERATORS[1]!.id, 10);

  const restored = deserializeClickerState(serializeClickerState(state));
  expect(restored.capers).toBe(state.capers);
  expect(restored.owned.jar).toBe(10);
  expect(restored.achievements).toContain("jar-collector");
  expect(deserializeClickerState("{broken").capers).toBe(0);
  expect(formatCapers(1_250_000)).toBe("1.25M");
});
