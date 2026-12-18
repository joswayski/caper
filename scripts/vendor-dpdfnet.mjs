import { createHash } from "node:crypto";
import { mkdir, writeFile } from "node:fs/promises";

const revision = "dd6818d00f50c836fed43a6243ebe49116de5964";
const profile = process.argv[2] ?? "8";
if (!["8", "2"].includes(profile)) throw new Error("Supported DPDFNet profiles: 8, 2");
const filename = `dpdfnet${profile}_48khz_hr.onnx`;
const destination = new URL(
  `../apps/web/public/audio/dpdfnet${profile}-${profile === "8" ? "v2" : "v1"}/`,
  import.meta.url,
);
await mkdir(destination, { recursive: true });
const response = await fetch(
  `https://huggingface.co/Ceva-IP/DPDFNet/resolve/${revision}/onnx/${filename}?download=true`,
  { signal: AbortSignal.timeout(60_000) },
);
if (!response.ok) throw new Error(`model download failed: ${response.status}`);
const model = Buffer.from(await response.arrayBuffer());
const hash =
  profile === "8"
    ? "7b3afbb260a08fe9af3d16e3bda992971be1e7e951d1dee7c2d235f5c43f5631"
    : "7f0575a5cec0ba4ffd8f8bd657e06d007e4ccdd955d76faab922b9d3291dc14b";
if (createHash("sha256").update(model).digest("hex") !== hash) throw new Error("model checksum mismatch");
await writeFile(new URL(filename, destination), model);
for (const [name, url, hash] of [
  [
    "LICENSE-APACHE-2.0",
    "https://raw.githubusercontent.com/ceva-ip/DPDFNet/1333776d470f01ecf4a533f098f4e8aeb3d00b89/LICENSE",
    "c71d239df91726fc519c6eb72d318ec65820627232b2f796219e87dcf35d0ab4",
  ],
]) {
  const response = await fetch(url, { signal: AbortSignal.timeout(30_000) });
  if (!response.ok) throw new Error(`License download failed: ${response.status}`);
  const bytes = Buffer.from(await response.arrayBuffer());
  if (createHash("sha256").update(bytes).digest("hex") !== hash) throw new Error("License checksum mismatch");
  await writeFile(new URL(name, destination), bytes);
}
