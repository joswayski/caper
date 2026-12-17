import { useEffect, useState, type CSSProperties, type ReactNode } from "react";
import { Link } from "@tanstack/react-router";
import AccountNav from "../account/AccountNav";
import { getAccount, type Account } from "../account/client";
import { emojiAsset, emojiCode } from "../chat/emoji";
import SquishyCaper from "../components/SquishyCaper";
import Wordmark from "../components/Wordmark";
import "./stats.css";

export type Stats = {
  accounts: number;
  spaces: number;
  channels: number;
  messages: number;
  reactions: number;
  voiceMessages: number;
  attachments: number;
  voiceMinutes: number;
  voiceCalls: number;
  /** The calls' lengths added up; absent from older APIs. */
  voiceCallMinutes?: number;
  /** The longest single call in whole minutes; absent from older APIs. */
  longestVoiceCallMinutes?: number;
  /** Screen shares in calls, their minutes added up, everyone's minutes watching and the longest share; absent from older APIs. */
  screenShares?: number;
  screenShareMinutes?: number;
  screenWatchMinutes?: number;
  longestScreenShareMinutes?: number;
  /** Caper squishes across all clients; absent from older APIs. The API also sends flings and moods, which the page doesn't show. */
  caperSquishes?: number;
  caperFlings?: number;
  caperMoods?: { mood: string; count: number }[];
  /** Countries with the most Caper squishes, most first (two-letter codes); absent from older APIs. */
  caperCountries?: { country: string; squishes: number }[];
  /** Reactions with a space's custom emoji (part of `reactions`), and the custom emoji spaces have; absent from older APIs. */
  customEmojis?: number;
  /** The most used standard emoji, most first; at most five. */
  topReactions: { emoji: string; count: number }[];
  updatedAt: string;
};

export type AccountSquishes = {
  squishes: number;
  flings: number;
};

const regionNames = new Intl.DisplayNames(["en"], { type: "region" });

/** A two-letter country code as its flag emoji (regional indicator pair). */
export function countryFlag(code: string): string {
  return String.fromCodePoint(...Array.from(code.toUpperCase(), (letter) => 0x1f1e6 + letter.charCodeAt(0) - 65));
}

export function countryName(code: string): string {
  try {
    return regionNames.of(code.toUpperCase()) ?? code;
  } catch {
    return code;
  }
}

/** Nothing to count yet (new kinds of activity start at 0): leave the line out. */
const shown = (value: number | undefined) => value === undefined || value > 0;

const relativeTimeFormatter = new Intl.RelativeTimeFormat("en", { numeric: "always" });

export function plural(value: number, singular: string, many = `${singular}s`) {
  return value === 1 ? singular : many;
}

export function formatUpdatedAt(updatedAt: string, now: number): string | null {
  const timestamp = Date.parse(updatedAt);
  if (Number.isNaN(timestamp)) return null;
  const seconds = Math.max(0, Math.round((now - timestamp) / 1_000));
  if (seconds < 60) return "just now";
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return relativeTimeFormatter.format(-minutes, "minute");
  const hours = Math.round(minutes / 60);
  if (hours < 24) return relativeTimeFormatter.format(-hours, "hour");
  const days = Math.round(hours / 24);
  return relativeTimeFormatter.format(-days, "day");
}

export default function StatsPage({ initial }: Readonly<{ initial: Stats | null }>) {
  const [stats, setStats] = useState(initial);
  const [failed, setFailed] = useState(false);
  // Filled in after hydration so the publicly cached HTML stays identical across visitors.
  const [now, setNow] = useState<number | null>(null);
  // Asked from the browser, never during the render: the page is cached publicly.
  const [account, setAccount] = useState<Account | null>();
  const [mySquishes, setMySquishes] = useState<AccountSquishes | null>(null);
  // Squishes on this page's Caper, counted the moment they happen (it reports them like every Caper).
  const [pageSquishes, setPageSquishes] = useState(0);
  // Where those squishes count (Cloudflare's country for this visitor), so its row climbs too.
  const [myCountry, setMyCountry] = useState<string | null>(null);
  useEffect(() => {
    let interval: number | undefined;
    const sync = () => {
      if (document.hidden) {
        if (interval !== undefined) {
          window.clearInterval(interval);
          interval = undefined;
        }
      } else {
        setNow(Date.now());
        if (interval === undefined) interval = window.setInterval(() => setNow(Date.now()), 60_000);
      }
    };
    sync();
    document.addEventListener("visibilitychange", sync);
    return () => {
      if (interval !== undefined) window.clearInterval(interval);
      document.removeEventListener("visibilitychange", sync);
    };
  }, []);
  useEffect(() => {
    let current = true;
    getAccount().then(
      (result) => current && setAccount(result),
      () => current && setAccount(null),
    );
    return () => {
      current = false;
    };
  }, []);
  useEffect(() => {
    if (!account) {
      setMySquishes(null);
      return;
    }
    const controller = new AbortController();
    fetch("/api/account/squishes", { credentials: "include", signal: controller.signal })
      .then((response) => (response.ok ? (response.json() as Promise<AccountSquishes>) : null))
      .then((result) => {
        if (result && !controller.signal.aborted) setMySquishes(result);
      })
      .catch(() => {});
    return () => controller.abort();
  }, [account]);
  useEffect(() => {
    const controller = new AbortController();
    fetch("/api/squishes", { signal: controller.signal })
      .then((response) => (response.ok ? (response.json() as Promise<{ country?: string | null }>) : null))
      .then((result) => {
        if (result?.country && !controller.signal.aborted) setMyCountry(result.country);
      })
      .catch(() => {});
    return () => controller.abort();
  }, []);
  useEffect(() => {
    // The server render had nowhere trusted to ask; the browser asks the same-origin API.
    if (initial) return;
    const controller = new AbortController();
    fetch("/api/stats", { signal: controller.signal })
      .then((response) =>
        response.ok ? (response.json() as Promise<Stats>) : Promise.reject(new Error("stats unavailable")),
      )
      .then(setStats)
      .catch(() => {
        if (!controller.signal.aborted) setFailed(true);
      });
    return () => controller.abort();
  }, [initial]);

  const countries = withPageSquishes(stats?.caperCountries, myCountry, pageSquishes);
  const updatedLabel = stats && now !== null ? formatUpdatedAt(stats.updatedAt, now) : null;
  const mine =
    account && (mySquishes || pageSquishes > 0)
      ? { squishes: (mySquishes?.squishes ?? 0) + pageSquishes, flings: mySquishes?.flings ?? 0 }
      : mySquishes;
  const totalSquishes =
    stats === null
      ? undefined
      : stats.caperSquishes !== undefined || (mine?.squishes ?? 0) > 0 || pageSquishes > 0
        ? Math.max((stats.caperSquishes ?? 0) + pageSquishes, mine?.squishes ?? 0)
        : undefined;

  return (
    <main className="grid min-h-dvh justify-items-center px-6 pt-[clamp(48px,10vh,96px)] pb-16 max-[480px]:px-5 max-[480px]:pt-8">
      <article className="w-full max-w-[880px] text-content-muted">
        <header className="flex min-h-11 items-center justify-between gap-4">
          <Wordmark />
          {account !== undefined && <AccountNav account={account} />}
        </header>
        <div className="stats-heading mt-14 max-[480px]:mt-[42px]">
          <div className="min-w-0">
            <h1 className="mb-2 text-[clamp(2.2rem,7vw,3.1rem)] leading-[1.08] font-bold tracking-[-.025em] text-content">
              By the numbers
            </h1>
            <p role={failed ? "alert" : undefined}>
              {failed ? (
                "Stats are unavailable right now. Try again in a few minutes."
              ) : updatedLabel && stats ? (
                <>
                  Updated <time dateTime={stats.updatedAt}>{updatedLabel}</time>
                </>
              ) : (
                "Updated every 10 minutes"
              )}
            </p>
          </div>
          <div className="stats-cta-slot">{account !== undefined && <JoinLink account={account} />}</div>
        </div>

        <dl className="stats-grid mt-10">
          <Stat name="Accounts" value={stats?.accounts} />
          <Stat name="Spaces" value={stats?.spaces}>
            {stats && (
              <Parts
                parts={[[stats.customEmojis ?? 0, plural(stats.customEmojis ?? 0, "custom emoji", "custom emoji")]]}
              />
            )}
          </Stat>
          <Stat name="Channels" value={stats?.channels} />
          <Stat name="Messages" value={stats?.messages}>
            {stats && (
              <Parts
                parts={[
                  [stats.reactions, plural(stats.reactions, "reaction")],
                  [stats.voiceMessages, plural(stats.voiceMessages, "voice message")],
                  [stats.attachments, plural(stats.attachments, "attachment")],
                ]}
              />
            )}
          </Stat>
          {stats && stats.topReactions.length > 0 && (
            <div className="stats-top min-w-0 border-t border-border pt-3">
              <dt className="text-sm">Top reactions</dt>
              <dd>
                <ol className="stats-emoji mt-1">
                  {stats.topReactions.map(({ emoji, count }) => (
                    <li key={emoji}>
                      <img src={emojiAsset(emojiCode(emoji))} alt={emoji} />
                      <span className="stats-emoji-count">
                        <span className="text-content tabular-nums">{count.toLocaleString("en-US")}</span>
                        <span className="sr-only"> {plural(count, "time")}</span>
                      </span>
                    </li>
                  ))}
                </ol>
              </dd>
            </div>
          )}
          {/* Voice history starts in November 2026. Minutes in voice sum every
              participant's stay; a call is one stretch of voice from first join
              until everyone left. */}
          {stats && (
            <Stat name="Minutes in voice" value={stats.voiceMinutes}>
              <Parts parts={voiceParts(stats)} />
            </Stat>
          )}
          {stats?.screenShareMinutes !== undefined && (
            <Stat name="Minutes of screen sharing" value={stats.screenShareMinutes}>
              <Parts parts={screenParts(stats)} />
            </Stat>
          )}
          {(!stats || totalSquishes !== undefined) && (
            <Stat
              name="Caper squishes"
              className="stats-squishes"
              value={totalSquishes}
              aside={
                <SquishyCaper
                  size={88}
                  showCaption={false}
                  reportClient="web"
                  className="stats-squishy"
                  onInteraction={({ type }) => {
                    if (type === "release" || type === "poke") setPageSquishes((count) => count + 1);
                  }}
                />
              }
            >
              {stats && <Parts parts={squishParts(mine)} />}
            </Stat>
          )}
          {countries && countries.length > 0 && (
            <div className="stats-countries min-w-0 border-t border-border pt-3">
              <dt className="text-sm">Squishes by country</dt>
              <dd>
                <ol className="stats-country-list mt-2">
                  {countries.map(({ country, squishes }, index) => (
                    <li key={country}>
                      <span className="stats-country-rank tabular-nums">{index + 1}</span>
                      <img src={emojiAsset(emojiCode(countryFlag(country)))} alt="" />
                      <span className="stats-country-name text-content">{countryName(country)}</span>
                      <span className="text-content tabular-nums">
                        {squishes.toLocaleString("en-US")}
                        <span className="sr-only"> {plural(squishes, "squish", "squishes")}</span>
                      </span>
                    </li>
                  ))}
                </ol>
              </dd>
            </div>
          )}
        </dl>
      </article>
    </main>
  );
}

function Stat({
  name,
  value,
  aside,
  className,
  children,
}: Readonly<{
  name: string;
  value: number | undefined;
  aside?: ReactNode;
  className?: string;
  children?: ReactNode;
}>) {
  if (!shown(value)) return null;
  return (
    <div className={`min-w-0 border-t border-border pt-3${className ? ` ${className}` : ""}`}>
      <dt className={aside ? "flex items-center text-sm whitespace-nowrap" : "text-sm"}>
        {name}
        {aside}
      </dt>
      <dd className="stats-value mt-1 font-semibold tracking-[-.02em] text-content tabular-nums">
        {value === undefined ? "–" : <Counter value={value} />}
      </dd>
      {children && <dd>{children}</dd>}
    </div>
  );
}

/** The API lists at most this many countries (`TOP_COUNTRIES` in apps/api/src/stats.rs). */
const TOP_COUNTRIES = 10;

/**
 * The country list with this page's squishes added to the visitor's country, re-ranked.
 * A country missing from a full list stays out: its real total is unknown.
 */
export function withPageSquishes(
  countries: { country: string; squishes: number }[] | undefined,
  country: string | null,
  squishes: number,
): { country: string; squishes: number }[] | undefined {
  if (!countries || !country || squishes <= 0) return countries;
  const listed = countries.some((entry) => entry.country === country);
  if (!listed && countries.length >= TOP_COUNTRIES) return countries;
  const updated = listed
    ? countries.map((entry) => (entry.country === country ? { ...entry, squishes: entry.squishes + squishes } : entry))
    : [...countries, { country, squishes }];
  return updated.sort((a, b) => b.squishes - a.squishes || a.country.localeCompare(b.country));
}

/** Sub-line under Caper squishes: your own squishes, when signed in. */
export function squishParts(mine?: AccountSquishes | null): [number, string][] {
  return mine && mine.squishes > 0 ? [[mine.squishes, "by you"]] : [];
}

/** Whole minutes, or tenths while calls and shares are still short. */
function averageMinutes(minutes: number, count: number) {
  const average = minutes / count;
  return average < 10 ? Math.round(average * 10) / 10 : Math.round(average);
}

/** Sub-lines under Minutes in voice: call count, average length, and longest call (once there are multiple calls). */
export function voiceParts(
  stats: Pick<Stats, "voiceCalls" | "voiceCallMinutes" | "longestVoiceCallMinutes">,
): [number, string][] {
  const parts: [number, string][] = [[stats.voiceCalls, plural(stats.voiceCalls, "call")]];
  if (stats.voiceCallMinutes !== undefined && stats.voiceCalls > 0) {
    const average = averageMinutes(stats.voiceCallMinutes, stats.voiceCalls);
    parts.push([average, `${plural(average, "minute")} per call`]);
  }
  if (stats.voiceCalls > 1 && stats.longestVoiceCallMinutes !== undefined) {
    parts.push([stats.longestVoiceCallMinutes, `${plural(stats.longestVoiceCallMinutes, "minute")}, longest call`]);
  }
  return parts;
}

/**
 * Sub-lines under Minutes of screen sharing: shares, the average share, minutes watched, and the
 * longest share. Average and longest wait for several shares; with one they repeat the total.
 */
export function screenParts(
  stats: Pick<Stats, "screenShares" | "screenShareMinutes" | "screenWatchMinutes" | "longestScreenShareMinutes">,
): [number, string][] {
  const shares = stats.screenShares ?? 0;
  const parts: [number, string][] = [[shares, plural(shares, "screen share")]];
  if (shares > 1 && stats.screenShareMinutes !== undefined) {
    const average = averageMinutes(stats.screenShareMinutes, shares);
    parts.push([average, `${plural(average, "minute")} per share`]);
  }
  const watched = stats.screenWatchMinutes ?? 0;
  parts.push([watched, `${plural(watched, "minute")} watched`]);
  if (shares > 1 && stats.longestScreenShareMinutes !== undefined) {
    parts.push([
      stats.longestScreenShareMinutes,
      `${plural(stats.longestScreenShareMinutes, "minute")}, longest share`,
    ]);
  }
  return parts;
}

/** The same way in as the homepage: join, finish setup, or open your spaces. */
function JoinLink({ account }: Readonly<{ account: Account | null }>) {
  const ready = account?.username && account.displayName;
  return (
    <Link
      className="stats-cta"
      to={!account ? "/login" : ready ? "/spaces" : "/profile"}
      preload={ready ? "intent" : false}
    >
      {!account ? "Join Caper" : ready ? "Open your spaces" : "Finish setup"}
    </Link>
  );
}

/** What a total carries, numbers right-aligned so the labels line up. */
function Parts({ parts }: Readonly<{ parts: [value: number, label: string][] }>) {
  const visible = parts.filter(([value]) => shown(value));
  if (!visible.length) return null;
  return (
    <ul className="stats-parts mt-3 text-sm">
      {visible.map(([value, label]) => (
        <li key={label}>
          <span className="text-content tabular-nums">{value.toLocaleString("en-US")}</span> <span>{label}</span>
        </li>
      ))}
    </ul>
  );
}

/** Each digit rolls up from zero into place; screen readers get the plain number. */
function Counter({ value }: Readonly<{ value: number }>) {
  const text = value.toLocaleString("en-US");
  return (
    <>
      <span className="sr-only">{text}</span>
      <span aria-hidden="true" className="stats-odometer">
        {[...text].map((char, index) =>
          /\d/.test(char) ? (
            <span key={index} className="stats-digit">
              <span style={{ "--digit": Number(char) } as CSSProperties}>
                {"0123456789".split("").map((digit) => (
                  <span key={digit}>{digit}</span>
                ))}
              </span>
            </span>
          ) : (
            <span key={index}>{char}</span>
          ),
        )}
      </span>
    </>
  );
}
