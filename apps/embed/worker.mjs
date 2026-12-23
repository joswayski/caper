// Link previews for Caper at embed.caper.chat. Runs on Cloudflare, outside the
// AWS network, so fetching links people post can never reach Caper's cluster.
//
//   POST /v1/unfurl {url}        API only (Bearer EMBED_API_SECRET): the
//                                 embed for one link, or {embed: null}
//   GET  /m/{sig}/i?u={url}       a preview image, fetched and cached here so
//                                 the site never sees who is reading
//   GET  /m/{sig}/tiktok/{id}/…   TikTok and Instagram video, covers and photos,
//   GET  /m/{sig}/instagram/{code}/…  re-resolved on each view because their
//                                 addresses expire
//   GET  /play/{provider}/{id}    a page holding only that provider's player,
//                                 for native apps' web views (see player.mjs)
//
// Media links are signed (HMAC-SHA256 with EMBED_MEDIA_SECRET over the path
// after the signature) so this Worker only ever fetches media it handed out.

import { contentType, discard, fetchableUrl, safeFetch } from "./safe-fetch.mjs";
import { playerPage, playPath } from "./player.mjs";
import { DIRECT_MEDIA_HOSTS, instagramFiles, tiktokItem, tiktokMediaFromItem, unfurl } from "./sites.mjs";

const IMAGE_TYPES = new Set(["image/png", "image/jpeg", "image/gif", "image/webp", "image/avif"]);
const MAX_IMAGE_BYTES = 20 * 1024 * 1024;
const UNFURL_TTL = 30 * 60;
const MISS_TTL = 5 * 60;
const TIKTOK_TTL = 10 * 60;
const encoder = new TextEncoder();

function base64url(bytes) {
  let text = "";
  for (const byte of new Uint8Array(bytes)) text += String.fromCharCode(byte);
  return btoa(text).replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, "");
}

let cachedHmacSecret;
let cachedHmacKey;
let cachedFingerprintSecret;
let cachedFingerprint;

function secretFingerprint(secret) {
  const value = secret ?? "";
  if (value === cachedFingerprintSecret && cachedFingerprint) return cachedFingerprint;
  const promise = crypto.subtle
    .digest("SHA-256", encoder.encode(value))
    .then((digest) => base64url(digest).slice(0, 12))
    .catch((error) => {
      if (cachedFingerprint === promise) {
        cachedFingerprintSecret = undefined;
        cachedFingerprint = undefined;
      }
      throw error;
    });
  cachedFingerprintSecret = value;
  cachedFingerprint = promise;
  return promise;
}

function hmac(secret) {
  if (secret === cachedHmacSecret && cachedHmacKey) return cachedHmacKey;
  const key = crypto.subtle
    .importKey("raw", encoder.encode(secret), { name: "HMAC", hash: "SHA-256" }, false, ["sign", "verify"])
    .catch((error) => {
      if (cachedHmacKey === key) {
        cachedHmacSecret = undefined;
        cachedHmacKey = undefined;
      }
      throw error;
    });
  cachedHmacSecret = secret;
  cachedHmacKey = key;
  return key;
}

export async function signPath(secret, path) {
  return base64url(await crypto.subtle.sign("HMAC", await hmac(secret), encoder.encode(path)));
}

async function verifyPath(secret, path, signature) {
  if (!/^[A-Za-z0-9_-]{43}$/.test(signature)) return false;
  const bytes = Uint8Array.from(atob(signature.replaceAll("-", "+").replaceAll("_", "/") + "="), (c) =>
    c.charCodeAt(0),
  );
  return crypto.subtle.verify("HMAC", await hmac(secret), bytes, encoder.encode(path));
}

async function sameSecret(given, expected) {
  if (!expected || typeof given !== "string") return false;
  // Compare fixed-length digests in constant time.
  const [a, b] = await Promise.all(
    [given, expected].map(
      async (value) => new Uint8Array(await crypto.subtle.digest("SHA-256", encoder.encode(value))),
    ),
  );
  let difference = 0;
  for (let index = 0; index < a.length; index++) difference |= a[index] ^ b[index];
  return difference === 0;
}

function respond(status, body, headers = {}) {
  return new Response(body === undefined ? null : JSON.stringify(body), {
    status,
    headers: {
      "content-type": "application/json",
      "cache-control": "no-store",
      "x-content-type-options": "nosniff",
      ...headers,
    },
  });
}

// Rewrites every media field to a signed URL on this Worker, so clients only
// ever load preview images from embed.caper.chat. Direct video files stay on
// the site (X, generic pages): the player streams them from there.
// HTTPS media on hosts that refuse servers but serve people's devices; clients
// load these themselves, so that site sees the viewer's address.
function directMedia(value) {
  const url = fetchableUrl(value);
  return url?.protocol === "https:" && DIRECT_MEDIA_HOSTS.has(url.hostname);
}

async function signMedia(embed, origin, secret) {
  const media = async (value) => {
    if (!value || directMedia(value)) return value;
    const path = value.startsWith("/") ? value : `/i?u=${encodeURIComponent(value)}`;
    return `${origin}/m/${await signPath(secret, path)}${path}`;
  };
  const pending = [];
  for (const block of embed.blocks) {
    if (block.type === "author" && block.icon) {
      pending.push(media(block.icon).then((signed) => (block.icon = signed)));
    }
    if (block.type === "images") {
      for (const item of block.items) {
        pending.push(media(item.url).then((signed) => (item.url = signed)));
      }
    }
    if (block.type === "video" || block.type === "player") {
      if (block.poster) {
        pending.push(media(block.poster).then((signed) => (block.poster = signed)));
      }
      if (block.type === "video" && block.url.startsWith("/")) {
        pending.push(media(block.url).then((signed) => (block.url = signed)));
      }
    }
    if (block.type === "player") block.play = `${origin}${playPath(block)}`;
  }
  await Promise.all(pending);
  return embed;
}

async function cacheKey(origin, kind, value) {
  const digest = base64url(await crypto.subtle.digest("SHA-256", encoder.encode(value)));
  return new Request(`${origin}/cache/${kind}/${digest}`);
}

async function cached(origin, kind, value, ttl, ctx, produce) {
  const cache = globalThis.caches?.default;
  const key = cache && (await cacheKey(origin, kind, value));
  if (cache) {
    const hit = await cache.match(key);
    if (hit) return hit.json();
  }
  const result = await produce();
  if (cache) {
    const entry = new Response(JSON.stringify(result), {
      headers: { "content-type": "application/json", "cache-control": `max-age=${result ? ttl : MISS_TTL}` },
    });
    ctx?.waitUntil?.(cache.put(key, entry).catch(() => {}));
  }
  return result;
}

function seedCache(origin, kind, value, result, ttl, ctx) {
  const cache = globalThis.caches?.default;
  if (!cache || !result) return;
  const write = cacheKey(origin, kind, value).then((key) => {
    const entry = new Response(JSON.stringify(result), {
      headers: { "content-type": "application/json", "cache-control": `max-age=${ttl}` },
    });
    return cache.put(key, entry);
  });
  ctx?.waitUntil?.(write.catch(() => {}));
}

async function handleUnfurl(request, env, ctx, origin) {
  const token = request.headers.get("authorization")?.replace(/^Bearer /, "");
  if (!(await sameSecret(token, env.EMBED_API_SECRET))) return respond(401, { error: "unauthorized" });
  let input;
  try {
    input = await request.json();
  } catch {
    return respond(400, { error: "invalid json" });
  }
  const url = typeof input?.url === "string" && input.url.length <= 2048 ? fetchableUrl(input.url) : null;
  if (!url) return respond(200, { embed: null });
  const cache = globalThis.caches?.default;
  const key =
    cache && (await cacheKey(origin, `unfurl-v2-${await secretFingerprint(env.EMBED_MEDIA_SECRET)}`, url.href));
  if (cache) {
    const hit = await cache.match(key);
    if (hit) {
      return new Response(hit.body, {
        status: 200,
        headers: {
          "content-type": "application/json",
          "cache-control": "no-store",
          "x-content-type-options": "nosniff",
        },
      });
    }
  }
  let raw;
  try {
    raw = await unfurl(url, {
      onMediaCache: (kind, id, data) => seedCache(origin, kind, id, data, TIKTOK_TTL, ctx),
    });
  } catch {
    // The site may answer soon (see Unavailable): no cached miss, and a 5xx
    // the API retries.
    return respond(503, { error: "unavailable" });
  }
  const signed = raw ? await signMedia(raw, origin, env.EMBED_MEDIA_SECRET) : null;
  const payload = JSON.stringify({ embed: signed });
  if (cache) {
    const entry = new Response(payload, {
      headers: { "content-type": "application/json", "cache-control": `max-age=${signed ? UNFURL_TTL : MISS_TTL}` },
    });
    ctx?.waitUntil?.(cache.put(key, entry).catch(() => {}));
  }
  return new Response(payload, {
    status: 200,
    headers: {
      "content-type": "application/json",
      "cache-control": "no-store",
      "x-content-type-options": "nosniff",
    },
  });
}

function mediaHeaders(type, length) {
  const headers = new Headers({
    "content-type": type,
    "cache-control": "public, max-age=86400",
    "x-content-type-options": "nosniff",
    "content-security-policy": "default-src 'none'; sandbox",
    "cross-origin-resource-policy": "cross-origin",
    "access-control-allow-origin": "*",
  });
  if (length) headers.set("content-length", length);
  return headers;
}

// Streams an upstream image back, refusing anything that is not an image or
// is larger than MAX_IMAGE_BYTES. SVG is never served: it can carry script.
async function proxyImage(target, request, ctx) {
  const isHead = request.method === "HEAD";
  const cache = globalThis.caches?.default;
  const key = new Request(new URL(request.url).href);
  if (cache) {
    const hit = await cache.match(key);
    if (hit) {
      if (isHead) {
        discard(hit);
        return new Response(null, { status: hit.status, headers: hit.headers });
      }
      return hit;
    }
  }
  let upstream;
  try {
    ({ response: upstream } = await safeFetch(target, { headers: { accept: "image/avif,image/webp,image/*;q=0.8" } }));
  } catch {
    return new Response(null, { status: 502, headers: { "cache-control": "no-store" } });
  }
  const type = contentType(upstream);
  const rawLength = upstream.headers.get("content-length");
  const length = rawLength === null || rawLength.trim() === "" ? null : Number(rawLength);
  if (
    !upstream.ok ||
    !IMAGE_TYPES.has(type) ||
    (length !== null && (!Number.isFinite(length) || length < 0 || length > MAX_IMAGE_BYTES))
  ) {
    discard(upstream);
    return new Response(null, { status: upstream.ok ? 415 : 502, headers: { "cache-control": "no-store" } });
  }
  if (isHead) {
    discard(upstream);
    return new Response(null, { headers: mediaHeaders(type, length ? String(length) : undefined) });
  }
  if (!upstream.body) {
    return new Response(null, { status: 502, headers: { "cache-control": "no-store" } });
  }
  let seen = 0;
  const limited = upstream.body.pipeThrough(
    new TransformStream({
      transform(chunk, controller) {
        seen += chunk.byteLength;
        if (seen > MAX_IMAGE_BYTES) controller.error(new Error("image too large"));
        else controller.enqueue(chunk);
      },
    }),
  );
  const response = new Response(limited, { headers: mediaHeaders(type, length ? String(length) : undefined) });
  // Both known-length and chunked images are size-bounded by `limited` above.
  if (cache && (length === null || length <= MAX_IMAGE_BYTES)) {
    const copy = response.clone();
    copy.headers.set("cache-control", "public, max-age=604800");
    ctx?.waitUntil?.(cache.put(key, copy).catch(() => {}));
  }
  return response;
}

async function tiktok(id, origin, ctx) {
  return cached(origin, "tiktok-v1", id, TIKTOK_TTL, ctx, async () => {
    const item = await tiktokItem(id);
    return item ? tiktokMediaFromItem(item) : null;
  });
}

const INSTAGRAM_CDN = /(^|\.)(cdninstagram\.com|fbcdn\.net)$/;

// Instagram media: images and posters through the image proxy; video as a
// redirect to the fresh CDN file, which players fetch directly.
async function handleInstagram(code, part, request, ctx, origin) {
  const files = await cached(origin, "instagram-v1", code, TIKTOK_TTL, ctx, () => instagramFiles(code)).catch(
    () => null,
  );
  const miss = () => new Response(null, { status: 404, headers: { "cache-control": "no-store" } });
  if (!files) return miss();
  if (part === "avatar") return files.avatar ? proxyImage(files.avatar, request, ctx) : miss();
  const [kind, index] = part.split("/");
  const entry = files.media[Number(index)];
  const target = kind === "image" ? entry?.image : entry?.video;
  if (!target) return miss();
  if (kind === "image") return proxyImage(target, request, ctx);
  const location = fetchableUrl(target);
  if (!location || location.protocol !== "https:" || !INSTAGRAM_CDN.test(location.hostname)) {
    return new Response(null, { status: 502, headers: { "cache-control": "no-store" } });
  }
  return new Response(null, {
    status: 302,
    headers: { location: location.href, "cache-control": "private, max-age=300", "access-control-allow-origin": "*" },
  });
}

const TIKTOK_CDN = /(^|\.)(tiktokcdn(-us|-eu)?\.com|tiktokv\.com|tiktok\.com|byteoversea\.com|ibyteimg\.com)$/;

async function handleTikTok(id, part, request, ctx, origin) {
  const item = await tiktok(id, origin, ctx).catch(() => null);
  const miss = () => new Response(null, { status: 404, headers: { "cache-control": "no-store" } });
  if (!item) return miss();
  if (part === "cover") return item.cover ? proxyImage(item.cover, request, ctx) : miss();
  const image = /^image\/(\d{1,2})$/.exec(part);
  if (image) {
    const target = item.images[Number(image[1])];
    return target ? proxyImage(target, request, ctx) : miss();
  }
  if (part !== "video" || !item.play) return miss();
  const playUrl = fetchableUrl(item.play);
  if (!playUrl || playUrl.protocol !== "https:" || !TIKTOK_CDN.test(playUrl.hostname)) {
    return new Response(null, { status: 502, headers: { "cache-control": "no-store" } });
  }
  // The play address answers with a redirect to a short-lived CDN file that
  // players fetch directly (with range requests for seeking).
  const upstream = await fetch(playUrl.href, {
    headers: { "user-agent": "Mozilla/5.0", accept: "*/*" },
    redirect: "manual",
    signal: AbortSignal.timeout(6000),
  }).catch(() => null);
  const location = upstream?.headers.get("location");
  discard(upstream);
  const target = location && fetchableUrl(location, playUrl);
  if (!target || target.protocol !== "https:" || !TIKTOK_CDN.test(target.hostname)) {
    return new Response(null, { status: 502, headers: { "cache-control": "no-store" } });
  }
  return new Response(null, {
    status: 302,
    headers: { location: target.href, "cache-control": "private, max-age=300", "access-control-allow-origin": "*" },
  });
}

export default {
  async fetch(request, env, ctx) {
    const url = new URL(request.url);
    const origin = env.EMBED_ORIGIN ?? url.origin;
    if (url.pathname === "/v1/unfurl") {
      return request.method === "POST" ? handleUnfurl(request, env, ctx, origin) : respond(405, { error: "method" });
    }
    if (url.pathname.startsWith("/play/")) {
      return request.method === "GET" || request.method === "HEAD"
        ? playerPage(url)
        : respond(405, { error: "method" });
    }
    const media = /^\/m\/([A-Za-z0-9_-]{43})(\/.*)$/.exec(url.pathname);
    if (!media || (request.method !== "GET" && request.method !== "HEAD")) return respond(404, { error: "not found" });
    const path = `${media[2]}${url.search}`;
    if (!(await verifyPath(env.EMBED_MEDIA_SECRET, path, media[1]))) return respond(404, { error: "not found" });
    const expParam = url.searchParams.get("exp");
    if (expParam !== null) {
      const exp = Number(expParam);
      if (!Number.isFinite(exp) || exp <= Math.floor(Date.now() / 1000)) {
        return respond(403, { error: "expired" });
      }
    }
    if (media[2] === "/i") {
      const target = url.searchParams.get("u");
      return target ? proxyImage(target, request, ctx) : respond(404, { error: "not found" });
    }
    const tiktokPath = /^\/tiktok\/(\d{8,25})\/(video|cover|image\/\d{1,2})$/.exec(media[2]);
    if (tiktokPath) return handleTikTok(tiktokPath[1], tiktokPath[2], request, ctx, origin);
    const instagramPath = /^\/instagram\/([A-Za-z0-9_-]{5,40})\/(avatar|image\/\d{1,2}|video\/\d{1,2})$/.exec(media[2]);
    if (instagramPath) return handleInstagram(instagramPath[1], instagramPath[2], request, ctx, origin);
    return respond(404, { error: "not found" });
  },
};
