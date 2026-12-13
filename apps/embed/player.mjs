// The page native apps open in a web view when Play is tapped: nothing but the
// provider's own player in an iframe. YouTube refuses to play without a real
// website as referrer and Twitch without a `parent` domain, so a bare web view
// cannot load them directly. Its CSP allows only the three players, YouTube's
// thumbnails and one fixed script, and nothing may frame it.
//
// A player shows nothing but black until its own script has loaded (YouTube's
// is over half a megabyte), so the page covers it with the poster and a
// spinner where Play was until the window's load event, which waits for the
// player's frame. That one line is the page's only script, allowed by hash.

const READY_SCRIPT = `addEventListener("load",()=>document.body.classList.add("ready"))`;
const READY_SCRIPT_HASH = "sha256-/dQJYpn3m67RdGVCqjwd+0LDv1z/jiIo/BIjrOii4Ro=";

const PLAYERS = {
  youtube: {
    id: /^[A-Za-z0-9_-]{11}$/,
    src: (id, start) =>
      `https://www.youtube-nocookie.com/embed/${id}?autoplay=1&playsinline=1${start ? `&start=${start}` : ""}`,
    poster: (id) => `https://i.ytimg.com/vi/${id}/hqdefault.jpg`,
  },
  vimeo: { id: /^\d{1,12}$/, src: (id) => `https://player.vimeo.com/video/${id}?autoplay=1` },
  twitch: {
    id: /^(clip:[A-Za-z0-9_-]{3,100}|video:\d{1,15}|channel:[a-z0-9_]{3,25})$/,
    src: (id, _start, host) => {
      const [kind, value] = id.split(":");
      const parent = `parent=${encodeURIComponent(host)}&autoplay=true`;
      if (kind === "clip") return `https://clips.twitch.tv/embed?clip=${value}&${parent}`;
      if (kind === "video") return `https://player.twitch.tv/?video=v${value}&${parent}`;
      return `https://player.twitch.tv/?channel=${value}&${parent}`;
    },
  },
};

export function playPath(block) {
  const start = Number.isInteger(block.start) && block.start > 0 ? `?start=${block.start}` : "";
  return `/play/${block.provider}/${encodeURIComponent(block.id)}${start}`;
}

const escape = (value) => value.replace(/[&<>"']/g, (character) => `&#${character.charCodeAt(0)};`);

export function playerPage(url) {
  const [, , provider, raw] = url.pathname.split("/");
  const player = PLAYERS[provider];
  let id;
  try {
    id = decodeURIComponent(raw ?? "");
  } catch {
    id = "";
  }
  const start = Number(url.searchParams.get("start") ?? 0);
  if (!player || !player.id.test(id) || !Number.isInteger(start) || start < 0) {
    return new Response("Not found", {
      status: 404,
      headers: { "content-type": "text/plain", "cache-control": "no-store" },
    });
  }
  const src = player.src(id, start, url.hostname);
  const poster = player.poster?.(id);
  const html = `<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1"><title>Player</title>
<style>html,body{margin:0;height:100%;background:#000}iframe{display:block;border:0;width:100%;height:100%}
.wait{position:fixed;inset:0;display:grid;place-items:center;background:#000;transition:opacity 160ms cubic-bezier(0.16,1,0.3,1),visibility 0s 160ms}
.wait img{position:absolute;inset:0;width:100%;height:100%;object-fit:cover}
.spin{position:relative;display:grid;place-items:center;width:52px;height:52px;border-radius:50%;background:#f4f4f6;box-shadow:0 2px 12px rgb(0 0 0/40%)}
.spin::after{content:"";width:18px;height:18px;box-sizing:border-box;border:2px solid rgb(9 10 12/25%);border-top-color:#090a0c;border-radius:50%;animation:spin .8s linear infinite}
@keyframes spin{to{transform:rotate(360deg)}}
.ready .wait{opacity:0;visibility:hidden;pointer-events:none}
@media (prefers-reduced-motion:reduce){.wait{transition:none}.spin::after{animation-duration:2.4s}}</style>
<script>${READY_SCRIPT}</script>
</head><body><iframe src="${escape(src)}" title="Video player" allow="autoplay; encrypted-media; picture-in-picture; fullscreen" allowfullscreen referrerpolicy="strict-origin-when-cross-origin"></iframe>
<div class="wait" role="status" aria-label="Loading video">${poster ? `<img src="${escape(poster)}" alt="" referrerpolicy="no-referrer">` : ""}<span class="spin"></span></div></body></html>`;
  return new Response(html, {
    headers: {
      "content-type": "text/html; charset=utf-8",
      "cache-control": "public, max-age=86400",
      "content-security-policy": `default-src 'none'; script-src '${READY_SCRIPT_HASH}'; style-src 'unsafe-inline'; img-src https://i.ytimg.com; frame-src https://www.youtube-nocookie.com https://player.vimeo.com https://player.twitch.tv https://clips.twitch.tv; frame-ancestors 'none'; base-uri 'none'; form-action 'none'`,
      "referrer-policy": "strict-origin-when-cross-origin",
      "x-content-type-options": "nosniff",
      "x-frame-options": "DENY",
    },
  });
}
