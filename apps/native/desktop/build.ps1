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

# Verified official ONNX Runtime 1.23.2 x64 binary from Microsoft's NuGet
# package (the same DLL as the GitHub release's). Never package an unverified
# download; the native library is loaded from beside Caper.exe. The license
# and notices are the copies vendored for web.
$OrtArchive = Join-Path $Native "target\microsoft.ml.onnxruntime.1.23.2.nupkg"
$OrtExtract = Join-Path $Native "target\onnxruntime-win-x64-1.23.2"
$OrtNotices = Join-Path $Root 'apps\web\public\audio\dpdfnet8-v2'
New-Item (Join-Path $OrtExtract "lib") -ItemType Directory -Force | Out-Null
if (-not (Test-Path $OrtArchive)) {
  Invoke-WebRequest 'https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/1.23.2/microsoft.ml.onnxruntime.1.23.2.nupkg' -OutFile $OrtArchive -MaximumRetryCount 6 -RetryIntervalSec 5
}
if ((Get-FileHash $OrtArchive -Algorithm SHA256).Hash.ToLowerInvariant() -ne '25fe172f7fcdf34f2b5b02c8b997f6b88abc282956849d4af4335af23d0c4e4a') {
  throw 'ONNX Runtime download hash mismatch'
}
$env:CAPER_ONNXRUNTIME_LIBRARY = Join-Path $OrtExtract 'lib\onnxruntime.dll'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$OrtZip = [System.IO.Compression.ZipFile]::OpenRead($OrtArchive)
try {
  [System.IO.Compression.ZipFileExtensions]::ExtractToFile($OrtZip.GetEntry('runtimes/win-x64/native/onnxruntime.dll'), $env:CAPER_ONNXRUNTIME_LIBRARY, $true)
} finally {
  $OrtZip.Dispose()
}
if ((Get-FileHash $env:CAPER_ONNXRUNTIME_LIBRARY -Algorithm SHA256).Hash.ToLowerInvariant() -ne 'dec964ab1ee36cc9b0ae247d13b376627992fc57dec0454354017ab8fd84f1ea') {
  throw 'ONNX Runtime library hash mismatch'
}
if ((Get-FileHash (Join-Path $Root 'apps\web\public\audio\dpdfnet8-v2\dpdfnet8_48khz_hr.onnx') -Algorithm SHA256).Hash.ToLowerInvariant() -ne '7b3afbb260a08fe9af3d16e3bda992971be1e7e951d1dee7c2d235f5c43f5631') {
  throw 'DPDFNet model hash mismatch'
}

# Caper's trimmed static FFmpeg (joswayski/ffmpeg-desktop, GPL-2.0-or-later),
# run as a separate program to compress videos, play them in the app and decode
# AVIF/HEIC originals. That repo's CI smoke-tests the app's exact commands.
$FfmpegRelease = 'ffmpeg-9.0.2-r2'
$FfmpegArchive = Join-Path $Native "target\ffmpeg-desktop-windows-x64-$FfmpegRelease.zip"
$FfmpegExtract = Join-Path $Native "target\ffmpeg-desktop-windows-x64-$FfmpegRelease"
if (-not (Test-Path $FfmpegArchive)) {
  Invoke-WebRequest "https://github.com/joswayski/ffmpeg-desktop/releases/download/$FfmpegRelease/ffmpeg-desktop-windows-x64.zip" -OutFile $FfmpegArchive -MaximumRetryCount 6 -RetryIntervalSec 5
}
if ((Get-FileHash $FfmpegArchive -Algorithm SHA256).Hash.ToLowerInvariant() -ne 'd5a188de00effc18ad9f87c63fa0eaafcbd50fd97df59699de47222fce57fbb6') {
  throw 'FFmpeg download hash mismatch'
}
Remove-Item $FfmpegExtract -Recurse -Force -ErrorAction SilentlyContinue
Expand-Archive $FfmpegArchive -DestinationPath $FfmpegExtract -Force
& (Join-Path $FfmpegExtract 'ffmpeg.exe') -hide_banner -version
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# Windows ships the Win32 client (apps/native/windows, package caper-windows)
# as Caper.exe in the earlier desktop client's layout, so installs, the updater,
# shortcuts, caper:// links and launch at login carry over.
# A release runs the checks and the packaging as two jobs side by side
# (CAPER_DESKTOP_STAGE=checks or package), so the tests gate publishing without
# delaying the installer. Without it, this script does both.
if ($env:CAPER_DESKTOP_STAGE -ne "package") {
  cargo fmt --manifest-path (Join-Path $Native "Cargo.toml") --package caper-windows --package caper-client --package caper-web-player -- --check
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  # Link preview players' allowlist and WebView2 configuration (linked into Caper.exe).
  cargo test --manifest-path (Join-Path $Native "Cargo.toml") --package caper-web-player --features engine --target $Target --locked --lib
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  cargo test --manifest-path (Join-Path $Native "Cargo.toml") --package caper-windows --package caper-client --target $Target --locked
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  $env:CAPER_FFMPEG = Join-Path $FfmpegExtract 'ffmpeg.exe'
  cargo test --manifest-path (Join-Path $Native "Cargo.toml") --package caper-client --target $Target --locked native_inference_is_finite_and_owns_fresh_state -- --ignored
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  cargo clippy --manifest-path (Join-Path $Native "Cargo.toml") --package caper-windows --package caper-client --target $Target --locked --all-targets --no-deps -- -D warnings
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  cargo clippy --manifest-path (Join-Path $Native "Cargo.toml") --package caper-web-player --features engine --target $Target --locked --lib --tests --no-deps -- -D warnings
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
if ($env:CAPER_DESKTOP_STAGE -eq "checks") { exit 0 }
# rav1e's assembly halves AVIF photo encode time when NASM is available.
$ReleaseFeatures = @()
if (Get-Command nasm -ErrorAction SilentlyContinue) { $ReleaseFeatures = @("--features", "avif-asm") }
cargo build --manifest-path (Join-Path $Native "Cargo.toml") --package caper-windows --target $Target --locked --release @ReleaseFeatures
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
Copy-Item (Join-Path $Root "LICENSE"), (Join-Path $Native "README.md"), (Join-Path $Native "THIRD-PARTY-NOTICES.md") $Stage
Copy-Item (Join-Path $Root "shared\fonts\OFL.txt") (Join-Path $Stage "Fonts-OFL.txt")
Copy-Item (Join-Path $Native "voice-spike\licenses\*") $Stage
Get-ChildItem (Join-Path $Root 'shared\emoji\*.txt') | ForEach-Object {
    Copy-Item $_.FullName (Join-Path $Stage ("EMOJI-" + $_.Name))
}
Copy-Item $env:CAPER_ONNXRUNTIME_LIBRARY $Stage
Copy-Item (Join-Path $OrtNotices 'ORT-LICENSE') (Join-Path $Stage 'ONNX-RUNTIME-LICENSE')
Copy-Item (Join-Path $OrtNotices 'ORT-ThirdPartyNotices.txt') (Join-Path $Stage 'ONNX-RUNTIME-THIRD-PARTY-NOTICES.txt')
Copy-Item (Join-Path $Root 'apps\web\public\audio\dpdfnet8-v2\LICENSE-APACHE-2.0') (Join-Path $Stage 'DPDFNET-LICENSE')
Copy-Item (Join-Path $FfmpegExtract 'ffmpeg.exe') $Stage
$FfmpegLicenses = New-Item (Join-Path $Stage 'ffmpeg-licenses') -ItemType Directory -Force
Copy-Item (Join-Path $FfmpegExtract 'licenses\*'), (Join-Path $FfmpegExtract 'SOURCES.txt') $FfmpegLicenses.FullName
# ORT's official DLL is /MD even though the Rust executable uses +crt-static.
# Stage Microsoft's signed app-local VC++ runtime from the VS build toolchain;
# do not claim a portable package that depends on an installed redistributable.
if (-not $env:VCToolsRedistDir) { throw 'Run from an x64 Visual Studio developer environment (VCToolsRedistDir is required)' }
$Crt = Get-ChildItem (Join-Path $env:VCToolsRedistDir 'x64\Microsoft.VC*.CRT') -Directory -ErrorAction SilentlyContinue | Sort-Object FullName -Descending | Select-Object -First 1
if (-not $Crt) { throw 'Microsoft VC++ app-local runtime not found in Visual Studio redist directory' }
foreach ($Dll in @('MSVCP140.dll', 'MSVCP140_1.dll', 'VCRUNTIME140.dll', 'VCRUNTIME140_1.dll')) {
  $Source = Join-Path $Crt.FullName $Dll
  if (-not (Test-Path $Source) -or (Get-AuthenticodeSignature $Source).Status -ne 'Valid') {
    throw "Signed Microsoft VC++ runtime DLL missing: $Dll"
  }
  Copy-Item $Source $Stage
}
$Output = Join-Path $Dist "Caper-windows-x64.zip"
Compress-Archive -Path (Join-Path $Stage "*") -DestinationPath $Output -CompressionLevel Optimal
# Keep the archive for signed self-updates; users download the setup executable.
$Makensis = Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe'
if (-not (Test-Path $Makensis)) { throw 'Install NSIS (choco install nsis --version=3.11 -y) before packaging' }
$Setup = Join-Path $Dist 'Caper-windows-x64-Setup.exe'
& $Makensis /V3 "/DSTAGE=$Stage" "/DOUTPUT=$Setup" (Join-Path $Native 'installer.nsi')
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Write-Host "Built: $Setup (unsigned installer), $Output (self-update archive)"
