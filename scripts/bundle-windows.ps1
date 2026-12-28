$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$ReleaseDir = Join-Path $RepoRoot "target\release"

Set-Location (Join-Path $RepoRoot "crates\forge-ui")

if (-not (Get-Command cargo-bundle -ErrorAction SilentlyContinue)) {
    & cargo install cargo-bundle --locked
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }
}

& cargo build --release -p forge-cli
if ($LASTEXITCODE -ne 0) {
    exit $LASTEXITCODE
}

& cargo bundle --release --format exe @args
if ($LASTEXITCODE -ne 0) {
    exit $LASTEXITCODE
}

Copy-Item -LiteralPath (Join-Path $ReleaseDir "forge.exe") -Destination (Join-Path $ReleaseDir "bundle\exe\forge.exe") -Force
Write-Host "Bundle: $(Join-Path $ReleaseDir 'bundle\exe')"
