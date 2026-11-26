# Sync this fork with VenturiVideo/Venturi. Upstream always wins.
#
#   master   = exact mirror of upstream/master (never commit here)
#   windows  = our commits replayed on top of upstream/master
#
# Every conflicting hunk is resolved in favour of upstream; a commit of ours
# that ends up empty is dropped. A backup tag of the old branch is kept, so a
# lost change can be recovered and re-applied as a new commit.
#
# Usage: pwsh fork/sync-upstream.ps1 [-Branch windows] [-NoPush] [-NoCheck]

param(
    [string]$Branch = "windows",
    [switch]$NoPush,
    [switch]$NoCheck
)

$ErrorActionPreference = "Stop"
Set-Location (git rev-parse --show-toplevel)

function Invoke-Git {
    git @args
    if ($LASTEXITCODE -ne 0) { throw "git $($args -join ' ') failed" }
}

if (git status --porcelain --untracked-files=no) {
    throw "Working tree not clean: commit or stash first."
}

Invoke-Git fetch upstream --prune
Invoke-Git fetch origin --prune

# 1. master mirrors upstream exactly.
$current = git rev-parse --abbrev-ref HEAD
if ($current -eq "master") { Invoke-Git reset --hard upstream/master }
else { Invoke-Git branch -f master upstream/master }
if (-not $NoPush) { Invoke-Git push --force-with-lease origin master }

# 2. Replay our branch on top of upstream, upstream winning every conflict.
Invoke-Git checkout $Branch
$before = git rev-parse HEAD
$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
Invoke-Git tag "backup/$Branch-$stamp" $before
$oursBefore = @(git log --format="%h %s" upstream/master..$before)

# During a rebase "ours" is the branch being rebased onto (upstream) and
# "theirs" is the commit being replayed (our change): -X ours = upstream wins.
git -c core.editor=true rebase -X ours --empty=drop upstream/master
while (Test-Path (Join-Path (git rev-parse --git-path rebase-merge) ".")) {
    # Conflicts -X cannot settle (modify/delete, rename): take upstream's side.
    foreach ($path in @(git diff --name-only --diff-filter=U)) {
        $stages = git ls-files -u -- $path
        if ($stages -match "\s2\s") { git checkout --ours -- $path; git add -- $path }
        else { git rm -q -- $path }
    }
    if (-not (git diff --cached --name-only)) {
        git -c core.editor=true rebase --skip
    } else {
        git -c core.editor=true rebase --continue
    }
}

$oursAfter = @(git log --format="%s" upstream/master..HEAD)
$dropped = $oursBefore | Where-Object { ($_ -replace '^\S+ ', '') -notin $oursAfter }
Write-Host "`n$Branch rebased on upstream/master ($(git rev-parse --short upstream/master))."
Write-Host "Our commits on top: $($oursAfter.Count). Backup: backup/$Branch-$stamp"
if ($dropped) {
    Write-Warning "Commits dropped (upstream superseded them):"
    $dropped | ForEach-Object { Write-Host "  $_" }
}

# 3. Upstream may have changed APIs we rely on: check it still builds.
if (-not $NoCheck) {
    . (Join-Path $PSScriptRoot "env.ps1")
    cargo check -p vv-app
    if ($LASTEXITCODE -ne 0) {
        Write-Warning "cargo check failed: fix forward with a new commit, then push."
        exit 1
    }
}

if (-not $NoPush) { Invoke-Git push --force-with-lease origin $Branch }
