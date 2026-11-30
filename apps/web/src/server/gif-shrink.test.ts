import assert from "node:assert/strict";
import { test } from "vitest";
import { decodeGif, shrinkGif } from "../account/gif-shrink.ts";
import { MAX_GIF_BYTES } from "../account/pictures.ts";

type Colour = [number, number, number];

/**
 * An independent test writer: a 4-colour GIF whose LZW stream clears every
 * two pixels, so it barely compresses and large fixtures stay cheap to build.
 * `transparent` makes colour 3 transparent.
 */
function fixture(
  width: number,
  height: number,
  colours: Colour[],
  frames: { delay: number; pixel: (x: number, y: number) => number }[],
  transparent = false,
): Uint8Array {
  const bytes: number[] = [];
  const word = (value: number) => bytes.push(value & 0xff, value >> 8);
  bytes.push(...Buffer.from("GIF89a"));
  word(width);
  word(height);
  bytes.push(0xf1, 0, 0);
  for (const colour of colours) bytes.push(...colour);
  bytes.push(0x21, 0xff, 11, ...Buffer.from("NETSCAPE2.0"), 3, 1, 0, 0, 0);
  for (const frame of frames) {
    bytes.push(0x21, 0xf9, 4, transparent ? 0x09 : 0x04, frame.delay & 0xff, frame.delay >> 8, 3, 0, 0x2c);
    word(0);
    word(0);
    word(width);
    word(height);
    bytes.push(0, 2);
    const codes: number[] = [];
    let count = 0;
    for (let y = 0; y < height; y++)
      for (let x = 0; x < width; x++) {
        if (count++ % 2 === 0) codes.push(4);
        codes.push(frame.pixel(x, y));
      }
    codes.push(5);
    const data: number[] = [];
    let accumulator = 0;
    let bits = 0;
    for (const code of codes) {
      accumulator |= code << bits;
      bits += 3;
      while (bits >= 8) {
        data.push(accumulator & 0xff);
        accumulator >>= 8;
        bits -= 8;
      }
    }
    if (bits) data.push(accumulator);
    for (let at = 0; at < data.length; at += 255) {
      const block = data.slice(at, at + 255);
      bytes.push(block.length, ...block);
    }
    bytes.push(0);
  }
  bytes.push(0x3b);
  return new Uint8Array(bytes);
}

const palette: Colour[] = [
  [0x63, 0x7a, 0x43],
  [0xf1, 0xed, 0xe4],
  [0xb6, 0x4d, 0x32],
  [0x0c, 0x0d, 0x0f],
];

/** Quadrants that rotate each frame, so every frame differs. */
const quadrants = (width: number, height: number, count: number, delay = 7) =>
  Array.from({ length: count }, (_, frame) => ({
    delay,
    pixel: (x: number, y: number) => ((x < width / 2 ? 0 : 1) + (y < height / 2 ? 0 : 2) + frame) % 4,
  }));

function frames(bytes: Uint8Array) {
  const width = bytes[6] | (bytes[7] << 8);
  const decoded: { delay: number; rgba: Uint8ClampedArray }[] = [];
  decodeGif(bytes, (rgba, delay) => decoded.push({ delay, rgba: rgba.slice() }));
  const at = (frame: number, x: number, y: number) => [
    ...decoded[frame].rgba.subarray((y * width + x) * 4, (y * width + x) * 4 + 4),
  ];
  return { decoded, at, width };
}

const near = (actual: number[], expected: Colour, tolerance = 10) =>
  actual[3] === 255 && actual.slice(0, 3).every((value, index) => Math.abs(value - expected[index]) <= tolerance);

test("the decoder composites every frame with its delay", () => {
  const { decoded, at } = frames(fixture(8, 6, palette, quadrants(8, 6, 3, 12)));
  assert.equal(decoded.length, 3);
  assert.deepEqual(
    decoded.map((frame) => frame.delay),
    [12, 12, 12],
  );
  assert.deepEqual(at(0, 0, 0), [...palette[0], 255]);
  assert.deepEqual(at(1, 7, 5), [...palette[0], 255]); // (1 + 2 + 1) % 4
  assert.deepEqual(at(2, 7, 0), [...palette[3], 255]);
});

test("an oversized GIF shrinks to a 512 px square with every frame and its timing", () => {
  // 1000 × 800 × 14 frames: about 6 MB in this barely-compressed form.
  const input = fixture(1000, 800, palette, quadrants(1000, 800, 14));
  assert.ok(input.length > MAX_GIF_BYTES);
  const { bytes, edge } = shrinkGif(input, MAX_GIF_BYTES);
  assert.equal(edge, 512);
  assert.ok(bytes.length <= MAX_GIF_BYTES);
  assert.ok(bytes.length < 100_000, `${bytes.length} bytes: flat colour and unchanged areas compress`);
  assert.deepEqual([bytes[6] | (bytes[7] << 8), bytes[8] | (bytes[9] << 8)], [512, 512]);
  const { decoded, at } = frames(bytes);
  assert.equal(decoded.length, 14);
  assert.ok(decoded.every((frame) => frame.delay === 7));
  // Centre-cropped (100 px off each side), then halves stay halves.
  for (let frame = 0; frame < 14; frame++) {
    assert.ok(near(at(frame, 10, 10), palette[frame % 4]), `frame ${frame} top left`);
    assert.ok(near(at(frame, 500, 10), palette[(1 + frame) % 4]), `frame ${frame} top right`);
    assert.ok(near(at(frame, 10, 500), palette[(2 + frame) % 4]), `frame ${frame} bottom left`);
    assert.ok(near(at(frame, 500, 500), palette[(3 + frame) % 4]), `frame ${frame} bottom right`);
  }
});

test("a tight budget steps down in size, then keeps fewer frames that last as long", () => {
  const input = fixture(400, 400, palette, quadrants(400, 400, 16, 5));
  const roomy = shrinkGif(input, MAX_GIF_BYTES);
  assert.equal(roomy.edge, 384);
  const tight = shrinkGif(input, 3_000);
  assert.ok(tight.bytes.length <= 3_000);
  assert.equal(tight.edge, 128);
  const { decoded } = frames(tight.bytes);
  assert.ok(decoded.length < 16);
  assert.equal(
    decoded.reduce((total, frame) => total + frame.delay, 0),
    16 * 5,
    "the animation keeps its length",
  );
});

test("transparent pixels stay transparent in every frame", () => {
  const input = fixture(
    300,
    300,
    palette,
    [
      { delay: 4, pixel: (x) => (x < 150 ? 3 : 1) },
      { delay: 4, pixel: (x) => (x < 150 ? 1 : 3) },
    ],
    true,
  );
  const { bytes, edge } = shrinkGif(input, 1_000_000);
  assert.equal(edge, 256);
  const { at } = frames(bytes);
  assert.equal(at(0, 10, 128)[3], 0);
  assert.ok(near(at(0, 250, 128), palette[1]));
  assert.ok(near(at(1, 10, 128), palette[1]));
  assert.equal(at(1, 250, 128)[3], 0, "uncovered in the next frame, not left over");
});

test("truncated and non-GIF bytes fail instead of hanging", () => {
  const input = fixture(40, 40, palette, quadrants(40, 40, 2));
  assert.throws(() => shrinkGif(new Uint8Array([1, 2, 3]), 1000));
  const { decoded } = frames(input.subarray(0, input.length - 200));
  assert.ok(decoded.length >= 1);
});

test("an oversized GIF picked for a profile picture is shrunk, not refused", async () => {
  const { preparePicture } = await import("../account/picture-upload.ts");
  const input = fixture(1000, 800, palette, quadrants(1000, 800, 14));
  const prepared = await preparePicture(new Blob([input as BlobPart], { type: "image/gif" }));
  assert.deepEqual([prepared.contentType, prepared.width, prepared.height], ["image/gif", 512, 512]);
  assert.ok(prepared.blob.size <= MAX_GIF_BYTES);
});

test("an emoji GIF shrinks to 128 px within 256 KB even when a bigger edge would fit", () => {
  // 300 × 300 × 12 frames: far over 256 KB, though a 256 px version would fit.
  const input = fixture(300, 300, palette, quadrants(300, 300, 12));
  const budget = 256 * 1024;
  assert.ok(input.length > budget);
  const { bytes, edge } = shrinkGif(input, budget, 128);
  assert.equal(edge, 128);
  assert.ok(bytes.length <= budget);
  assert.deepEqual([bytes[6] | (bytes[7] << 8), bytes[8] | (bytes[9] << 8)], [128, 128]);
  const { decoded, at } = frames(bytes);
  assert.equal(decoded.length, 12);
  assert.ok(near(at(5, 120, 120), palette[(3 + 5) % 4]), "bottom right of frame 5");
});
