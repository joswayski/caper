#!/usr/bin/env bash
# Re-sign dist/Caper.app with a Developer ID identity and the hardened runtime,
# notarize it with an App Store Connect API key, staple the ticket, and write
# dist/Caper-macOS-<label>.dmg (installer) and .zip (self-update payload).
# Run after `build.sh macos`; requires dmgbuild 1.6.7.
#
# Environment: APPLE_SIGNING_IDENTITY (a Developer ID Application identity in an
# unlocked keychain), NOTARY_KEY_PATH (.p8), NOTARY_KEY_ID, NOTARY_ISSUER.
# Optional: CAPER_UPDATER_BINARY, the caper-updater built for this architecture,
# is placed in Contents/MacOS and signed with the app so it can self-update.
# Optional: CAPER_MACOS_PROVISIONING_PROFILE, a Developer ID provisioning profile
# for this bundle ID with Push Notifications. It is embedded and the app gets
# the production APNs entitlement; without it the app is signed without push
# (macOS refuses to launch an app with that entitlement but no profile).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
LABEL="${1:?Usage: $0 Apple-Silicon|Intel}"
APP="$ROOT/dist/Caper.app"
ENTITLEMENTS="$ROOT/Configuration/macOS-Release.entitlements"
: "${APPLE_SIGNING_IDENTITY:?}" "${NOTARY_KEY_PATH:?}" "${NOTARY_KEY_ID:?}" "${NOTARY_ISSUER:?}"
[[ "$APPLE_SIGNING_IDENTITY" == "Developer ID Application:"* ]] || {
  echo "APPLE_SIGNING_IDENTITY must be a Developer ID Application identity." >&2
  exit 1
}
test -d "$APP"

# The WebRTC and ONNX Runtime prebuilts are universal, but the app is built for
# one architecture: drop the other slice (about 50 MB) before signing below.
arch="$(lipo -archs "$APP/Contents/MacOS/Caper")"
for lib in WebRTC.framework/Versions/A/WebRTC libonnxruntime.1.23.2.dylib; do
  lipo "$APP/Contents/Frameworks/$lib" -thin "$arch" -output "$APP/Contents/Frameworks/$lib"
  test "$(lipo -archs "$APP/Contents/Frameworks/$lib")" = "$arch"
done

sign() {
  codesign --force --timestamp --options runtime --sign "$APPLE_SIGNING_IDENTITY" "$@"
}

if [[ -n "${CAPER_UPDATER_BINARY:-}" ]]; then
  install -m 0755 "$CAPER_UPDATER_BINARY" "$APP/Contents/MacOS/caper-updater"
  sign "$APP/Contents/MacOS/caper-updater"
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# The app and its Share extension exchange shares through a team-prefixed App
# Group, which Developer ID allows without a provisioning profile.
team="$(sed -n 's/.*(\([A-Z0-9]\{10\}\))$/\1/p' <<<"$APPLE_SIGNING_IDENTITY")"
[[ -n "$team" ]] || { echo "Couldn't read the team ID from APPLE_SIGNING_IDENTITY." >&2; exit 1; }
group="$team.$(plutil -extract CFBundleIdentifier raw -o - "$APP/Contents/Info.plist")"
# plutil reads the dots in the key as a key path, so write the key into the XML.
# $3: further entitlements for this bundle, as XML.
with_group() {
  [[ "$(grep -c '</dict>' "$1")" == 1 ]] || { echo "$1 must have exactly one </dict>." >&2; exit 1; }
  sed "s|</dict>|<key>com.apple.security.application-groups</key><array><string>$group</string></array>${3:-}</dict>|" "$1" >"$2"
}

# APNs: the profile must be for this team and bundle ID and grant production push.
push_entitlements=""
profile="${CAPER_MACOS_PROVISIONING_PROFILE:-}"
if [[ -n "$profile" ]]; then
  app_id="$team.$(plutil -extract CFBundleIdentifier raw -o - "$APP/Contents/Info.plist")"
  security cms -D -i "$profile" >"$work/profile.plist"
  python3 -I - "$work/profile.plist" "$app_id" <<'PY'
import plistlib
import sys

with open(sys.argv[1], "rb") as source:
    entitlements = plistlib.load(source).get("Entitlements", {})
problems = []
if entitlements.get("com.apple.application-identifier") != sys.argv[2]:
    problems.append(f"is not for {sys.argv[2]}")
if entitlements.get("com.apple.developer.aps-environment") != "production":
    problems.append("does not include Push Notifications")
if problems:
    sys.exit("CAPER_MACOS_PROVISIONING_PROFILE " + " and ".join(problems) + ".")
PY
  cp "$profile" "$APP/Contents/embedded.provisionprofile"
  push_entitlements="<key>com.apple.application-identifier</key><string>$app_id</string>"
  push_entitlements+="<key>com.apple.developer.team-identifier</key><string>$team</string>"
  push_entitlements+="<key>com.apple.developer.aps-environment</key><string>production</string>"
fi
with_group "$ENTITLEMENTS" "$work/app.entitlements" "$push_entitlements"
with_group "$ROOT/Configuration/Share-macOS.entitlements" "$work/share.entitlements"

# Inside out: nested dylibs and frameworks first, deepest paths first, then the
# Share extension, then the app.
while IFS= read -r item; do
  sign "$item"
done < <(find "$APP/Contents/Frameworks" \( -name '*.dylib' -o -name '*.framework' \) -print \
  | awk '{ print length($0) "\t" $0 }' | sort -rn | cut -f2-)
for extension in "$APP"/Contents/PlugIns/*.appex; do
  if [[ -d "$extension" ]]; then sign --entitlements "$work/share.entitlements" "$extension"; fi
done
sign --entitlements "$work/app.entitlements" "$APP"

codesign --verify --deep --strict --verbose=2 "$APP"
if [[ -n "${CAPER_UPDATER_BINARY:-}" ]]; then
  codesign --verify --strict "$APP/Contents/MacOS/caper-updater"
fi
codesign -d --entitlements - "$APP" 2>/dev/null | grep -q 'com.apple.security.device.audio-input'
codesign -d --entitlements - "$APP" 2>/dev/null | grep -q "$group"
if [[ -n "$profile" ]]; then
  codesign -d --entitlements - "$APP" 2>/dev/null | grep -q 'com.apple.developer.aps-environment'
fi

notarize() {
  xcrun notarytool submit "$1" \
    --key "$NOTARY_KEY_PATH" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER" \
    --wait --timeout 30m --output-format json >"$work/notary.json"
  status="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["status"])' "$work/notary.json")"
  if [[ "$status" != "Accepted" ]]; then
    submission="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["id"])' "$work/notary.json")"
    xcrun notarytool log "$submission" \
      --key "$NOTARY_KEY_PATH" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER" || true
    echo "Notarization of $1 finished with status $status." >&2
    exit 1
  fi
}

# Both operations contact Apple's ticket service. EX_NOHOST (68) can be a
# transient network failure even after notarization was accepted; never retry
# invalid/missing tickets or revoked signatures, and never bypass validation.
# Allow about ten minutes of backoff for outages (plus request time).
stapler() {
  local attempt=1 delay=10 status
  while true; do
    if xcrun stapler "$@"; then
      return 0
    else
      status=$?
    fi
    if [[ "$status" -ne 68 || "$attempt" -ge 9 ]]; then
      return "$status"
    fi
    echo "::warning::Apple ticket service failed during stapler $1 (attempt $attempt/9); retrying in ${delay}s." >&2
    sleep "$delay"
    delay=$((delay * 2 < 120 ? delay * 2 : 120))
    attempt=$((attempt + 1))
  done
}

ditto -c -k --keepParent "$APP" "$work/Caper.zip"
notarize "$work/Caper.zip"

stapler staple "$APP"
stapler validate "$APP"
# What a friend's Mac checks when they open the download.
spctl --assess --type execute --verbose=2 "$APP" 2>&1 | tee "$work/spctl.txt"
grep -q 'source=Notarized Developer ID' "$work/spctl.txt"

out="$ROOT/dist/Caper-macOS-$LABEL.zip"
rm -f "$out"
ditto -c -k --keepParent "$APP" "$out"

# Copy the already-stapled app into a read-only, drag-to-Applications image.
# Keep the ZIP above unchanged: older installed apps still update from it.
dmg="$ROOT/dist/Caper-macOS-$LABEL.dmg"
rm -f "$dmg"
dmgbuild -s "$ROOT/dmg-settings.py" -D "app=$APP" "Caper" "$dmg"
codesign --force --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$dmg"
codesign --verify --strict "$dmg"
notarize "$dmg"
stapler staple "$dmg"
stapler validate "$dmg"
spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg"
printf '%s\n%s\n' "$dmg" "$out"
