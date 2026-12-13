import assert from "node:assert/strict";
import { createHmac } from "node:crypto";
import { test } from "vitest";
import worker, { loopingGifHead, sign } from "./worker.mjs";

const SECRET = "0123456789abcdef0123456789abcdef";

// Fake R2 binding with the subset of the Workers API the Worker uses.
function bucket(objects) {
  const metadata = (key) => ({
    size: objects[key].body.length,
    httpEtag: `"${key}"`,
    writeHttpMetadata(headers) {
      for (const [name, value] of Object.entries(objects[key].headers)) headers.set(name, value);
    },
  });
  return {
    async head(key) {
      return objects[key] ? metadata(key) : null;
    },
    async get(key, { range } = {}) {
      if (!objects[key]) return null;
      const body = objects[key].body;
      const header = range?.get?.("range");
      const suffix = header && /^bytes=-(\d+)$/.exec(header);
      if (suffix) {
        // R2 echoes a suffix request as `{suffix}`, without an offset.
        const length = Math.min(Number(suffix[1]), body.length);
        return { ...metadata(key), range: { suffix: Number(suffix[1]) }, body: body.slice(body.length - length) };
      }
      const open = header && /^bytes=(\d+)-$/.exec(header);
      if (open && Number(open[1]) >= body.length) {
        throw new Error("get: The requested range is not satisfiable (10039)");
      }
      const match = header && /^bytes=(\d+)-(\d+)$/.exec(header);
      if (match) {
        const offset = Number(match[1]);
        const length = Number(match[2]) - offset + 1;
        return { ...metadata(key), range: { offset, length }, body: body.slice(offset, offset + length) };
      }
      return { ...metadata(key), body };
    },
  };
}

// A 1 × 1 GIF89a with a two-colour table and one frame, after `extensions`.
function gif(extensions = []) {
  return new Uint8Array([
    ...new TextEncoder().encode("GIF89a"),
    // Logical screen, then the colour table.
    1,
    0,
    1,
    0,
    0x80,
    0,
    0,
    0,
    0,
    0,
    255,
    255,
    255,
    ...extensions,
    // The frame and the trailer.
    0x2c,
    0,
    0,
    0,
    0,
    1,
    0,
    1,
    0,
    0,
    2,
    2,
    0x44,
    0x01,
    0,
    0x3b,
  ]);
}
const netscape = (count) => [0x21, 0xff, 11, ...new TextEncoder().encode("NETSCAPE2.0"), 3, 1, count, 0, 0];

const env = {
  ASSET_CDN_SIGNING_SECRET: SECRET,
  MEDIA: bucket({
    "original/abc": {
      body: new TextEncoder().encode("0123456789"),
      headers: { "content-type": "image/png", "content-disposition": 'attachment; filename="a.png"' },
    },
    "preview/abc": {
      body: new TextEncoder().encode("preview"),
      headers: { "content-type": "image/png" },
    },
    "staging/original/abc": {
      body: new TextEncoder().encode("private camera metadata"),
      headers: { "content-type": "video/mp4" },
    },
    "original/doc": {
      body: new TextEncoder().encode("<html>"),
      headers: { "content-type": "text/html", "content-disposition": 'attachment; filename="page.html"' },
    },
    "original/once": { body: gif(), headers: { "content-type": "image/gif" } },
    "original/five": { body: gif(netscape(5)), headers: { "content-type": "image/gif" } },
    "original/pdf": {
      body: new TextEncoder().encode("%PDF-1.7"),
      headers: { "content-type": "application/pdf", "content-disposition": 'attachment; filename="notes.pdf"' },
    },
  }),
};

async function signed(
  key,
  expires = Math.floor(Date.now() / 1000) + 3600,
  path = key.replace(/^original\//, "assets/"),
) {
  return `https://cdn.test/${path}?exp=${expires}&sig=${await sign(SECRET, key, expires)}`;
}

test("signatures match the API's HMAC-SHA256 of key and expiry", async () => {
  const expected = createHmac("sha256", SECRET).update("original/abc\n172800").digest("base64url");
  // Same vector as apps/api/src/assets/tests.rs.
  assert.equal(expected, "2GDNk1-0tzBzLEfmuQIvaGGFQ3ItbeJMj8gWdbnL8Ck");
  assert.equal(await sign(SECRET, "original/abc", 172800), expected);
});

test("assets, legacy originals and previews stream the correct media inline", async () => {
  for (const [key, path, body] of [
    ["original/abc", "assets/abc", "0123456789"],
    ["original/abc", "original/abc", "0123456789"],
    ["preview/abc", "preview/abc", "preview"],
  ]) {
    const response = await worker.fetch(new Request(await signed(key, undefined, path)), env);
    assert.equal(response.status, 200, path);
    assert.equal(response.headers.get("content-type"), "image/png");
    assert.equal(response.headers.get("content-disposition"), "inline");
    assert.equal(response.headers.get("x-content-type-options"), "nosniff");
    // Cached no longer than the URL's own remaining lifetime (an hour here).
    assert.match(response.headers.get("cache-control"), /^private, max-age=(3599|3600), immutable$/);
    assert.equal(response.headers.get("access-control-allow-origin"), "*");
    assert.equal(await response.text(), body);
  }
});

test("other types download as opaque bytes with their name", async () => {
  const response = await worker.fetch(new Request(await signed("original/doc")), env);
  assert.equal(response.headers.get("content-type"), "application/octet-stream");
  assert.equal(response.headers.get("content-disposition"), 'attachment; filename="page.html"');
});

test("PDFs open in a browser tab with their name and without a page sandbox", async () => {
  const response = await worker.fetch(new Request(await signed("original/pdf")), env);
  assert.equal(response.headers.get("content-type"), "application/pdf");
  assert.equal(response.headers.get("content-disposition"), 'inline; filename="notes.pdf"');
  assert.equal(response.headers.get("x-content-type-options"), "nosniff");
  assert.equal(response.headers.get("content-security-policy"), null);
});

test("ranges return partial content for video seeking", async () => {
  const response = await worker.fetch(
    new Request(await signed("original/abc"), { headers: { range: "bytes=2-5" } }),
    env,
  );
  assert.equal(response.status, 206);
  assert.equal(response.headers.get("content-range"), "bytes 2-5/10");
  assert.equal(await response.text(), "2345");
});

test("a range past the end is refused as unsatisfiable, not as a server error", async () => {
  const response = await worker.fetch(
    new Request(await signed("original/abc"), { headers: { range: "bytes=10-" } }),
    env,
  );
  assert.equal(response.status, 416);
  assert.equal(response.headers.get("content-range"), "bytes */10");
  assert.equal(response.headers.get("cache-control"), "no-store");
});

test("browser caching never outlives the signature, and stops at a day", async () => {
  const now = Math.floor(Date.now() / 1000);
  const response = await worker.fetch(new Request(await signed("original/abc", now + 2 * 24 * 3600)), env);
  assert.equal(response.headers.get("cache-control"), "private, max-age=86400, immutable");
});

test("suffix ranges report the bytes actually returned", async () => {
  for (const [range, contentRange, body] of [
    ["bytes=-4", "bytes 6-9/10", "6789"],
    ["bytes=-20", "bytes 0-9/10", "0123456789"],
  ]) {
    const response = await worker.fetch(new Request(await signed("original/abc"), { headers: { range } }), env);
    assert.equal(response.status, 206);
    assert.equal(response.headers.get("content-range"), contentRange);
    assert.equal(response.headers.get("content-length"), String(body.length));
    assert.equal(await response.text(), body);
  }
});

test("tampered, expired, overlong, foreign-key and unknown requests are refused", async () => {
  const now = Math.floor(Date.now() / 1000);
  const good = new URL(await signed("original/abc"));
  const tampered = new URL(good);
  tampered.searchParams.set("exp", String(now + 7200));
  const otherKey = new URL(good);
  otherKey.pathname = "/preview/abc";
  for (const url of [
    tampered,
    otherKey,
    await signed("assets/abc"),
    await signed("staging/original/abc"),
    await signed("staging/preview/abc"),
    await signed("original/abc", now - 1),
    await signed("original/abc", now + 4 * 24 * 3600),
    "https://cdn.test/assets/abc",
    "https://cdn.test/other/abc?exp=1&sig=x",
    await signed("original/missing"),
  ]) {
    assert.equal((await worker.fetch(new Request(url), env)).status, 404, String(url));
  }
  assert.equal((await worker.fetch(new Request(good, { method: "PUT", body: "x" }), env)).status, 405);
});

test("HEAD reports size without a body", async () => {
  const response = await worker.fetch(new Request(await signed("original/abc"), { method: "HEAD" }), env);
  assert.equal(response.status, 200);
  assert.equal(response.headers.get("content-length"), "10");
});

test("GIFs are served looping forever, whatever loop count they were uploaded with", async () => {
  // No loop extension (plays once in browsers): one is added after the colour table.
  const once = await worker.fetch(new Request(await signed("original/once")), env);
  const added = new Uint8Array(await once.arrayBuffer());
  assert.deepEqual([...added], [...gif(netscape(0))]);
  assert.equal(once.headers.get("content-length"), String(added.length));
  assert.equal(once.headers.get("etag"), 'W/"original/once"');
  // A finite count becomes 0 (forever); nothing else changes.
  const five = await worker.fetch(new Request(await signed("original/five")), env);
  assert.deepEqual([...new Uint8Array(await five.arrayBuffer())], [...gif(netscape(0))]);
  // A range is ignored: offsets into the stored GIF don't match the served one.
  const ranged = await worker.fetch(
    new Request(await signed("original/once"), { headers: { range: "bytes=0-3" } }),
    env,
  );
  assert.equal(ranged.status, 200);
  assert.deepEqual([...new Uint8Array(await ranged.arrayBuffer())], [...gif(netscape(0))]);
  // Other types are untouched.
  const png = await worker.fetch(new Request(await signed("original/abc")), env);
  assert.equal(await png.text(), "0123456789");
});

test("legacy cached GIF bypass cancels the unread body", async () => {
  let canceled = false;
  const legacy = new Response(
    new ReadableStream({
      cancel() {
        canceled = true;
      },
    }),
    { headers: { "content-type": "image/gif" } },
  );
  const prevCaches = globalThis.caches;
  globalThis.caches = {
    default: {
      async match() {
        return legacy;
      },
      async put() {},
    },
  };
  try {
    const response = await worker.fetch(new Request(await signed("original/once")), env);
    assert.equal(response.status, 200);
    assert.equal(response.headers.get("x-caper-gif-loop"), "1");
    assert.equal(canceled, true);
    assert.deepEqual([...new Uint8Array(await response.arrayBuffer())], [...gif(netscape(0))]);
  } finally {
    globalThis.caches = prevCaches;
  }
});

test("zero-length suffix ranges return 416 instead of an invalid content-range", async () => {
  const response = await worker.fetch(
    new Request(await signed("original/abc"), { headers: { range: "bytes=-0" } }),
    env,
  );
  assert.equal(response.status, 416);
  assert.equal(response.headers.get("content-range"), "bytes */10");
  assert.equal(response.headers.get("cache-control"), "no-store");
});

test("edge cache serves HEAD without hitting R2 and cancels the cached body", async () => {
  const prevCaches = globalThis.caches;
  let headCalls = 0;
  let cancelledHead = false;
  const cachedResponses = new Map();
  globalThis.caches = {
    default: {
      async match(req) {
        return cachedResponses.get(req.url) ?? null;
      },
      async put() {},
    },
  };
  try {
    const countingEnv = {
      ...env,
      MEDIA: {
        ...env.MEDIA,
        async head(key) {
          headCalls += 1;
          return env.MEDIA.head(key);
        },
      },
    };
    cachedResponses.set(
      "https://cdn.test/original/abc",
      new Response(
        new ReadableStream({
          cancel() {
            cancelledHead = true;
          },
        }),
        { headers: { "content-type": "image/png", "content-length": "10", etag: '"original/abc"' } },
      ),
    );
    const head = await worker.fetch(new Request(await signed("original/abc"), { method: "HEAD" }), countingEnv);
    assert.equal(head.status, 200);
    assert.equal(head.headers.get("content-length"), "10");
    assert.equal(headCalls, 0);
    assert.equal(cancelledHead, true);
  } finally {
    globalThis.caches = prevCaches;
  }
});

test("signingKey evicts rejected importKey promises from its cache", async () => {
  const originalImportKey = crypto.subtle.importKey.bind(crypto.subtle);
  let calls = 0;
  crypto.subtle.importKey = (...args) => {
    calls += 1;
    if (calls === 1) return Promise.reject(new Error("transient key failure"));
    return originalImportKey(...args);
  };
  try {
    await assert.rejects(sign("ephemeral-secret-1", "original/abc", 172800), /transient key failure/);
    const sig = await sign("ephemeral-secret-1", "original/abc", 172800);
    assert.equal(sig.length, 43);
    assert.equal(calls, 2);
  } finally {
    crypto.subtle.importKey = originalImportKey;
  }
});

test("loopingGifHead returns null when the GIF already loops forever", () => {
  assert.equal(loopingGifHead(gif(netscape(0))), null);
  const patched = loopingGifHead(gif(netscape(5)));
  assert.ok(patched);
  assert.deepEqual([...patched], [...gif(netscape(0))]);
});

test("ranged GIF requests hit edge cache directly without R2 GETs while ranged PNGs still return 206", async () => {
  const prevCaches = globalThis.caches;
  let getCalls = 0;
  let canceledPng = false;
  const cachedResponses = new Map();
  globalThis.caches = {
    default: {
      async match(req) {
        const entry = cachedResponses.get(req.url);
        return entry ? entry() : null;
      },
      async put() {},
    },
  };
  try {
    const countingEnv = {
      ...env,
      MEDIA: {
        ...env.MEDIA,
        async get(key, opts) {
          getCalls += 1;
          return env.MEDIA.get(key, opts);
        },
      },
    };
    const looped = gif(netscape(0));
    cachedResponses.set("https://cdn.test/original/once", () => {
      return new Response(looped, {
        headers: {
          "content-type": "image/gif",
          "content-length": String(looped.length),
          etag: 'W/"original/once"',
          "x-caper-gif-loop": "1",
        },
      });
    });
    cachedResponses.set("https://cdn.test/original/abc", () => {
      return new Response(
        new ReadableStream({
          cancel() {
            canceledPng = true;
          },
        }),
        { headers: { "content-type": "image/png", "content-length": "10", etag: '"original/abc"' } },
      );
    });

    const rangedGif = await worker.fetch(
      new Request(await signed("original/once"), { headers: { range: "bytes=0-3" } }),
      countingEnv,
    );
    assert.equal(rangedGif.status, 200);
    assert.equal(getCalls, 0);
    assert.deepEqual([...new Uint8Array(await rangedGif.arrayBuffer())], [...looped]);

    const rangedPng = await worker.fetch(
      new Request(await signed("original/abc"), { headers: { range: "bytes=2-5" } }),
      countingEnv,
    );
    assert.equal(rangedPng.status, 206);
    assert.equal(rangedPng.headers.get("content-range"), "bytes 2-5/10");
    assert.equal(await rangedPng.text(), "2345");
    assert.equal(getCalls, 1);
    assert.equal(canceledPng, true);
  } finally {
    globalThis.caches = prevCaches;
  }
});
