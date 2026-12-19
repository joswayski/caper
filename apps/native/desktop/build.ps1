$ErrorActionPreference = "Stop"
if ($env:PROCESSOR_ARCHITECTURE -ne "AMD64") {
  throw "Caper-windows-x64 packages require an x64 Windows build host."
}
$Native = Split-Path -Parent $MyInvocation.MyCommand.Path
$Root = Resolve-Path (Join-Path $Native "..\..\..")
if (-not $env:CARGO_BUILD_JOBS) {
  $cpus = [int]($env:NUMBER_OF_PROCESSORS ?? 4)
  $env:CARGO_BUILD_JOBS = [string]([Math]::Max(1, [Math]::Min($cpus, 8)))
}
$env:CARGO_TARGET_DIR = Join-Path $Native "target"
$Target = "x86_64-pc-windows-msvc"
# A portable download must not require a separately installed VC++ runtime.
# An explicit target keeps this flag off host-built procedural macros.
$env:RUSTFLAGS = "$env:RUSTFLAGS -C target-feature=+crt-static".Trim()
$env:LK_CUSTOM_WEBRTC = python (Join-Path $Native "voice-spike\fetch_libwebrtc.py") --platform windows
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

if ((Get-FileHash (Join-Path $Root 'apps\web\public\audio\dpdfnet8-v2\dpdfnet8_48khz_hr.onnx') -Algorithm SHA256).Hash.ToLowerInvariant() -ne '7b3afbb260a08fe9af3d16e3bda992971be1e7e951d1dee7c2d235f5c43f5631') {
  throw 'DPDFNet model hash mismatch'
}

# Videos, voice messages and HEIC/AVIF photos go through caper-media.exe
# (apps/native/media): Windows' Media Foundation plus bundled HEVC (libde265)
# and AV1 (rav1d) decoders, run as a separate process beside Caper.exe.
# It loads caper-codecs.dll from beside itself: FFmpeg's HEVC, VP9 and VP8
# decoders (LGPL-2.1-or-later, GPU through Direct3D 11, which also shrinks
# the player's pictures), built by
# joswayski/ffmpeg-desktop, whose CI decodes test clips through it.
$CodecsRelease = 'ffmpeg-9.0.2-r6'
$CodecsArchive = Join-Path $Native "target\ffmpeg-desktop-codecs-windows-x64-$CodecsRelease.zip"
$CodecsExtract = Join-Path $Native "target\ffmpeg-desktop-codecs-windows-x64-$CodecsRelease"
if (-not (Test-Path $CodecsArchive)) {
  Invoke-WebRequest "https://github.com/joswayski/ffmpeg-desktop/releases/download/$CodecsRelease/ffmpeg-desktop-codecs-windows-x64.zip" -OutFile $CodecsArchive -MaximumRetryCount 6 -RetryIntervalSec 5
}
if ((Get-FileHash $CodecsArchive -Algorithm SHA256).Hash.ToLowerInvariant() -ne '7f8ee36403c3d7a66899ebd15f02a0e9c681ec1c6fa193d2b6bc45f420a1cd0f') {
  throw 'caper-codecs download hash mismatch'
}
Remove-Item $CodecsExtract -Recurse -Force -ErrorAction SilentlyContinue
Expand-Archive $CodecsArchive -DestinationPath $CodecsExtract -Force

# Windows ships the Win32 client (apps/native/windows, package caper-windows)
# as Caper.exe in the earlier desktop client's layout, so installs, the updater,
# shortcuts, caper:// links and launch at login carry over.
# A release runs the checks and the packaging as two jobs side by side
# (CAPER_DESKTOP_STAGE=checks or package), so the tests gate publishing without
# delaying the installer. Without it, this script does both.
if ($env:CAPER_DESKTOP_STAGE -ne "package") {
  cargo fmt --manifest-path (Join-Path $Native "Cargo.toml") --package caper-windows --package caper-client --package caper-media --package caper-web-player -- --check
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  # Link preview players' allowlist and WebView2 configuration (linked into Caper.exe).
  cargo test --manifest-path (Join-Path $Native "Cargo.toml") --package caper-web-player --features engine --target $Target --locked --lib
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  cargo test --manifest-path (Join-Path $Native "Cargo.toml") --package caper-windows --package caper-client --package caper-media --target $Target --locked
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  # The helper decodes an iPhone HEIC tile grid upright. `cargo test` builds
  # only its test harness, so build the program itself.
  cargo build --manifest-path (Join-Path $Native "Cargo.toml") --package caper-media --target $Target --locked
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  $env:CAPER_FFMPEG = Join-Path $Native "target\$Target\debug\caper-media.exe"
  cargo test --manifest-path (Join-Path $Native "Cargo.toml") --package caper-client --target $Target --locked iphone_heic_photos_convert_upright_for_upload -- --ignored
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  cargo test --manifest-path (Join-Path $Native "Cargo.toml") --package caper-client --target $Target --locked native_inference_is_finite_and_owns_fresh_state -- --ignored
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  cargo clippy --manifest-path (Join-Path $Native "Cargo.toml") --package caper-windows --package caper-client --package caper-media --target $Target --locked --all-targets --no-deps -- -D warnings
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  cargo clippy --manifest-path (Join-Path $Native "Cargo.toml") --package caper-web-player --features engine --target $Target --locked --lib --tests --no-deps -- -D warnings
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
if ($env:CAPER_DESKTOP_STAGE -eq "checks") { exit 0 }
# rav1e's assembly halves AVIF photo encode time, and rav1d's speeds up AV1
# decoding, when NASM is available.
$ReleaseFeatures = @()
if (Get-Command nasm -ErrorAction SilentlyContinue) { $ReleaseFeatures = @("--features", "caper-windows/avif-asm,caper-media/asm") }
cargo build --manifest-path (Join-Path $Native "Cargo.toml") --package caper-windows --package caper-media --target $Target --locked --release @ReleaseFeatures
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
# The self-updater ships beside Caper.exe. Release builds set CAPER_BUILD_NUMBER
# (2026111903, compared), CAPER_VERSION (2026.11.19.3, shown) and
# CAPER_UPDATE_PUBLIC_KEY; without the key it never offers updates.
cargo build --manifest-path (Join-Path $Root "apps\native\updater\Cargo.toml") --target $Target --locked --release
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$Dist = Join-Path $Native "dist"
$Stage = Join-Path $Native "target\package\Caper-windows-x64"
Remove-Item $Dist, $Stage -Recurse -Force -ErrorAction SilentlyContinue
New-Item $Dist, $Stage -ItemType Directory -Force | Out-Null
Copy-Item (Join-Path $Native "target\$Target\release\caper-windows.exe") (Join-Path $Stage "Caper.exe")
Copy-Item (Join-Path $Native "target\$Target\release\caper-updater.exe") (Join-Path $Stage "caper-updater.exe")
Copy-Item (Join-Path $Native "target\$Target\release\caper-media.exe") (Join-Path $Stage "caper-media.exe")
Copy-Item (Join-Path $CodecsExtract 'caper-codecs.dll') $Stage
$CodecsLicenses = New-Item (Join-Path $Stage 'caper-codecs-licenses') -ItemType Directory -Force
Copy-Item (Join-Path $CodecsExtract 'licenses\*'), (Join-Path $CodecsExtract 'SOURCES.txt') $CodecsLicenses.FullName
Copy-Item (Join-Path $Root "LICENSE"), (Join-Path $Native "README.md"), (Join-Path $Native "THIRD-PARTY-NOTICES.md") $Stage
Copy-Item (Join-Path $Root "shared\fonts\OFL.txt") (Join-Path $Stage "Fonts-OFL.txt")
Copy-Item (Join-Path $Native "voice-spike\licenses\*") $Stage
Get-ChildItem (Join-Path $Root 'shared\emoji\*.txt') | ForEach-Object {
    Copy-Item $_.FullName (Join-Path $Stage ("EMOJI-" + $_.Name))
}
Copy-Item (Join-Path $Root 'apps\web\public\audio\dpdfnet8-v2\LICENSE-APACHE-2.0') (Join-Path $Stage 'DPDFNET-LICENSE')
# The media helper's decoders: libde265 (LGPL-3.0, its source is vendored in
# apps/native/media/vendor/libde265) and rav1d (BSD-2-Clause).
Copy-Item (Join-Path $Root 'apps\native\media\vendor\libde265\COPYING') (Join-Path $Stage 'LIBDE265-COPYING')
Copy-Item (Join-Path $Root 'apps\native\media\licenses\rav1d-COPYING') (Join-Path $Stage 'RAV1D-COPYING')
$Output = Join-Path $Dist "Caper-windows-x64.zip"
Compress-Archive -Path (Join-Path $Stage "*") -DestinationPath $Output -CompressionLevel Optimal
# Keep the archive for signed self-updates; users download the setup executable.
$Makensis = Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe'
if (-not (Test-Path $Makensis)) { throw 'Install NSIS (choco install nsis --version=3.11 -y) before packaging' }
$Setup = Join-Path $Dist 'Caper-windows-x64-Setup.exe'
& $Makensis /V3 "/DSTAGE=$Stage" "/DOUTPUT=$Setup" (Join-Path $Native 'installer.nsi')
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Write-Host "Built: $Setup (unsigned installer), $Output (self-update archive)"
