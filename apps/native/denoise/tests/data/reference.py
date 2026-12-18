# Regenerates the ONNX Runtime reference the parity test compares against:
#   uv run --locked --only-group audio python apps/native/denoise/tests/data/reference.py p232_005.wav
# where p232_005.wav is from the VoiceBank+DEMAND noisy test set at 48 kHz
# (https://doi.org/10.7488/ds/2117, CC BY 4.0). Writes speech-noise.s16 (the
# clip) and ort-dpdfnet8.f32 / ort-dpdfnet2.f32: ONNX Runtime's output through
# an independent NumPy STFT with the same framing as src/stft.rs.
import sys
import wave
from pathlib import Path

import numpy as np
import onnxruntime as ort

N, HOP, BINS = 960, 480, 481
START, HOPS = 12_000, 80  # 0.25 s in: noise, then speech onset; 0.8 s
here = Path(__file__).parent
models = here.parents[3] / "web" / "public" / "audio"

with wave.open(sys.argv[1]) as clip:
    assert clip.getframerate() == 48_000 and clip.getnchannels() == 1 and clip.getsampwidth() == 2
    pcm = np.frombuffer(clip.readframes(clip.getnframes()), "<i2")[START : START + HOPS * HOP]
pcm.astype("<i2").tofile(here / "speech-noise.s16")
x = (pcm / 32768).astype(np.float32)
window = np.sin(np.pi / 2 * np.sin(np.pi * (np.arange(N) + 0.5) / N) ** 2).astype(np.float32)

for name, path in [
    ("dpdfnet8", "dpdfnet8-v2/dpdfnet8_48khz_hr.onnx"),
    ("dpdfnet2", "dpdfnet2-v1/dpdfnet2_48khz_hr.onnx"),
]:
    options = ort.SessionOptions()
    options.intra_op_num_threads = options.inter_op_num_threads = 1
    options.graph_optimization_level = ort.GraphOptimizationLevel.ORT_ENABLE_ALL
    session = ort.InferenceSession(str(models / path), options, providers=["CPUExecutionProvider"])
    meta = session.get_modelmeta().custom_metadata_map
    state = np.zeros(int(meta["state_size"]), np.float32)
    erb = np.array(meta["erb_norm_init"].split(","), np.float32)
    spec_norm = np.array(meta["spec_norm_init"].split(","), np.float32)
    state[: len(erb)] = erb
    offset = int(meta["erb_norm_state_size"])
    state[offset : offset + len(spec_norm)] = spec_norm
    analysis = np.zeros(N, np.float32)
    ola = np.zeros(N, np.float32)
    out = np.zeros(HOPS * HOP, np.float32)
    for h in range(HOPS):
        analysis = np.concatenate([analysis[HOP:], x[h * HOP : (h + 1) * HOP]])
        spectrum = np.fft.fft((analysis * window).astype(np.float64))[:BINS]
        spec = np.stack([spectrum.real, spectrum.imag], -1).astype(np.float32).reshape(1, 1, BINS, 2)
        enhanced, state = session.run(None, {"spec": spec, "state_in": state})
        enhanced = enhanced.reshape(BINS, 2).astype(np.float64)
        frame = np.fft.irfft(enhanced[:, 0] + 1j * enhanced[:, 1], N).astype(np.float32) * window
        out[h * HOP : (h + 1) * HOP] = ola[:HOP] + frame[:HOP]
        ola = np.concatenate([ola[HOP:] + frame[HOP:], np.zeros(HOP, np.float32)])
    out[:HOP] = 0  # the first hop is silent, as in src/stft.rs
    out.astype("<f4").tofile(here / f"ort-{name}.f32")
