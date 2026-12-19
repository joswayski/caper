#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$ROOT/../../.." && pwd)"

# Release and TestFlight builds share this generated configuration. Debug builds
# deliberately keep an empty revision and never fetch production release notes.
revision="${CAPER_RELEASE_SHA:-$(git -C "$REPO" rev-parse HEAD)}"
[[ "$revision" =~ ^[0-9a-f]{40}$ ]] || { echo "CAPER_RELEASE_SHA must be a full lowercase source SHA." >&2; exit 2; }
mkdir -p "$ROOT/.build"
printf 'CAPER_SOURCE_REVISION = %s\n' "$revision" > "$ROOT/.build/SourceRevision.xcconfig"

FONT_RESOURCES="$ROOT/Resources/Fonts"
rm -rf "$FONT_RESOURCES"
mkdir -p "$FONT_RESOURCES"
for file in Figtree-Regular.ttf Figtree-Medium.ttf Figtree-Bold.ttf Figtree-Black.ttf Nunito-Bold.ttf Nunito-ExtraBold.ttf PaperMono-Regular.ttf PaperMono-Medium.ttf PaperMono-Bold.ttf; do
  cp "$REPO/shared/fonts/$file" "$FONT_RESOURCES/$file"
done
cp "$REPO/shared/fonts/OFL.txt" "$FONT_RESOURCES/Fonts-OFL.txt"

# Native CPU inference runs from the app bundle, never a runtime network fetch:
# the DPDFNet model below and Caper's own engine in CaperMobile.xcframework.
test "$(shasum -a 256 "$REPO/apps/web/public/audio/dpdfnet8-v2/dpdfnet8_48khz_hr.onnx" | cut -d ' ' -f 1)" = \
  7b3afbb260a08fe9af3d16e3bda992971be1e7e951d1dee7c2d235f5c43f5631

# The native RNNoise fallback is built from exact upstream C sources and its
# matching model. Neither engine downloads code or weights when the app runs.
RN_DIR="$ROOT/.build/rnnoise"
if [[ ! -f "$RN_DIR/src/rnnoise_data.c" ]]; then
  mkdir -p "$RN_DIR"
  curl -fLsS --retry 6 --retry-delay 5 --retry-all-errors 'https://github.com/xiph/rnnoise/archive/70f1d256acd4b34a572f999a05c87bf00b67730d.tar.gz' -o "$ROOT/.build/rnnoise-source.tar.gz"
  echo "f61ee0b3f4c4cd337303e003d333357c5eaf25ef5d75a742109ee59e9a0a3932  $ROOT/.build/rnnoise-source.tar.gz" | shasum -a 256 -c -
  tar -xzf "$ROOT/.build/rnnoise-source.tar.gz" -C "$RN_DIR" --strip-components=1
  curl -fLsS --retry 6 --retry-delay 5 --retry-all-errors 'https://media.xiph.org/rnnoise/models/rnnoise_data-0a8755f8e2d834eff6a54714ecc7d75f9932e845df35f8b59bc52a7cfe6e8b37.tar.gz' -o "$ROOT/.build/rnnoise-model.tar.gz"
  echo "0a8755f8e2d834eff6a54714ecc7d75f9932e845df35f8b59bc52a7cfe6e8b37  $ROOT/.build/rnnoise-model.tar.gz" | shasum -a 256 -c -
  tar -xzf "$ROOT/.build/rnnoise-model.tar.gz" -C "$RN_DIR" src/rnnoise_data.c src/rnnoise_data.h
fi
test -f "$RN_DIR/COPYING"

# AVIF photo encoding: libavif 1.4.2 with aom 3.15.1's encoder as one static
# XCFramework, built from SHA-256-pinned upstream sources and smoke-tested on
# every slice by joswayski/libavif-apple (Neon on arm64, SSE/AVX on x86_64).
# The bundled licence texts must be the ones that release ships.
AVIF_RELEASE=libavif-1.4.2-aom-3.15.1-r2
AVIF_ZIP_SHA=d42a48c0dc0aa2c4efbbb213dc925fcb4bfdc8f9865ed8f4074ab4dc348fd579
AVIF_DIR="$ROOT/.build/libavif-1.4.2"
AVIF_ZIP="$ROOT/.build/$AVIF_RELEASE.zip"
if [[ ! -f "$AVIF_DIR/libavif.xcframework/Info.plist" || "$(cat "$AVIF_DIR/release.txt" 2>/dev/null)" != "$AVIF_RELEASE" ]]; then
  mkdir -p "$ROOT/.build"
  curl -fLsS --retry 6 --retry-delay 5 --retry-all-errors "https://github.com/joswayski/libavif-apple/releases/download/$AVIF_RELEASE/libavif.xcframework.zip" -o "$AVIF_ZIP"
  echo "$AVIF_ZIP_SHA  $AVIF_ZIP" | shasum -a 256 -c -
  rm -rf "$AVIF_DIR"
  mkdir -p "$AVIF_DIR"
  unzip -q "$AVIF_ZIP" -d "$AVIF_DIR"
  echo "$AVIF_RELEASE" >"$AVIF_DIR/release.txt"
fi
test -f "$AVIF_DIR/libavif.xcframework/Info.plist"
for license in libavif-LICENSE.txt libaom-LICENSE.txt libaom-PATENTS.txt; do
  cmp -s "$AVIF_DIR/$license" "$ROOT/Resources/$license" || { echo "Resources/$license differs from $AVIF_RELEASE's; copy it from $AVIF_DIR." >&2; exit 1; }
done

# Shared Rust logic (apps/native/mobile) for every Apple slice, linked statically into CaperCore.
bash "$REPO/apps/native/mobile/build-apple.sh" "$ROOT/.build/CaperMobile.xcframework"

XCODEGEN_COMMIT=21ac9944b0ab546a07422dbed86f33dd2ebd76f8
XCODEGEN="$ROOT/.build/xcodegen-$XCODEGEN_COMMIT"
if [[ ! -d "$XCODEGEN/.git" ]]; then
  rm -rf "$XCODEGEN"
  git clone --quiet https://github.com/yonaskolb/XcodeGen.git "$XCODEGEN"
fi
git -C "$XCODEGEN" checkout --quiet --detach "$XCODEGEN_COMMIT"
test "$(git -C "$XCODEGEN" rev-parse HEAD)" = "$XCODEGEN_COMMIT"
# Share extensions (docs/media.md, "Sharing into Caper"). The Mac one needs no
# registration (Developer ID, team-prefixed App Group). The iPhone one stays off
# until its App ID and App Group are registered for the team, and so does the
# iPhone screen-sharing extension (docs/media.md, "Screen sharing").
export CAPER_MAC_SHARE_EXTENSION="${CAPER_MAC_SHARE_EXTENSION:-true}"
export CAPER_IOS_SHARE_EXTENSION="${CAPER_IOS_SHARE_EXTENSION:-false}"
export CAPER_IOS_BROADCAST_EXTENSION="${CAPER_IOS_BROADCAST_EXTENSION:-false}"
swift run --package-path "$XCODEGEN" xcodegen --spec "$ROOT/project.yml" --project "$ROOT"
