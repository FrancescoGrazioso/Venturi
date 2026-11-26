# Downloads the build dependencies Venturi needs on Windows into .deps/
# (git-ignored through .git/info/exclude) and checks the toolchain.
#
# Usage: powershell -File fork/setup-deps.ps1

$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$deps = Join-Path $root ".deps"
New-Item -ItemType Directory -Force $deps | Out-Null

$exclude = Join-Path $root ".git\info\exclude"
if (-not (Select-String -Path $exclude -Pattern "^/\.deps/$" -Quiet)) {
    Add-Content $exclude "/.deps/"
}

# FFmpeg 8.x (libavutil 60) is what upstream builds against.
$ffmpegName = "ffmpeg-n8.1-latest-win64-gpl-shared-8.1"
if (-not (Test-Path (Join-Path $deps $ffmpegName))) {
    $zip = Join-Path $deps "ffmpeg.zip"
    $ProgressPreference = "SilentlyContinue"
    Invoke-WebRequest "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/$ffmpegName.zip" -OutFile $zip
    Expand-Archive $zip -DestinationPath $deps -Force
    Remove-Item $zip
}

if (-not (Test-Path "$env:ProgramFiles\LLVM\bin\libclang.dll")) {
    winget install --id LLVM.LLVM -e --silent --accept-package-agreements --accept-source-agreements
}
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "Rust missing: install it from https://rustup.rs (MSVC toolchain)"
}
Write-Host "Dependencies ready. Build with: powershell -File fork/build-windows.ps1"
