#!/usr/bin/env bash
# Packages a built caper-linux as a tester tarball: the binary with Caper's
# trimmed FFmpeg beside it (where it looks for it), a
# .desktop file, the icon, install.sh and the bundled software's notices. Not
# a release: nothing ships it.
#   apps/native/linux/package.sh <caper-linux binary> <output directory> [caper-web-player binary]
# writes <output directory>/caper-linux-x64.tar.gz. With the link preview
# player helper (`cargo build --package caper-web-player --features engine`),
# players play in its WebKitGTK window instead of the browser.
set -euo pipefail
binary=$(realpath "$1")
out=$(mkdir -p "$2" && realpath "$2")
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The same pinned, checksummed download as apps/native/desktop/build.sh.
ffmpeg_archive="$work/ffmpeg.zip"
curl -fL --retry 6 --retry-delay 5 --retry-all-errors -o "$ffmpeg_archive" \
  'https://github.com/joswayski/ffmpeg-desktop/releases/download/ffmpeg-9.0.2-r2/ffmpeg-desktop-linux-x64.zip'
echo "adeede9c943a94f7d32b682057c7e59a6bce2ab8da8335c4d70288faada3b7ab  $ffmpeg_archive" | sha256sum --check --status
python3 -m zipfile -e "$ffmpeg_archive" "$work/ffmpeg"

stage="$work/caper-linux-x64"
mkdir -p "$stage/lib" "$stage/share"
install -m 0755 "$binary" "$stage/lib/caper-linux"
if [ -n "${3:-}" ]; then
  install -m 0755 "$3" "$stage/lib/caper-web-player"
fi
install -m 0755 "$work/ffmpeg/ffmpeg" "$stage/lib/ffmpeg"
install -m 0644 "$root/apps/native/desktop/resources/caper.svg" "$stage/share/chat.caper.linux.svg"
install -m 0755 "$here/install.sh" "$stage/install.sh"
# The same notices as the desktop packages (apps/native/desktop/build.sh).
native="$root/apps/native/desktop"
licenses="$stage/licenses"
install -d "$licenses/ffmpeg-licenses"
install -m 0644 "$root/LICENSE" "$native/THIRD-PARTY-NOTICES.md" \
  "$native/voice-spike/licenses/"* "$licenses/"
install -m 0644 "$root/shared/fonts/OFL.txt" "$licenses/Fonts-OFL.txt"
for notice in "$root/shared/emoji/"*.txt; do
  install -m 0644 "$notice" "$licenses/EMOJI-$(basename "$notice")"
done
install -m 0644 "$root/apps/web/public/audio/dpdfnet8-v2/LICENSE-APACHE-2.0" "$licenses/DPDFNET-LICENSE"
install -m 0644 "$work/ffmpeg/licenses/"* "$work/ffmpeg/SOURCES.txt" "$licenses/ffmpeg-licenses/"
# Named for the app id, so the desktop matches its windows to it.
cat >"$stage/share/chat.caper.linux.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Caper (GTK preview)
Comment=Caper's GTK 4 client, in development
Exec=caper-linux
Icon=chat.caper.linux
Terminal=false
Categories=Network;Chat;
StartupNotify=true
StartupWMClass=chat.caper.linux
EOF
git -C "$root" rev-parse HEAD >"$stage/REVISION" 2>/dev/null || true
tar -C "$work" -czf "$out/caper-linux-x64.tar.gz" caper-linux-x64
echo "$out/caper-linux-x64.tar.gz"
