#!/usr/bin/env bash
# After TestFlight or Google Play has a phone build for testers: record it as
# latest-<platform>.json on native-latest, which /api/updates/<platform> serves
# so installed apps can show "Update available". Android never moves backwards;
# iOS records exactly the build release.yml read from App Store Connect as
# available to every tester, which also corrects one recorded too early.
#   phone-latest.sh ios|android
# Needs GH_TOKEN/GH_REPO with contents write, RELEASE_TAG, CAPER_BUILD_NUMBER
# and CAPER_VERSION.
set -euo pipefail
platform="$1"
[[ "$platform" == ios || "$platform" == android ]]
[[ "$CAPER_BUILD_NUMBER" =~ ^[1-9][0-9]*$ ]]
file="latest-$platform.json"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
current=0
if gh release download "$RELEASE_TAG" --pattern "$file" --dir "$work" 2>/dev/null; then
  current="$(jq -r '.build // 0' "$work/$file")"
fi
if ((current == CAPER_BUILD_NUMBER)) || { [[ "$platform" == android ]] && ((current > CAPER_BUILD_NUMBER)); }; then
  echo "$file already names build $current; leaving it."
  exit 0
fi
jq -n --argjson build "$CAPER_BUILD_NUMBER" --arg version "$CAPER_VERSION" \
  '{build: $build, version: $version}' >"$work/$file"
gh release upload "$RELEASE_TAG" --clobber "$work/$file"
cat "$work/$file"
