# DPDFNet-2 48 kHz HR fallback

CEVA Apache-2.0 model, pinned Hugging Face revision
`dd6818d00f50c836fed43a6243ebe49116de5964`, `onnx/dpdfnet2_48khz_hr.onnx`.
SHA-256: `7f0575a5cec0ba4ffd8f8bd657e06d007e4ccdd955d76faab922b9d3291dc14b`.
Size: 10,493,337 bytes. Reproduce with `node scripts/vendor-dpdfnet.mjs 2`.
Its recurrent state (56,436 values, initialized from the model's metadata) is
not interchangeable with 8 HR's.

Runs on the same engine (`../dpdfnet-engine-v1/worker.js?model=2`) and worklet
as DPDFNet-8. Both models use 48 kHz mono, 960-point FFT and 480-sample hops.
Upstream lists 2.42G MACs for 2 HR versus 7.17G for 8 HR.

Loaded after DPDFNet-8 exhausts its single error retry or encounters sustained
backlog. 2 HR also gets one error retry before RNNoise; overload skips retries.
Each capture starts with 8 HR; recovery
does not automatically upgrade mid-capture. All processing stays on-device.
