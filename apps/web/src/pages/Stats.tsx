import { useEffect, useState, type CSSProperties } from "react";
import Wordmark from "../components/Wordmark";
import "./stats.css";

export type Stats = {
  accounts: number;
  spaces: number;
  channels: number;
  messages: number;
  last30Days: { messages: number; reactions: number; voiceMessages: number; voiceMinutes: number };
  updatedAt: string;
};

export default function StatsPage({ initial }: Readonly<{ initial: Stats | null }>) {
  const [stats, setStats] = useState(initial);
  const [failed, setFailed] = useState(false);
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

  const totals: [string, number | undefined][] = [
    ["Accounts", stats?.accounts],
    ["Spaces", stats?.spaces],
    ["Channels", stats?.channels],
    ["Messages", stats?.messages],
  ];
  const recent: [string, number | undefined][] = [
    ["Messages sent", stats?.last30Days.messages],
    ["Reactions", stats?.last30Days.reactions],
    ["Voice messages", stats?.last30Days.voiceMessages],
    ["Minutes in voice", stats?.last30Days.voiceMinutes],
  ];

  return (
    <main className="grid min-h-dvh justify-items-center px-6 pt-[clamp(48px,10vh,96px)] pb-16 max-[480px]:px-5 max-[480px]:pt-8">
      <article className="w-full max-w-[880px] text-content-muted">
        <Wordmark />
        <h1 className="mt-14 mb-2 text-[clamp(2.2rem,7vw,3.1rem)] leading-[1.08] font-bold tracking-[-.025em] text-content max-[480px]:mt-[42px]">
          Caper, by the numbers
        </h1>
        <p role={failed ? "alert" : undefined}>
          {failed ? "Stats are unavailable right now. Try again in a few minutes." : "Updated hourly."}
        </p>

        <Grid label="All time" items={totals} large />
        <h2 className="mt-12 text-sm font-semibold text-content-muted">Last 30 days</h2>
        <Grid label="Last 30 days" items={recent} />
      </article>
    </main>
  );
}

function Grid({
  label,
  items,
  large,
}: Readonly<{ label: string; items: [string, number | undefined][]; large?: boolean }>) {
  return (
    <dl aria-label={label} className={`stats-grid ${large ? "mt-10" : "mt-4"}`}>
      {items.map(([name, value]) => (
        <div key={name} className="min-w-0 border-t border-border pt-3">
          <dt className="text-sm">{name}</dt>
          <dd
            className={`mt-1 font-semibold tracking-[-.02em] text-content tabular-nums ${large ? "stats-value-large" : "stats-value"}`}
          >
            {value === undefined ? "–" : <Counter value={value} />}
          </dd>
        </div>
      ))}
    </dl>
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
