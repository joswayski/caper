import { createFileRoute } from "@tanstack/react-router";
import { createServerFn } from "@tanstack/react-start";
import { getRequest, setResponseHeader } from "@tanstack/react-start/server";
import StatsPage, { type Stats } from "../pages/Stats";

const STATS_TIMEOUT_MS = 3_000;

// The API refreshes the totals every 10 minutes; the page only needs to be close behind.
const getStats = createServerFn({ method: "GET" }).handler(async (): Promise<Stats | null> => {
  const request = getRequest();
  const origin = process.env.CAPER_API_ORIGIN || (import.meta.env.DEV ? new URL(request.url).origin : undefined);
  if (!origin) return null;
  const response = await fetch(new URL("/api/stats", origin), {
    redirect: "error",
    signal: AbortSignal.any([request.signal, AbortSignal.timeout(STATS_TIMEOUT_MS)]),
  }).catch(() => null);
  if (!response?.ok) return null;
  const stats = (await response.json().catch(() => null)) as Stats | null;
  if (stats) setResponseHeader("Cache-Control", "public, max-age=300");
  return stats;
});

const count = (value: number, noun: string) => `${value.toLocaleString("en-US")} ${noun}${value === 1 ? "" : "s"}`;

// Link previews read only these tags, so they carry the numbers themselves:
// the title for apps that show nothing else (iMessage), the rest in the description.
function previewText(stats: Stats | null) {
  if (!stats)
    return { title: "Caper, by the numbers", description: "Accounts, spaces, channels and messages on Caper." };
  const parts = [
    count(stats.accounts, "account"),
    count(stats.spaces, "space"),
    count(stats.channels, "channel"),
    count(stats.messages, "message"),
    count(stats.reactions, "reaction"),
  ];
  if (stats.voiceMinutes > 0) {
    parts.push(`${count(stats.voiceMinutes, "minute")} in voice (${count(stats.voiceCalls, "call")})`);
  }
  const squishes = stats.caperSquishes ?? 0;
  if (squishes > 0) parts.push(`${squishes.toLocaleString("en-US")} caper ${squishes === 1 ? "squish" : "squishes"}`);
  return {
    title: `Caper by the numbers: ${count(stats.accounts, "account")}, ${count(stats.messages, "message")}`,
    description: `${parts.slice(0, -1).join(", ")} and ${parts.at(-1)} so far. Updated every 10 minutes.`,
  };
}

export const Route = createFileRoute("/stats")({
  loader: () => getStats(),
  head: ({ loaderData }) => {
    const { title, description } = previewText(loaderData ?? null);
    return {
      meta: [
        { title: "Stats — Caper" },
        { name: "description", content: description },
        { property: "og:url", content: "https://caper.chat/stats" },
        { property: "og:title", content: title },
        { property: "og:description", content: description },
      ],
    };
  },
  component: StatsRoute,
});

function StatsRoute() {
  return <StatsPage initial={Route.useLoaderData()} />;
}
