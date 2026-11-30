import { useCallback, useEffect, useRef, useState } from "react";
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
  bulkPurchaseCost,
  buyGenerator,
  buyUpgrade,
  claimGoldenCaper,
  CLICKER_STORAGE_KEY,
  CLICKER_UNLOCKED_KEY,
  comboMultiplier,
  computeCps,
  computePerClick,
  createClickerState,
  deserializeClickerState,
  formatCapers,
  formatRate,
  generatorCpsEach,
  GENERATORS,
  maxAffordable,
  serializeClickerState,
  tickClicker,
  visibleUpgrades,
  type ClickerState,
} from "./caper-clicker-engine";
import "./caper-clicker.css";

interface FloatingPop {
  id: number;
  text: string;
  xPct: number;
  yPct: number;
  flung: boolean;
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
    bannerTimerRef.current = setTimeout(() => setBanner(null), 4_000);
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
      if (saved) setGame(deserializeClickerState(saved));
      window.localStorage.setItem(CLICKER_UNLOCKED_KEY, "1");
    } catch {
      // Ignore storage access errors in private contexts.
    }
    setHydrated(true);
  }, []);

  // Passive production + combo/frenzy/golden tick (10fps UI cadence keeps renders light).
  useEffect(() => {
    if (!hydrated) return;
    let last = performance.now();
    const interval = window.setInterval(() => {
      const now = performance.now();
      const dt = (now - last) / 1000;
      last = now;
      setGame((prev) => {
        const res = tickClicker(prev, dt);
        if (res.unlockedAchievements.length > 0) {
          showBanner(`Achievement unlocked: ${res.unlockedAchievements[0]!.name}!`);
        }
        return res.state;
      });
    }, 100);
    return () => window.clearInterval(interval);
  }, [hydrated, showBanner]);

  // Persist locally every 2s and on unmount.
  const gameRef = useRef(game);
  gameRef.current = game;
  useEffect(() => {
    if (!hydrated) return;
    const save = () => {
      try {
        window.localStorage.setItem(CLICKER_STORAGE_KEY, serializeClickerState(gameRef.current));
      } catch {
        // Ignore quota errors.
      }
    };
    const interval = window.setInterval(save, 2_000);
    window.addEventListener("pagehide", save);
    return () => {
      window.clearInterval(interval);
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
      const result = applySquish(gameRef.current, flung);
      gameRef.current = result.state;
      setGame(result.state);
      if (result.unlockedAchievements.length > 0) {
        showBanner(`Achievement unlocked: ${result.unlockedAchievements[0]!.name}!`);
      }

      const id = floaterIdRef.current++;
      const jitterX = 36 + ((id * 37) % 28);
      const jitterY = 26 + ((id * 29) % 24);
      const pop: FloatingPop = {
        id,
        text: flung ? `+${formatCapers(result.earned)} FLING!` : `+${formatCapers(result.earned)}`,
        xPct: jitterX,
        yPct: jitterY,
        flung,
      };
      setFloaters((prev) => [...prev.slice(-10), pop]);
      window.setTimeout(() => {
        setFloaters((prev) => prev.filter((item) => item.id !== id));
      }, 850);
    },
    [showBanner],
  );

  const handleClaimGolden = () => {
    const claimed = claimGoldenCaper(game);
    if (!claimed) return;
    playSquishySound("dizzy", claimed.state.totalClicks, muted);
    setGame(claimed.state);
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
    setGame(fresh);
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
  const comboMult = comboMultiplier(game.combo);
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
              {comboMult > 1 && <span className="clicker-pill is-combo">Combo {comboMult}×</span>}
            </div>

            {banner && (
              <div className="clicker-banner" role="status">
                {banner}
              </div>
            )}

            <div className="clicker-arena">
              <SquishyCaper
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
                  style={{ left: `${pop.xPct}%`, top: `${pop.yPct}%` }}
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
              Squish to harvest capers · Stretch &amp; fling for a 5× dizzy bonus · Manual squishes count on{" "}
              <Link to="/stats">/stats</Link>.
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
                        const next = buyUpgrade(game, up.id);
                        if (next !== game) {
                          playSquishySound("blep", next.upgrades.length, muted);
                          setGame(next);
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
                      const next = buyGenerator(game, def.id, buyMode);
                      if (next !== game) {
                        playSquishySound("boing", next.owned[def.id] ?? 0, muted);
                        setGame(next);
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
