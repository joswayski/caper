# DPDFNet-8 48 kHz HR

CEVA Apache-2.0 model, pinned Hugging Face revision
`dd6818d00f50c836fed43a6243ebe49116de5964`.
SHA-256: `7b3afbb260a08fe9af3d16e3bda992971be1e7e951d1dee7c2d235f5c43f5631`.
Size: 14,857,107 bytes. Reproduce with `node scripts/vendor-dpdfnet.mjs 8`.
Use binary-safe copies when moving ONNX files; never round-trip through text.
Asset directories are immutable once served: a changed file gets a new
directory version.

Caper's own engine runs it (`../dpdfnet-engine-v1/`, the same code as the
native clients); the recurrent-state initialization comes from the model's
own metadata. The worklet here frames 48 kHz audio into 480-sample hops for
the worker, keeps a three-hop startup reserve and bypasses on a bounded
backlog when the device cannot sustain real-time inference. Voice-page
preparation initializes one unused worker for exclusive handoff to microphone
capture. No paid API or inference service.

DPDFNet-8 is the preferred microphone filter. On startup failure, runtime
failure or overload it falls back to DPDFNet-2 HR (`../dpdfnet2-v1/`), then
RNNoise, with browser suppression during transitions; startup fallbacks finish
before publication, runtime ones keep tracks live. Each engine gets one error
retry per capture; sustained overload skips retries.
