# Release build of Venturi for Windows, runnable from target\release\
# without the build environment (FFmpeg DLLs copied next to the exe).
#
# Usage: powershell -File fork/build-windows.ps1 [-Debug]

param([switch]$Debug)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "env.ps1")
Set-Location (Split-Path $PSScriptRoot -Parent)

$profileDir = if ($Debug) { "debug" } else { "release" }
$cargoArgs = @("build", "-p", "vv-app")
if (-not $Debug) { $cargoArgs += "--release" }
cargo @cargoArgs
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$out = Join-Path "target" $profileDir
Copy-Item (Join-Path $env:FFMPEG_DIR "bin\*.dll") $out -Force
Write-Host "Built $out\vv-app.exe"
