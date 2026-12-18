export type DesktopPlatform = "macos" | "windows" | "linux-deb" | "linux";
export type DownloadPlatform = DesktopPlatform | "ios" | "android";

const release = "https://github.com/joswayski/caper/releases/download/native-latest";
export const desktopRelease = "https://github.com/joswayski/caper/releases/tag/native-latest";

export const downloads = {
  macos: {
    label: "Download for macOS",
    detail: "Apple Silicon · .dmg",
    url: `${release}/Caper-macOS-Apple-Silicon.dmg`,
  },
  windows: { label: "Download for Windows", detail: "x64 · Setup.exe", url: `${release}/Caper-Windows-x64-Setup.exe` },
};
export const intelMacDownload = `${release}/Caper-macOS-Intel.dmg`;

export const linuxDownloads = [
  {
    label: "Debian / Ubuntu · .deb",
    detail: "x64 · Ubuntu 24.04 or compatible Debian-based systems",
    url: `${release}/Caper-Linux-x64.deb`,
  },
  {
    label: "Portable archive · .tar.gz",
    detail: "x64 · Portable build (requires compatible system libraries)",
    url: `${release}/Caper-Linux-x64.tar.gz`,
  },
];

/** Bytes of each `native-latest` asset, keyed by its download URL. */
export type DownloadSizes = Record<string, number>;

export function parseDownloadSizes(release: unknown): DownloadSizes {
  const assets = (release as { assets?: unknown } | null)?.assets;
  if (!Array.isArray(assets)) throw new Error("Release has no assets");
  const sizes: DownloadSizes = {};
  for (const { browser_download_url: url, size } of assets) {
    if (typeof url === "string" && Number.isSafeInteger(size) && size > 0) sizes[url] = size;
  }
  return sizes;
}

export async function fetchDownloadSizes(signal: AbortSignal): Promise<DownloadSizes> {
  const response = await fetch("https://api.github.com/repos/joswayski/caper/releases/tags/native-latest", {
    headers: { Accept: "application/vnd.github+json", "User-Agent": "caper-web" },
    signal,
  });
  if (!response.ok) throw new Error(`Release request failed with ${response.status}`);
  return parseDownloadSizes(await response.json());
}

/** Decimal megabytes, as macOS and browsers' download lists show them. */
export function formatDownloadSize(bytes: number): string {
  const megabytes = bytes / 1_000_000;
  return `${megabytes < 10 ? megabytes.toFixed(1) : Math.round(megabytes)} MB`;
}

// Public phone betas. A link stays null until it accepts testers: the TestFlight
// public link once a build passes Beta App Review, and the Google Group once the
// Play closed test has an approved release. Android needs two steps because a
// closed test only admits group members, who then opt in on Google Play.
export const testFlightUrl: string | null = "https://testflight.apple.com/join/khGQMuYP";
export const androidTestersGroupUrl: string | null = "https://groups.google.com/g/caper-testers";
export const playTestingUrl = "https://play.google.com/apps/testing/chat.caper.android";

export const mobileBetas: Record<"ios" | "android", { label: string; url: string } | null> = {
  ios: testFlightUrl ? { label: "Get the iOS beta", url: testFlightUrl } : null,
  android: androidTestersGroupUrl ? { label: "Get the Android beta", url: androidTestersGroupUrl } : null,
};

// Select the visitor's download button; only Linux offers a package picker.
export function detectDownloadPlatform({
  userAgent,
  platform = "",
  mobile,
  maxTouchPoints = 0,
}: {
  userAgent: string;
  platform?: string;
  mobile?: boolean;
  maxTouchPoints?: number;
}): DownloadPlatform | null {
  const hints = `${platform} ${userAgent}`;
  if (/iphone|ipad|ipod/i.test(hints) || (/mac/i.test(hints) && maxTouchPoints > 1)) return "ios";
  if (/android/i.test(hints)) return "android";
  if (mobile || /cros|chrome os/i.test(hints)) return null;
  if (/mac/i.test(hints)) return "macos";
  if (/win/i.test(hints)) return "windows";
  if (/linux/i.test(hints)) {
    return /ubuntu|debian|linux mint|pop!_os|elementary/i.test(userAgent) ? "linux-deb" : "linux";
  }
  return null;
}
