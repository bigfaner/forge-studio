$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$ReleaseDir = Join-Path $RepoRoot "target\release"

Push-Location (Join-Path $RepoRoot "crates\forge-ui")
try {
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

    $BundleForge = Join-Path $ReleaseDir "bundle\exe\forge.exe"
    Get-ChildItem -LiteralPath (Split-Path $BundleForge) -Filter "forge.exe.*.old" -ErrorAction SilentlyContinue |
        Remove-Item -Force -ErrorAction SilentlyContinue
    # 运行中的 forge.exe（Studio 拉起的 MCP / hook 进程）不能覆盖，但可以改名让位；文件名带时间戳避免与仍被占用的旧残留撞名。
    if (Test-Path -LiteralPath $BundleForge) {
        Move-Item -LiteralPath $BundleForge -Destination "$BundleForge.$(Get-Date -Format yyyyMMddHHmmss).old"
    }
    Copy-Item -LiteralPath (Join-Path $ReleaseDir "forge.exe") -Destination $BundleForge -Force
    Write-Host "Bundle: $(Join-Path $ReleaseDir 'bundle\exe')"
}
finally {
    Pop-Location
}