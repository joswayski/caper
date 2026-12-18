import { createFileRoute } from "@tanstack/react-router";
import { createServerFn } from "@tanstack/react-start";
import { getRequestHeader, setResponseHeader } from "@tanstack/react-start/server";
import { getInitialAccount } from "../account/server";
import { detectDownloadPlatform, type DownloadSizes, fetchDownloadSizes } from "../downloads";
import Home from "../pages/Home";
import { fetchHighlights, type LatestChange } from "../release-highlights";

// Highlights publish after each web rollout, so read them live instead of
// waiting for the next build. Requests share one cached copy per pod.
const HIGHLIGHTS_TTL_MS = 60_000;
const HIGHLIGHTS_TIMEOUT_MS = 3_000;
let highlights: { at: number; changes: LatestChange[] } | undefined;
let refreshing: Promise<void> | undefined;

function refreshHighlights() {
  refreshing ??= fetchHighlights(AbortSignal.timeout(HIGHLIGHTS_TIMEOUT_MS))
    .then((changes) => {
      highlights = { at: Date.now(), changes };
    })
    .catch(() => {
      // Keep the last good copy, and wait a full TTL before asking GitHub again.
      highlights = { at: Date.now(), changes: highlights?.changes ?? [] };
    })
    .finally(() => {
      refreshing = undefined;
    });
  return refreshing;
}

const getLatestChanges = createServerFn({ method: "GET" }).handler(async (): Promise<LatestChange[]> => {
  if (!highlights) await refreshHighlights();
  else if (Date.now() - highlights.at > HIGHLIGHTS_TTL_MS) void refreshHighlights();
  // Built-in list (highlights or commit titles at build time) covers a cold or failed fetch.
  return highlights?.changes.length ? highlights.changes : __LATEST_CHANGES__;
});

// Sizes change only when a native release publishes; GitHub allows 60
// unauthenticated requests an hour, so each pod asks at most every 10 minutes.
const SIZES_TTL_MS = 10 * 60_000;
let sizes: { at: number; value: DownloadSizes } | undefined;
let refreshingSizes: Promise<void> | undefined;

function refreshSizes() {
  refreshingSizes ??= fetchDownloadSizes(AbortSignal.timeout(HIGHLIGHTS_TIMEOUT_MS))
    .then((value) => {
      sizes = { at: Date.now(), value };
    })
    .catch(() => {
      sizes = { at: Date.now(), value: sizes?.value ?? {} };
    })
    .finally(() => {
      refreshingSizes = undefined;
    });
  return refreshingSizes;
}

const getDownloadSizes = createServerFn({ method: "GET" }).handler(async (): Promise<DownloadSizes> => {
  if (!sizes) await refreshSizes();
  else if (Date.now() - sizes.at > SIZES_TTL_MS) void refreshSizes();
  return sizes?.value ?? {};
});

const getDownloadPlatform = createServerFn({ method: "GET" }).handler(() => {
  setResponseHeader("Vary", "User-Agent, Sec-CH-UA-Platform, Sec-CH-UA-Mobile");
  setResponseHeader("Accept-CH", "Sec-CH-UA-Platform, Sec-CH-UA-Mobile");
  setResponseHeader("Cache-Control", "private, no-store");
  return detectDownloadPlatform({
    userAgent: getRequestHeader("user-agent") ?? "",
    platform: getRequestHeader("sec-ch-ua-platform") ?? "",
    mobile: getRequestHeader("sec-ch-ua-mobile") === "?1",
  });
});

export const Route = createFileRoute("/")({
  loader: async () => {
    const [account, downloadPlatform, latestChanges, downloadSizes] = await Promise.all([
      getInitialAccount(),
      getDownloadPlatform(),
      getLatestChanges(),
      getDownloadSizes(),
    ]);
    return { account, downloadPlatform, downloadSizes, initialNow: Date.now(), latestChanges };
  },
  component: HomeRoute,
});

function HomeRoute() {
  return <Home {...Route.useLoaderData()} />;
}
