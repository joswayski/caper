import { createFileRoute } from "@tanstack/react-router";
import { createServerFn } from "@tanstack/react-start";
import { getRequest, setResponseHeader } from "@tanstack/react-start/server";
import StatsPage, { type Stats } from "../pages/Stats";

const STATS_TIMEOUT_MS = 3_000;

// The API refreshes the totals hourly; the page only needs to be close behind.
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

export const Route = createFileRoute("/stats")({
  loader: () => getStats(),
  head: () => ({
    meta: [
      { title: "Stats — Caper" },
      { property: "og:title", content: "Caper, by the numbers" },
      { property: "og:description", content: "Accounts, spaces, channels, messages, and time in voice on Caper." },
    ],
  }),
  component: StatsRoute,
});

function StatsRoute() {
  return <StatsPage initial={Route.useLoaderData()} />;
}
