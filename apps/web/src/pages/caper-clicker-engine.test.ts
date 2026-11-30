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
  bulkPurchaseCost,
  clickerTip,
  comboLabel,
  loadClickerSave,
  maxAffordable,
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

test("bulk and Max buys price every unit at its own cost", () => {
  const dropper = GENERATORS[0]!;
  // ceil(15 × 1.15^i) for i < 10.
  expect(bulkPurchaseCost(dropper, 0, 10)).toBe(308);
  expect(maxAffordable(dropper, 0, 52)).toEqual({ count: 2, cost: 33 });
  let state = createClickerState();
  state.capers = 307;
  expect(buyGenerator(state, "dropper", 10)).toBe(state);
  state = buyGenerator(state, "dropper", "max");
  expect(state.owned.dropper).toBe(9);
  expect(state.capers).toBe(52);
});

test("reopening pays half production while away, capped at 8 hours, nothing under a minute", () => {
  const state = createClickerState();
  state.owned.dropper = 1;
  const saved = serializeClickerState(state, 1_000_000);
  expect(loadClickerSave(saved, 1_000_000 + 7_200_000).offlineEarned).toBeCloseTo(720, 6);
  const tenHours = loadClickerSave(saved, 1_000_000 + 36_000_000);
  expect(tenHours.offlineEarned).toBeCloseTo(2_880, 6);
  expect(tenHours.state.capers).toBeCloseTo(2_880, 6);
  expect(tenHours.unlockedAchievements.map((a) => a.id)).toContain("thousand-capers");
  expect(loadClickerSave(saved, 1_000_000 + 30_000).offlineEarned).toBe(0);
  expect(loadClickerSave(saved, 0).offlineEarned).toBe(0);
  expect(loadClickerSave(JSON.stringify({ capers: 5, owned: { dropper: 1 } }), 1e12).offlineEarned).toBe(0);
});

test("combo labels drop the trailing .0", () => {
  expect(comboLabel(0)).toBeNull();
  expect(comboLabel(5)).toBe("Combo 1.5×");
  expect(comboLabel(15)).toBe("Combo 2×");
  expect(comboLabel(30)).toBe("Combo 3×");
});

test("longer and harder squishes pay more", () => {
  const earn = (flung: boolean, power: number) => applySquish(createClickerState(), flung, power).earned;
  expect([earn(false, 0), earn(false, 0.5), earn(false, 1)]).toEqual([1, 3, 4]);
  expect([earn(true, 0.5), earn(true, 1)]).toEqual([8, 10]);
  expect(earn(false, 7)).toBe(4);
  expect(earn(false, Number.NaN)).toBe(1);
  const state = createClickerState();
  expect(clickerTip(state)).toBe("Squish to harvest capers · Hold or stretch for up to 4× · Fling for up to 10×");
  state.upgrades = ["dizzy-slingshot"];
  expect(clickerTip(state)).toMatch(/up to 20×$/);
});
