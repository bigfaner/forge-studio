[CmdletBinding()]
param(
    [switch]$DryRun,
    [switch]$AllowDirty,
    [string]$Branch = "main",
    [string]$Remote = "origin"
)
$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path

function Invoke-Git {
    param([string[]]$GitArgs, [switch]$AllowFail)
    $output = & git @GitArgs
    if ($LASTEXITCODE -ne 0 -and -not $AllowFail) {
        throw "git $($GitArgs -join ' ') failed (exit $LASTEXITCODE)"
    }
    $output
}

function Read-WorkspaceVersion {
    $section = ""
    foreach ($line in [IO.File]::ReadAllLines((Join-Path $RepoRoot "Cargo.toml"))) {
        if ($line -match '^\[(.+)\]') {
            $section = $Matches[1]
        }
        elseif ($section -eq "workspace.package" -and $line -match '^version\s*=\s*"(.+)"') {
            return $Matches[1]
        }
    }
    throw "Cargo.toml has no [workspace.package] version"
}

Push-Location $RepoRoot
try {
    $version = Read-WorkspaceVersion
    if ($version -notmatch '^\d+\.\d+\.\d+$') {
        throw "Cargo.toml version '$version' is not MAJOR.MINOR.PATCH"
    }

    Invoke-Git @("ls-files", "--error-unmatch", ".github/workflows/release-studio.yml") | Out-Null

    $current = Invoke-Git @("symbolic-ref", "--quiet", "--short", "HEAD") -AllowFail
    if (-not $current) {
        throw "detached HEAD; checkout $Branch first"
    }
    if ($current -ne $Branch) {
        throw "on branch '$current', expected '$Branch' (pass -Branch to release from another branch)"
    }

    $dirty = Invoke-Git @("status", "--porcelain", "--untracked-files=no")
    if ($dirty -and -not $AllowDirty) {
        throw "tracked files have uncommitted changes (pass -AllowDirty to ignore):`n$($dirty -join "`n")"
    }

    $head = Invoke-Git @("rev-parse", "HEAD")
    $remoteHead = Invoke-Git @("ls-remote", $Remote, "refs/heads/$Branch") | Select-Object -First 1
    $remoteHead = if ($remoteHead) { ($remoteHead -split '\s+')[0] } else { "" }
    if ($remoteHead -ne $head) {
        throw "HEAD $head is not the tip of $Remote/$Branch (remote: '$remoteHead'); push or pull first"
    }

    $tag = "v$version"
    $localTag = Invoke-Git @("rev-parse", "--verify", "--quiet", "refs/tags/$tag^{commit}") -AllowFail
    $remotePlain = ""
    $remotePeeled = ""
    foreach ($line in @(Invoke-Git @("ls-remote", $Remote, "refs/tags/$tag", "refs/tags/$tag^{}"))) {
        if ($line) {
            $sha, $ref = $line -split '\s+', 2
            if ($ref -eq "refs/tags/$tag") { $remotePlain = $sha }
            if ($ref -eq "refs/tags/$tag^{}") { $remotePeeled = $sha }
        }
    }
    $remoteTag = if ($remotePeeled) { $remotePeeled } else { $remotePlain }

    if ($localTag -eq $head -and $remoteTag -eq $head) {
        Write-Host "tag $tag already points at HEAD locally and on $Remote; nothing to push (re-run the workflow from GitHub Actions if needed)"
        return
    }

    if ($remoteTag) {
        Write-Host "move $tag from $remoteTag to $head (branch $Branch, $Remote)"
    }
    else {
        Write-Host "create $tag at $head (branch $Branch, $Remote)"
    }
    if ($DryRun) {
        Write-Host "dry run: no tag created or pushed"
        return
    }

    Invoke-Git @("tag", "-f", "-a", $tag, "-m", "Forge Studio $version", "HEAD") | Out-Null
    Invoke-Git @("push", "--force", $Remote, "refs/tags/$tag")
    Write-Host "pushed $tag; GitHub Actions 'Release forge-studio' will publish the release"
}
finally {
    Pop-Location
}
