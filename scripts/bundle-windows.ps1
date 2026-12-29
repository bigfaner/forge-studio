$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$ReleaseDir = Join-Path $RepoRoot "target\release"

Push-Location (Join-Path $RepoRoot "crates\forge-ui")

if (-not (Get-Command cargo-bundle -ErrorAction SilentlyContinue)) {
    & cargo install cargo-bundle --locked
    if ($LASTEXITCODE -ne 0) {
        Pop-Location
        exit $LASTEXITCODE
    }
}

& cargo build --release -p forge-cli
if ($LASTEXITCODE -ne 0) {
    Pop-Location
    exit $LASTEXITCODE
}

& cargo bundle --release --format exe @args
if ($LASTEXITCODE -ne 0) {
    Pop-Location
    exit $LASTEXITCODE
}

$BundleForge = Join-Path $ReleaseDir "bundle\exe\forge.exe"
$StaleForge = "$BundleForge.old"
if (Test-Path -LiteralPath $StaleForge) {
    Remove-Item -LiteralPath $StaleForge -Force -ErrorAction SilentlyContinue
}
# 运行中的 forge.exe（Studio 拉起的 MCP / hook 进程）不能覆盖，但可以改名让位。
if (Test-Path -LiteralPath $BundleForge) {
    Move-Item -LiteralPath $BundleForge -Destination $StaleForge -Force
}
Copy-Item -LiteralPath (Join-Path $ReleaseDir "forge.exe") -Destination $BundleForge -Force
Remove-Item -LiteralPath $StaleForge -Force -ErrorAction SilentlyContinue
Write-Host "Bundle: $(Join-Path $ReleaseDir 'bundle\exe')"
Pop-Location
