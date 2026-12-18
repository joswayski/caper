#!/usr/bin/env bash
set -euo pipefail

if [[ "$(uname -m)" != "x86_64" ]]; then
  echo "Caper-linux-x64 packages require an x86_64 Linux build host." >&2
  exit 2
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
native="$root/apps/native/desktop"
default_jobs="$(nproc 2>/dev/null || echo 4)"
if (( default_jobs > 8 )); then default_jobs=8; fi
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-$default_jobs}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$native/target}"
export CC="${CC:-clang-21}"
export CXX="${CXX:-clang++-21}"
if command -v clang-21 >/dev/null 2>&1 && command -v lld-21 >/dev/null 2>&1; then
  export RUSTFLAGS="${RUSTFLAGS:+${RUSTFLAGS} }-C linker=clang-21 -C link-arg=-fuse-ld=lld-21"
fi
export LK_CUSTOM_WEBRTC="${LK_CUSTOM_WEBRTC:-$(python3 "$native/voice-spike/fetch_libwebrtc.py" --platform linux)}"

# Official ONNX Runtime 1.23.2 from Microsoft's NuGet package, pinned
# independently of the Rust ort wrapper. Its linux-x64 library is the same file
# as the GitHub release's. Never execute or package an unchecked download. Keep
# it out of git. The license and notices are the copies vendored for web.
ort_archive="$CARGO_TARGET_DIR/microsoft.ml.onnxruntime.1.23.2.nupkg"
ort_dir="$CARGO_TARGET_DIR/onnxruntime-linux-x64-1.23.2"
ort_notices="$root/apps/web/public/audio/dpdfnet8-v2"
mkdir -p "$CARGO_TARGET_DIR"
if [[ ! -f "$ort_archive" ]]; then
  curl -fL --retry 6 --retry-delay 5 --retry-all-errors -o "$ort_archive" 'https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/1.23.2/microsoft.ml.onnxruntime.1.23.2.nupkg'
fi
echo '25fe172f7fcdf34f2b5b02c8b997f6b88abc282956849d4af4335af23d0c4e4a  '"$ort_archive" | sha256sum --check --status
mkdir -p "$ort_dir/lib"
python3 -c 'import shutil, sys, zipfile; shutil.copyfileobj(zipfile.ZipFile(sys.argv[1]).open(sys.argv[2]), open(sys.argv[3], "wb"))' \
  "$ort_archive" runtimes/linux-x64/native/libonnxruntime.so "$ort_dir/lib/libonnxruntime.so.1.23.2"
echo '13ab8084954fa4a47c777880180b90810d6020f021441395712b48a75b74c68b  '"$ort_dir/lib/libonnxruntime.so.1.23.2" | sha256sum --check --status
export CAPER_ONNXRUNTIME_LIBRARY="$ort_dir/lib/libonnxruntime.so.1.23.2"
echo '7b3afbb260a08fe9af3d16e3bda992971be1e7e951d1dee7c2d235f5c43f5631  '"$root/apps/web/public/audio/dpdfnet8-v2/dpdfnet8_48khz_hr.onnx" | sha256sum --check --status

# Caper's trimmed static FFmpeg (joswayski/ffmpeg-desktop, GPL-2.0-or-later),
# run as a separate program to compress videos, play them in the app and decode
# AVIF/HEIC originals. That repo's CI smoke-tests the app's exact commands.
ffmpeg_release=ffmpeg-9.0.2-r2
ffmpeg_archive="$CARGO_TARGET_DIR/ffmpeg-desktop-linux-x64-$ffmpeg_release.zip"
ffmpeg_dir="$CARGO_TARGET_DIR/ffmpeg-desktop-linux-x64-$ffmpeg_release"
if [[ ! -f "$ffmpeg_archive" ]]; then
  curl -fL --retry 6 --retry-delay 5 --retry-all-errors -o "$ffmpeg_archive" "https://github.com/joswayski/ffmpeg-desktop/releases/download/$ffmpeg_release/ffmpeg-desktop-linux-x64.zip"
fi
echo 'adeede9c943a94f7d32b682057c7e59a6bce2ab8da8335c4d70288faada3b7ab  '"$ffmpeg_archive" | sha256sum --check --status
rm -rf "$ffmpeg_dir"
python3 -m zipfile -e "$ffmpeg_archive" "$ffmpeg_dir"
chmod 0755 "$ffmpeg_dir/ffmpeg"
"$ffmpeg_dir/ffmpeg" -hide_banner -version | sed -n 1p

# Linux ships the GTK 4 client (apps/native/linux, package caper-linux) under
# the earlier desktop client's name and layout (caper-desktop), so installs,
# the updater, launchers and launch at login carry over.
# A release runs the checks and the packaging as two jobs side by side
# (CAPER_DESKTOP_STAGE=checks or package), so the tests gate publishing without
# delaying the packages. Without it, this script does both.
if [[ "${CAPER_DESKTOP_STAGE:-}" != package ]]; then
  cargo fmt --manifest-path "$native/Cargo.toml" --package caper-linux --package caper-client --package caper-web-player -- --check
  cargo test --manifest-path "$native/Cargo.toml" --locked --package caper-linux --package caper-client
  cargo test --manifest-path "$native/Cargo.toml" --locked --package caper-web-player --features engine
  CAPER_FFMPEG="$ffmpeg_dir/ffmpeg" cargo test --manifest-path "$native/Cargo.toml" --locked --package caper-client iphone_heic_photos_convert_upright_for_upload -- --ignored
  cargo test --manifest-path "$native/Cargo.toml" --locked --package caper-client native_inference_is_finite_and_owns_fresh_state -- --ignored
  cargo clippy --manifest-path "$native/Cargo.toml" --locked --package caper-linux --package caper-client --all-targets --no-deps -- -D warnings
  cargo clippy --manifest-path "$native/Cargo.toml" --locked --package caper-web-player --features engine --all-targets --no-deps -- -D warnings
fi
if [[ "${CAPER_DESKTOP_STAGE:-}" == checks ]]; then
  exit 0
fi
# rav1e's assembly halves AVIF photo encode time when NASM is available.
release_features=()
if command -v nasm >/dev/null 2>&1; then
  release_features=(--features avif-asm)
fi
cargo build --manifest-path "$native/Cargo.toml" --locked --release --package caper-linux "${release_features[@]}"
# Link preview players run WebKitGTK in this separate helper, so Caper itself
# never links WebKitGTK and starts without it.
cargo build --manifest-path "$native/Cargo.toml" --locked --release --package caper-web-player --features engine
if ldd "$CARGO_TARGET_DIR/release/caper-linux" | grep -E 'lib(gtk-3|webkit2gtk|javascriptcoregtk|soup-3)'; then
  echo "caper-linux must not link GTK 3 or WebKitGTK; only caper-web-player does." >&2
  exit 1
fi
# The self-updater ships beside the app. Release builds set CAPER_BUILD_NUMBER
# (2026111903, compared), CAPER_VERSION (2026.11.19.3, shown) and
# CAPER_UPDATE_PUBLIC_KEY; without the key it never offers updates.
cargo build --manifest-path "$root/apps/native/updater/Cargo.toml" --locked --release
# dpkg orders 2026.11.19.3 above the 0.1.<run> packages before it.
version="${CAPER_VERSION:-0.0.0}"

package_dir="$native/target/package"
rm -rf "$native/dist" "$package_dir"
mkdir -p "$native/dist" "$package_dir/Caper-linux-x64"
install -m 0755 "$CARGO_TARGET_DIR/release/caper-linux" "$package_dir/Caper-linux-x64/caper-desktop"
install -m 0755 "$CARGO_TARGET_DIR/release/caper-updater" "$package_dir/Caper-linux-x64/caper-updater"
install -m 0755 "$CARGO_TARGET_DIR/release/caper-web-player" "$package_dir/Caper-linux-x64/caper-web-player"
install -m 0644 "$root/LICENSE" "$native/README.md" "$native/THIRD-PARTY-NOTICES.md" "$package_dir/Caper-linux-x64/"
install -m 0644 "$root/shared/fonts/OFL.txt" "$package_dir/Caper-linux-x64/Fonts-OFL.txt"
install -m 0644 "$native/voice-spike/licenses/"* "$package_dir/Caper-linux-x64/"
for notice in "$root/shared/emoji/"*.txt; do
  install -m 0644 "$notice" "$package_dir/Caper-linux-x64/EMOJI-$(basename "$notice")"
done
install -m 0755 "$CAPER_ONNXRUNTIME_LIBRARY" "$package_dir/Caper-linux-x64/"
install -m 0644 "$ort_notices/ORT-LICENSE" "$package_dir/Caper-linux-x64/ONNX-RUNTIME-LICENSE"
install -m 0644 "$ort_notices/ORT-ThirdPartyNotices.txt" "$package_dir/Caper-linux-x64/ONNX-RUNTIME-THIRD-PARTY-NOTICES.txt"
install -m 0644 "$root/apps/web/public/audio/dpdfnet8-v2/LICENSE-APACHE-2.0" "$package_dir/Caper-linux-x64/DPDFNET-LICENSE"
install -m 0755 "$ffmpeg_dir/ffmpeg" "$package_dir/Caper-linux-x64/ffmpeg"
install -d "$package_dir/Caper-linux-x64/ffmpeg-licenses"
install -m 0644 "$ffmpeg_dir/licenses/"* "$ffmpeg_dir/SOURCES.txt" "$package_dir/Caper-linux-x64/ffmpeg-licenses/"
tar -C "$package_dir" -czf "$native/dist/Caper-linux-x64.tar.gz" Caper-linux-x64

deb="$package_dir/deb"
mkdir -p "$deb/DEBIAN" "$deb/usr/bin" "$deb/usr/lib/caper-desktop" "$deb/usr/share/applications" "$deb/usr/share/icons/hicolor/scalable/apps" "$deb/usr/share/doc/caper-desktop"
install -m 0755 "$CARGO_TARGET_DIR/release/caper-linux" "$deb/usr/bin/caper-desktop"
install -m 0755 "$CAPER_ONNXRUNTIME_LIBRARY" "$deb/usr/lib/caper-desktop/"
# Only checks for updates here: /usr needs root, so the app links to the download.
install -m 0755 "$CARGO_TARGET_DIR/release/caper-updater" "$deb/usr/lib/caper-desktop/caper-updater"
install -m 0755 "$CARGO_TARGET_DIR/release/caper-web-player" "$deb/usr/lib/caper-desktop/caper-web-player"
install -m 0755 "$ffmpeg_dir/ffmpeg" "$deb/usr/lib/caper-desktop/ffmpeg"
install -d "$deb/usr/share/doc/caper-desktop/ffmpeg-licenses"
install -m 0644 "$ffmpeg_dir/licenses/"* "$ffmpeg_dir/SOURCES.txt" "$deb/usr/share/doc/caper-desktop/ffmpeg-licenses/"
install -m 0644 "$ort_notices/ORT-LICENSE" "$deb/usr/share/doc/caper-desktop/ONNX-RUNTIME-LICENSE"
install -m 0644 "$ort_notices/ORT-ThirdPartyNotices.txt" "$deb/usr/share/doc/caper-desktop/ONNX-RUNTIME-THIRD-PARTY-NOTICES.txt"
install -m 0644 "$root/apps/web/public/audio/dpdfnet8-v2/LICENSE-APACHE-2.0" "$deb/usr/share/doc/caper-desktop/DPDFNET-LICENSE"
install -m 0644 "$native/resources/caper.desktop" "$deb/usr/share/applications/caper.desktop"
install -m 0644 "$native/resources/caper.svg" "$deb/usr/share/icons/hicolor/scalable/apps/caper.svg"
install -m 0644 "$root/LICENSE" "$native/README.md" "$native/THIRD-PARTY-NOTICES.md" "$deb/usr/share/doc/caper-desktop/"
install -m 0644 "$root/shared/fonts/OFL.txt" "$deb/usr/share/doc/caper-desktop/Fonts-OFL.txt"
install -m 0644 "$native/voice-spike/licenses/"* "$deb/usr/share/doc/caper-desktop/"
for notice in "$root/shared/emoji/"*.txt; do
  install -m 0644 "$notice" "$deb/usr/share/doc/caper-desktop/EMOJI-$(basename "$notice")"
done
size="$(du -sk "$deb" | cut -f1)"
cat > "$deb/DEBIAN/control" <<EOF
Package: caper-desktop
Version: $version
Section: net
Priority: optional
Architecture: amd64
Installed-Size: $size
Maintainer: Caper <noreply@caper.chat>
Depends: libc6 (>= 2.39), libgcc-s1, libstdc++6, libdbus-1-3, libgtk-4-1 (>= 4.8), libpulse0, libasound2t64 | libasound2, libwebkit2gtk-4.1-0
Recommends: gnome-keyring, xdg-desktop-portal, gstreamer1.0-libav, gstreamer1.0-plugins-bad
Description: Native Caper conversation client
 A browser-free client for Caper spaces, text, and voice.
EOF
dpkg-deb --root-owner-group --build "$deb" "$native/dist/Caper-linux-x64.deb"
printf 'Built:\n  %s\n  %s\n' "$native/dist/Caper-linux-x64.tar.gz" "$native/dist/Caper-linux-x64.deb"
