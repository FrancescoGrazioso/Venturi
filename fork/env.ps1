# Build environment for Venturi on Windows (MSVC). Dot-source it:
#   . fork/env.ps1
# Dependencies live in .deps/ (git-ignored through .git/info/exclude);
# fork/setup-deps.ps1 downloads them.

$root = Split-Path $PSScriptRoot -Parent
$ffmpeg = Get-ChildItem (Join-Path $root ".deps") -Directory -Filter "ffmpeg-*" -ErrorAction SilentlyContinue |
    Select-Object -First 1
if (-not $ffmpeg) { throw "FFmpeg dev build missing: run fork/setup-deps.ps1" }

$env:FFMPEG_DIR = $ffmpeg.FullName
# FFmpeg DLLs next to the PATH so cargo run / tests find them.
$env:PATH = "$(Join-Path $ffmpeg.FullName 'bin');$env:PATH"

if (-not $env:LIBCLANG_PATH) {
    foreach ($dir in @("$env:ProgramFiles\LLVM\bin", "$env:LOCALAPPDATA\Programs\LLVM\bin")) {
        if (Test-Path (Join-Path $dir "libclang.dll")) { $env:LIBCLANG_PATH = $dir; break }
    }
}
if (-not $env:LIBCLANG_PATH) { throw "libclang.dll not found: winget install LLVM.LLVM" }
