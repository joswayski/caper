import { memo, useCallback, useEffect, useRef, useState, type CSSProperties } from "react";
import { Link } from "@tanstack/react-router";
import { Sparkles, Volume2, VolumeX } from "lucide-react";
import AccountNav from "../account/AccountNav";
import { getAccount, type Account } from "../account/client";
import SquishyCaper, { type SquishyInteractionEvent } from "../components/SquishyCaper";
import { playSquishySound } from "../components/squishy-sounds";
import Wordmark from "../components/Wordmark";
import {
  ACHIEVEMENTS,
  applySquish,
  BANNER_MS,
  bulkPurchaseCost,
  buyGenerator,
  buyUpgrade,
  claimGoldenCaper,
  CLICKER_STORAGE_KEY,
  CLICKER_UNLOCKED_KEY,
  comboLabel,
  computeCps,
  computePerClick,
  createClickerState,
  clickerTip,
  formatCapers,
  formatRate,
  generatorCpsEach,
  GENERATORS,
  loadClickerSave,
  maxAffordable,
  serializeClickerState,
  squishPopText,
  tickClicker,
  visibleUpgrades,
  welcomeBackBanner,
  type AchievementDef,
  type ClickerState,
} from "./caper-clicker-engine";
import "./caper-clicker.css";

// The arena re-renders ten times a second; the mascot animates itself, so it only re-renders when its props change.
const ArenaCaper = memo(SquishyCaper);

const badgeBanner = (unlocked: AchievementDef[]) => `Badge unlocked: ${unlocked[0]!.name}!`;

interface FloatingPop {
  id: number;
  text: string;
  xPct: number;
  yPct: number;
  flung: boolean;
  /** Squish strength 0..1; stronger squishes pop bigger. */
  power: number;
}

export default function CaperClickerPage() {
  const [account, setAccount] = useState<Account | null>();
  const [game, setGame] = useState<ClickerState>(() => createClickerState());
  const [hydrated, setHydrated] = useState(false);
  const [buyMode, setBuyMode] = useState<1 | 10 | "max">(1);
  const [muted, setMuted] = useState(false);
  const [banner, setBanner] = useState<string | null>(null);
  const [confirmReset, setConfirmReset] = useState(false);
  const [floaters, setFloaters] = useState<FloatingPop[]>([]);

  const floaterIdRef = useRef(1);
  const bannerTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const showBanner = useCallback((message: string) => {
    setBanner(message);
    if (bannerTimerRef.current !== null) clearTimeout(bannerTimerRef.current);
    bannerTimerRef.current = setTimeout(() => setBanner(null), BANNER_MS);
  }, []);

  // Every change goes through the ref first, so a squish, a purchase and the tick never act on a stale state.
  const gameRef = useRef(game);
  const commit = useCallback((next: ClickerState) => {
    gameRef.current = next;
    setGame(next);
  }, []);

  useEffect(() => {
    let active = true;
    getAccount().then(
      (result) => active && setAccount(result),
      () => active && setAccount(null),
    );
    return () => {
      active = false;
    };
  }, []);

  // Load saved game on client mount and mark Caper Clicker as discovered in Settings.
  useEffect(() => {
    try {
      const saved = window.localStorage.getItem(CLICKER_STORAGE_KEY);
      if (saved) {
        const loaded = loadClickerSave(saved);
        commit(loaded.state);
        if (loaded.offlineEarned >= 1) showBanner(welcomeBackBanner(loaded.offlineEarned));
        else if (loaded.unlockedAchievements.length > 0) showBanner(badgeBanner(loaded.unlockedAchievements));
      }
      window.localStorage.setItem(CLICKER_UNLOCKED_KEY, "1");
    } catch {
      // Ignore storage access errors in private contexts.
    }
    setHydrated(true);
  }, [commit, showBanner]);

  // Passive production + combo/frenzy/golden tick (10fps UI cadence keeps renders light).
  // Paused while the tab is hidden; elapsed time catches up on return.
  useEffect(() => {
    if (!hydrated) return;
    let last = performance.now();
    let interval: number | undefined;
    const step = () => {
      const now = performance.now();
      const dt = (now - last) / 1000;
      last = now;
      const res = tickClicker(gameRef.current, dt);
      if (res.state !== gameRef.current) commit(res.state);
      if (res.unlockedAchievements.length > 0) showBanner(badgeBanner(res.unlockedAchievements));
    };
    const start = () => {
      if (interval !== undefined) return;
      interval = window.setInterval(step, 100);
    };
    const stop = () => {
      if (interval === undefined) return;
      window.clearInterval(interval);
      interval = undefined;
    };
    const onVisibility = () => {
      if (document.hidden) {
        stop();
      } else {
        step();
        start();
      }
    };
    if (!document.hidden) start();
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      stop();
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [hydrated, commit, showBanner]);

  // Persist locally every 2s while visible and changed, plus on hide/pagehide/unmount.
  useEffect(() => {
    if (!hydrated) return;
    let lastSaved: ClickerState | null = null;
    const save = () => {
      const current = gameRef.current;
      if (current === lastSaved) return;
      try {
        window.localStorage.setItem(CLICKER_STORAGE_KEY, serializeClickerState(current));
        lastSaved = current;
      } catch {
        // Ignore quota errors.
      }
    };
    let interval: number | undefined;
    const start = () => {
      if (interval !== undefined) return;
      interval = window.setInterval(save, 2_000);
    };
    const stop = () => {
      if (interval === undefined) return;
      window.clearInterval(interval);
      interval = undefined;
    };
    const onVisibility = () => {
      if (document.hidden) {
        stop();
        save();
      } else {
        start();
      }
    };
    if (!document.hidden) start();
    document.addEventListener("visibilitychange", onVisibility);
    window.addEventListener("pagehide", save);
    return () => {
      stop();
      document.removeEventListener("visibilitychange", onVisibility);
      window.removeEventListener("pagehide", save);
      save();
    };
  }, [hydrated]);

  useEffect(
    () => () => {
      if (bannerTimerRef.current !== null) clearTimeout(bannerTimerRef.current);
    },
    [],
  );

  const handleSquishInteraction = useCallback(
    (event: SquishyInteractionEvent) => {
      if (event.type !== "release" && event.type !== "poke") return;
      const flung = Boolean(event.flung) || event.mood === "dizzy";
      const power = event.power ?? 0;
      const result = applySquish(gameRef.current, flung, power);
      commit(result.state);
      if (result.unlockedAchievements.length > 0) showBanner(badgeBanner(result.unlockedAchievements));

      const id = floaterIdRef.current++;
      const jitterX = 36 + ((id * 37) % 28);
      const jitterY = 26 + ((id * 29) % 24);
      const pop: FloatingPop = {
        id,
        text: squishPopText(result.earned, flung, power),
        xPct: jitterX,
        yPct: jitterY,
        flung,
        power,
      };
      setFloaters((prev) => [...prev.slice(-10), pop]);
      window.setTimeout(() => {
        setFloaters((prev) => prev.filter((item) => item.id !== id));
      }, 850);
    },
    [commit, showBanner],
  );

  const handleClaimGolden = () => {
    const claimed = claimGoldenCaper(gameRef.current);
    if (!claimed) return;
    playSquishySound("dizzy", claimed.state.totalClicks, muted);
    commit(claimed.state);
    showBanner(
      claimed.unlockedAchievements.length > 0
        ? `${claimed.banner} · Unlocked: ${claimed.unlockedAchievements[0]!.name}`
        : claimed.banner,
    );
  };

  const handleReset = () => {
    if (!confirmReset) {
      setConfirmReset(true);
      return;
    }
    const fresh = createClickerState();
    commit(fresh);
    setConfirmReset(false);
    showBanner("Jar rinsed clean. Fresh brine!");
    try {
      window.localStorage.setItem(CLICKER_STORAGE_KEY, serializeClickerState(fresh));
    } catch {
      // Ignore storage errors.
    }
  };

  const cps = computeCps(game);
  const perClick = computePerClick(game);
  const combo = comboLabel(game.combo);
  const availableUpgrades = visibleUpgrades(game);

  return (
    <main className="clicker-page">
      <div className="clicker-shell">
        <header className="clicker-header">
          <Wordmark />
          <div className="clicker-header-right">
            <Link className="clicker-nav-link" to="/stats">
              Stats
            </Link>
            <button
              type="button"
              className="clicker-nav-link"
              onClick={() => setMuted((prev) => !prev)}
              aria-pressed={muted}
              aria-label={muted ? "Unmute squish sounds" : "Mute squish sounds"}
            >
              {muted ? <VolumeX size={14} aria-hidden="true" /> : <Volume2 size={14} aria-hidden="true" />}
              {muted ? "Muted" : "Sound"}
            </button>
            {account !== undefined && <AccountNav account={account} />}
          </div>
        </header>

        <div className="clicker-layout">
          <section className="clicker-stage-card" aria-label="Caper Clicker arena">
            <div className="clicker-scoreboard">
              <span className="clicker-kicker">Caper Clicker</span>
              <h1 className="clicker-count">{formatCapers(game.capers)} capers</h1>
              <div className="clicker-rates">
                <span>
                  <strong>{formatRate(cps)}</strong> / sec
                </span>
                <span>
                  <strong>+{formatCapers(Math.round(perClick))}</strong> / squish
                </span>
              </div>
            </div>

            <div className="clicker-badges">
              {game.frenzySec > 0 && (
                <span className="clicker-pill is-frenzy">
                  <Sparkles size={13} aria-hidden="true" />
                  Brine Frenzy 7× · {Math.ceil(game.frenzySec)}s
                </span>
              )}
              {combo && <span className="clicker-pill is-combo">{combo}</span>}
            </div>

            {banner && (
              <div className="clicker-banner" role="status">
                {banner}
              </div>
            )}

            <div className="clicker-arena">
              <ArenaCaper
                size={224}
                showCaption={false}
                muted={muted}
                reportClient="web"
                onInteraction={handleSquishInteraction}
              />
              {floaters.map((pop) => (
                <span
                  key={pop.id}
                  className={`clicker-floater${pop.flung ? " is-fling" : ""}`}
                  style={
                    { left: `${pop.xPct}%`, top: `${pop.yPct}%`, "--pop-scale": 1 + pop.power * 0.5 } as CSSProperties
                  }
                  aria-hidden="true"
                >
                  {pop.text}
                </span>
              ))}
              {game.golden && (
                <button
                  type="button"
                  className="clicker-golden"
                  style={{ left: `${game.golden.x * 100}%`, top: `${game.golden.y * 100}%` }}
                  onClick={handleClaimGolden}
                >
                  <Sparkles size={14} aria-hidden="true" />
                  Golden Caper!
                </button>
              )}
            </div>

            <p className="clicker-tip">
              {clickerTip(game)} · Manual squishes count on <Link to="/stats">/stats</Link>.
            </p>

            <div className="clicker-footer-stats">
              <span>
                {game.totalClicks.toLocaleString("en-US")} squishes · {game.totalFlings.toLocaleString("en-US")} flings
                · {game.achievements.length}/{ACHIEVEMENTS.length} badges
              </span>
              <div className="clicker-footer-actions">
                {confirmReset && (
                  <button type="button" className="clicker-ghost-btn" onClick={() => setConfirmReset(false)}>
                    Cancel
                  </button>
                )}
                <button
                  type="button"
                  className={`clicker-ghost-btn${confirmReset ? " is-danger" : ""}`}
                  onClick={handleReset}
                >
                  {confirmReset ? "Confirm reset" : "Reset"}
                </button>
              </div>
            </div>
          </section>

          <section className="clicker-store-card" aria-label="Upgrades and generators">
            {availableUpgrades.length > 0 && (
              <div className="clicker-upgrades">
                <div className="clicker-section-head">
                  <h2 className="clicker-section-title">Upgrades</h2>
                </div>
                <div className="clicker-upgrade-list">
                  {availableUpgrades.map((up) => (
                    <button
                      key={up.id}
                      type="button"
                      className="clicker-upgrade-btn"
                      disabled={game.capers < up.cost}
                      onClick={() => {
                        const prev = gameRef.current;
                        const next = buyUpgrade(prev, up.id);
                        if (next !== prev) {
                          playSquishySound("blep", next.upgrades.length, muted);
                          commit(next);
                        }
                      }}
                    >
                      <span className="clicker-upgrade-name">{up.name}</span>
                      <span className="clicker-upgrade-desc">{up.description}</span>
                      <span className="clicker-upgrade-cost">{formatCapers(up.cost)} capers</span>
                    </button>
                  ))}
                </div>
              </div>
            )}

            <div className="clicker-generators">
              <div className="clicker-section-head">
                <h2 className="clicker-section-title">Brine Works</h2>
                <div className="clicker-bulk-toggle" role="group" aria-label="Buy quantity">
                  {([1, 10, "max"] as const).map((mode) => (
                    <button
                      key={String(mode)}
                      type="button"
                      className={buyMode === mode ? "is-active" : undefined}
                      onClick={() => setBuyMode(mode)}
                    >
                      {mode === "max" ? "Max" : `${mode}×`}
                    </button>
                  ))}
                </div>
              </div>

              {GENERATORS.map((def) => {
                const ownedCount = game.owned[def.id] ?? 0;
                const each = generatorCpsEach(game, def);
                const maxInfo = buyMode === "max" ? maxAffordable(def, ownedCount, game.capers) : null;
                const qty = maxInfo ? Math.max(1, maxInfo.count) : (buyMode as number);
                const cost = maxInfo && maxInfo.count > 0 ? maxInfo.cost : bulkPurchaseCost(def, ownedCount, qty);
                const canAfford = maxInfo ? maxInfo.count > 0 : game.capers >= cost;
                return (
                  <button
                    key={def.id}
                    type="button"
                    className="clicker-gen-row"
                    disabled={!canAfford}
                    onClick={() => {
                      const prev = gameRef.current;
                      const next = buyGenerator(prev, def.id, buyMode);
                      if (next !== prev) {
                        playSquishySound("boing", next.owned[def.id] ?? 0, muted);
                        commit(next);
                      }
                    }}
                  >
                    <div className="clicker-gen-main">
                      <div className="clicker-gen-top">
                        <span className="clicker-gen-name">{def.name}</span>
                        <span className="clicker-gen-rate">+{formatRate(each)}/s</span>
                      </div>
                      <span className="clicker-gen-tagline">{def.tagline}</span>
                    </div>
                    <div className="clicker-gen-right">
                      <span className="clicker-gen-owned">{ownedCount}</span>
                      <span className="clicker-gen-cost">
                        {buyMode === "max" && maxInfo && maxInfo.count > 1 ? `×${maxInfo.count} · ` : ""}
                        {formatCapers(cost)}
                      </span>
                    </div>
                  </button>
                );
              })}
            </div>
          </section>
        </div>

        <section className="clicker-achievements" aria-label="Achievements">
          <div className="clicker-section-head">
            <h2 className="clicker-section-title">
              Badges ({game.achievements.length}/{ACHIEVEMENTS.length})
            </h2>
          </div>
          <div className="clicker-ach-grid">
            {ACHIEVEMENTS.map((ach) => {
              const unlocked = game.achievements.includes(ach.id);
              return (
                <div key={ach.id} className={`clicker-ach-item${unlocked ? "" : " is-locked"}`}>
                  <span className="clicker-ach-name">{unlocked ? ach.name : "???"}</span>
                  <span className="clicker-ach-desc">{ach.description}</span>
                </div>
              );
            })}
          </div>
        </section>
      </div>
    </main>
  );
}
