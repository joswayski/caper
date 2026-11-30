import { useEffect, useState, type CSSProperties, type ReactNode } from "react";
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

  return (
    <main className="grid min-h-dvh justify-items-center px-6 pt-[clamp(48px,10vh,96px)] pb-16 max-[480px]:px-5 max-[480px]:pt-8">
      <article className="w-full max-w-[880px] text-content-muted">
        <Wordmark />
        <h1 className="mt-14 mb-2 text-[clamp(2.2rem,7vw,3.1rem)] leading-[1.08] font-bold tracking-[-.025em] text-content max-[480px]:mt-[42px]">
          By the numbers
        </h1>
        <p role={failed ? "alert" : undefined}>
          {failed ? "Stats are unavailable right now. Try again in a few minutes." : "Updated hourly."}
        </p>

        <dl className="stats-grid mt-10">
          <Stat name="Accounts" value={stats?.accounts} />
          <Stat name="Spaces" value={stats?.spaces} />
          <Stat name="Channels" value={stats?.channels} />
          <Stat name="Messages" value={stats?.messages}>
            {stats && (
              <ul className="stats-parts mt-3 space-y-1 text-sm">
                <Part value={stats.reactions} label="reactions" />
                <Part value={stats.voiceMessages} label="voice messages" />
                <Part value={stats.attachments} label="attachments" />
              </ul>
            )}
          </Stat>
          {/* Voice time is recorded from November 2026; show it once there is some. */}
          {stats && stats.voiceMinutes > 0 && <Stat name="Minutes in voice" value={stats.voiceMinutes} />}
        </dl>
      </article>
    </main>
  );
}

function Stat({ name, value, children }: Readonly<{ name: string; value: number | undefined; children?: ReactNode }>) {
  return (
    <div className="min-w-0 border-t border-border pt-3">
      <dt className="text-sm">{name}</dt>
      <dd className="stats-value mt-1 font-semibold tracking-[-.02em] text-content tabular-nums">
        {value === undefined ? "–" : <Counter value={value} />}
      </dd>
      {children && <dd>{children}</dd>}
    </div>
  );
}

function Part({ value, label }: Readonly<{ value: number; label: string }>) {
  return (
    <li>
      <span className="text-content tabular-nums">{value.toLocaleString("en-US")}</span> {label}
    </li>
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
