# DPDFNet engine (browser)

`caper_denoise.wasm` is Caper's own DPDFNet inference engine, the same Rust
code every native client links (`apps/native/denoise`), built for WebAssembly
with SIMD. It imports nothing; `worker.js` copies a model into it, creates one
denoiser per capture and passes each 10 ms hop through it. The models stay in
`../dpdfnet8-v2/` and `../dpdfnet2-v1/`, unchanged.

Rebuild after any change to `apps/native/denoise` (the build is reproducible;
CI fails when the committed file differs from a fresh one):

```sh
cd apps/native/denoise
cargo build --locked --release -p caper-denoise-wasm --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/caper_denoise_wasm.wasm \
  ../../web/public/audio/dpdfnet-engine-v1/caper_denoise.wasm
```

Served files are immutable: a changed engine or worker goes in a new
`dpdfnet-engine-vN` directory, and the references in
`apps/web/src/media/dpdfnet-preparation.ts` move with it.
