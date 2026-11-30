import { useEffect, useState, type CSSProperties, type ReactNode } from "react";
import { emojiAsset, emojiCode } from "../chat/emoji";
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
  /** The most used emoji, most first; at most three. */
  topReactions: { emoji: string; count: number }[];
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
              <Parts
                parts={[
                  [stats.reactions, "reactions"],
                  [stats.voiceMessages, "voice messages"],
                  [stats.attachments, "attachments"],
                ]}
              />
            )}
          </Stat>
          {stats && stats.topReactions.length > 0 && (
            <div className="min-w-0 border-t border-border pt-3">
              <dt className="text-sm">Top reactions</dt>
              <dd>
                <ol className="stats-emoji mt-1">
                  {stats.topReactions.map(({ emoji, count }) => (
                    <li key={emoji}>
                      <img src={emojiAsset(emojiCode(emoji))} alt={emoji} />
                      <span className="text-sm">
                        <span className="text-content tabular-nums">{count.toLocaleString("en-US")}</span>
                        <span className="sr-only"> times</span>
                      </span>
                    </li>
                  ))}
                </ol>
              </dd>
            </div>
          )}
          {/* Voice calls are recorded from November 2026; show them once there are some. */}
          {stats && stats.voiceCalls > 0 && (
            <Stat name="Voice calls" value={stats.voiceCalls}>
              <Parts parts={[[stats.voiceMinutes, stats.voiceMinutes === 1 ? "minute" : "minutes"]]} />
            </Stat>
          )}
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

/** What a total carries, numbers right-aligned so the labels line up. */
function Parts({ parts }: Readonly<{ parts: [value: number, label: string][] }>) {
  return (
    <ul className="stats-parts mt-3 text-sm">
      {parts.map(([value, label]) => (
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
