import { tanstackStart } from "@tanstack/react-start/plugin/vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { nitro } from "nitro/vite";
import { defineConfig, searchForWorkspaceRoot } from "vite";
import { execFileSync } from "node:child_process";
import { fetchHighlights, type LatestChange } from "./src/release-highlights";

const repository = "joswayski/caper";
const changeCount = 10;
/** Fetch extra commits so Dependabot merges can be dropped without under-filling the list. */
const fetchCount = 30;

interface GitHubCommit {
  sha: string;
  html_url: string;
  author: { login: string } | null;
  commit: {
    message: string;
    committer: { date: string } | null;
    author: { name?: string; date: string } | null;
  };
}

function githubRequestHeaders(): Record<string, string> {
  const token = process.env.GITHUB_TOKEN?.trim();
  return {
    Accept: "application/vnd.github+json",
    "User-Agent": "caper-web-build",
    "X-GitHub-Api-Version": "2022-11-28",
    ...(token ? { Authorization: `Bearer ${token}` } : {}),
  };
}

function pullRequestNumber(title: string) {
  return title.match(/\(#(\d+)\)$/u)?.[1] ?? title.match(/^Merge pull request #(\d+)/u)?.[1] ?? null;
}

function isDependabotCommit(entry: GitHubCommit): boolean {
  const login = entry.author?.login?.toLowerCase() ?? "";
  if (login === "dependabot[bot]" || login.startsWith("dependabot")) return true;

  const authorName = entry.commit.author?.name?.toLowerCase() ?? "";
  return authorName === "dependabot[bot]" || authorName.startsWith("dependabot");
}

function toLatestChange(entry: GitHubCommit): LatestChange {
  const title = entry.commit.message.split("\n", 1)[0]?.trim();
  const committedAt = entry.commit.committer?.date ?? entry.commit.author?.date;
  if (!entry.sha || !entry.html_url || !title || !committedAt) {
    throw new Error("GitHub returned an incomplete commit entry");
  }

  const pullRequest = pullRequestNumber(title);
  return {
    sha: entry.sha,
    title: pullRequest ? title.replace(/\s+\(#\d+\)$/u, "") : title,
    body: null,
    url: pullRequest ? `https://github.com/${repository}/pull/${pullRequest}` : entry.html_url,
    committedAt,
    pullRequest: pullRequest ? Number(pullRequest) : null,
  };
}

async function latestChanges(): Promise<LatestChange[]> {
  const url = new URL(`https://api.github.com/repos/${repository}/commits`);
  url.searchParams.set("sha", "main");
  url.searchParams.set("per_page", String(fetchCount));

  const response = await fetch(url, {
    headers: githubRequestHeaders(),
    signal: AbortSignal.timeout(30_000),
  });
  if (!response.ok) throw new Error(`GitHub history request failed with ${response.status}`);

  const entries = (await response.json()) as GitHubCommit[];
  if (!Array.isArray(entries) || entries.length === 0) {
    throw new Error("GitHub returned no commits for main");
  }

  const productChanges = entries
    .filter((entry) => !isDependabotCommit(entry))
    .map(toLatestChange)
    .slice(0, changeCount);
  if (productChanges.length === 0) {
    throw new Error("GitHub returned no non-Dependabot commits for main");
  }

  return productChanges;
}

export default defineConfig(async () => {
  let revision = process.env.CAPER_RELEASE_SHA?.trim() ?? "";
  if (revision && !/^[0-9a-f]{40}$/u.test(revision)) throw new Error("CAPER_RELEASE_SHA must be a full source SHA.");
  if (!revision) {
    try {
      revision = execFileSync("git", ["-C", import.meta.dirname, "rev-parse", "HEAD"], {
        encoding: "utf8",
        stdio: ["ignore", "pipe", "ignore"],
      }).trim();
    } catch {
      /* Source archives without a revision have no release highlights. */
    }
  }
  let changes: LatestChange[] = [];
  try {
    changes = await fetchHighlights(AbortSignal.timeout(30_000));
    console.log(`Fetched ${changes.length} release highlights.`);
  } catch (error) {
    console.warn("Unable to load Caper release highlights:", error);
  }
  if (changes.length === 0) {
    try {
      changes = await latestChanges();
      console.log(`Fetched ${changes.length} latest changes from the GitHub API.`);
    } catch (error) {
      console.warn("Unable to load latest Caper changes:", error);
    }
  }

  return {
    define: {
      __LATEST_CHANGES__: JSON.stringify(changes),
      __SOURCE_REVISION__: JSON.stringify(revision),
    },
    // Preserve Vite 7's browser floor instead of silently raising it with Vite 8.
    build: { target: ["chrome107", "edge107", "firefox104", "safari16"] },
    // Module workers may code-split (libwebp loads its SIMD or plain WASM build on demand).
    worker: { format: "es" as const },
    // Pre-bundling would move libwebp and libavif away from the .wasm files they locate via import.meta.url.
    optimizeDeps: { exclude: ["@jsquash/webp", "@jsquash/avif"] },
    plugins: [
      tailwindcss(),
      tanstackStart({
        prerender: { enabled: false },
        // Link the stylesheets rather than inline them: the HTML is no-store, so
        // inlining resent ~370 KB of CSS on every page load; linked, it is cached.
        server: { build: { inlineCss: false } },
      }),
      react(),
      nitro({
        devProxy: {
          "/api": { target: "http://127.0.0.1:3001" },
          "/api/**": { target: "http://127.0.0.1:3001" },
        },
        routeRules: {
          "/audio/deepfilter-v1/**": {
            headers: { "cache-control": "public, max-age=31536000, immutable" },
          },
          "/audio/noise-v1/**": {
            headers: { "cache-control": "public, max-age=31536000, immutable" },
          },
          "/audio/rnnoise-v1/**": {
            headers: { "cache-control": "public, max-age=31536000, immutable" },
          },
          "/audio/dpdfnet2-v1/**": {
            headers: { "cache-control": "public, max-age=31536000, immutable" },
          },
          "/audio/dpdfnet8-v2/**": {
            headers: { "cache-control": "public, max-age=31536000, immutable" },
          },
          "/audio/dpdfnet-engine-v1/**": {
            headers: { "cache-control": "public, max-age=31536000, immutable" },
          },
          // Unversioned names: a week, so a replaced file still reaches people.
          "/audio/speaker-test.wav": {
            headers: { "cache-control": "public, max-age=604800" },
          },
          "/fonts/**": {
            headers: { "cache-control": "public, max-age=604800" },
          },
          "/icons/**": {
            headers: { "cache-control": "public, max-age=604800" },
          },
          "/audio/resampler-v1/**": {
            headers: { "cache-control": "public, max-age=31536000, immutable" },
          },
          "/emoji/twemoji-15/**": {
            headers: { "cache-control": "public, max-age=31536000, immutable" },
          },
          "/assets/**": {
            headers: { "cache-control": "public, max-age=31536000, immutable" },
          },
          "/images/avatars/v2/**": {
            headers: { "cache-control": "public, max-age=31536000, immutable" },
          },
          "/images/avatars/v3/**": {
            headers: { "cache-control": "public, max-age=31536000, immutable" },
          },
          "/images/branding/v1/**": {
            headers: { "cache-control": "public, max-age=31536000, immutable" },
          },
          "/images/**": {
            headers: { "cache-control": "public, max-age=86400" },
          },
          "/brand/**": {
            headers: { "cache-control": "public, max-age=86400" },
          },
        },
      }),
    ],
    server: {
      port: Number(process.env.PORT ?? 5174),
      allowedHosts: [".onamp.dev"],
      proxy: {
        "/api/chat/events": { target: "http://127.0.0.1:3002", ws: true },
        "/api/dictation/live": { target: "http://127.0.0.1:3001", ws: true },
      },
      fs: { allow: [searchForWorkspaceRoot(import.meta.dirname)] },
    },
  };
});
