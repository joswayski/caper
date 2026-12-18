#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$ROOT/../../.." && pwd)"
SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
[[ -n "$SDK" ]] || { echo 'Set ANDROID_HOME to the Android SDK.' >&2; exit 1; }
for component in 'ndk/27.2.12479018' 'cmake/3.22.1'; do
  [[ -d "$SDK/$component" ]] || { echo "Install $component with sdkmanager first." >&2; exit 1; }
done
OUT="$ROOT/app/build/native-inputs"
mkdir -p "$OUT/assets" "$OUT/rnnoise"
# Earlier builds unpacked ONNX Runtime here; the app no longer ships it.
rm -rf "$OUT/ort" "$OUT/onnxruntime-android-1.23.2.aar" "$OUT/assets/LICENSE-ONNXRuntime.txt" "$OUT/assets/NOTICE-ONNXRuntime.txt"
MODEL="$REPO/apps/web/public/audio/dpdfnet8-v2/dpdfnet8_48khz_hr.onnx"
echo "7b3afbb260a08fe9af3d16e3bda992971be1e7e951d1dee7c2d235f5c43f5631  $MODEL" | sha256sum -c -
cp "$MODEL" "$OUT/assets/dpdfnet8_48khz_hr.onnx"
cp "$(dirname "$MODEL")/LICENSE-APACHE-2.0" "$OUT/assets/LICENSE-DPDFNet.txt"
# Web's speaker test sound, played by SpeakerTest.
cp "$REPO/apps/web/public/audio/speaker-test.wav" "$OUT/assets/speaker-test.wav"

RN="$OUT/rnnoise"
if [[ ! -f "$RN/src/rnnoise_data.c" ]]; then
  SRC="$OUT/rnnoise-source.tar.gz"
  WEIGHTS="$OUT/rnnoise-model.tar.gz"
  curl -fLsS --retry 6 --retry-delay 5 --retry-all-errors 'https://github.com/xiph/rnnoise/archive/70f1d256acd4b34a572f999a05c87bf00b67730d.tar.gz' -o "$SRC"
  echo "f61ee0b3f4c4cd337303e003d333357c5eaf25ef5d75a742109ee59e9a0a3932  $SRC" | sha256sum -c -
  tar -xzf "$SRC" -C "$RN" --strip-components=1
  curl -fLsS --retry 6 --retry-delay 5 --retry-all-errors 'https://media.xiph.org/rnnoise/models/rnnoise_data-0a8755f8e2d834eff6a54714ecc7d75f9932e845df35f8b59bc52a7cfe6e8b37.tar.gz' -o "$WEIGHTS"
  echo "0a8755f8e2d834eff6a54714ecc7d75f9932e845df35f8b59bc52a7cfe6e8b37  $WEIGHTS" | sha256sum -c -
  tar -xzf "$WEIGHTS" -C "$RN" src/rnnoise_data.c src/rnnoise_data.h
fi
test -s "$RN/COPYING"
cp "$RN/COPYING" "$OUT/assets/LICENSE-RNNoise.txt"

# The AVIF photo encoder's native inputs, built by the same CMake step (release.yml runs this script).
bash "$ROOT/prepare-avif.sh"
