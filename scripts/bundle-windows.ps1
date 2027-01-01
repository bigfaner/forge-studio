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

    $AstGrepVersion = "0.51.4"
    $HostLine = (& rustc -vV | Select-String '^host: ').Line
    $HostArch = $HostLine.Substring(6).Split('-')[0].Trim()
    switch ($HostArch) {
        "x86_64" {
            $AstGrepAsset = "app-x86_64-pc-windows-msvc.zip"
            $ExpectedHash = "815abb95d923b4468dc5cae419b8e5af337de2622711cff51545539294114295"
        }
        "aarch64" {
            $AstGrepAsset = "app-aarch64-pc-windows-msvc.zip"
            $ExpectedHash = "6b7802e86c7a954222471320ddcceea1937d8f1932667bec2e0a0dbd815d9de5"
        }
        default {
            throw "Unsupported Windows architecture for ast-grep: $HostArch"
        }
    }

    $AstGrepTmp = Join-Path ([System.IO.Path]::GetTempPath()) ("ast-grep-" + [System.Guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Force -Path $AstGrepTmp | Out-Null
    try {
        $AstGrepZip = Join-Path $AstGrepTmp $AstGrepAsset
        $AstGrepUrl = "https://github.com/ast-grep/ast-grep/releases/download/$AstGrepVersion/$AstGrepAsset"
        Invoke-WebRequest -Uri $AstGrepUrl -OutFile $AstGrepZip -UseBasicParsing
        $ActualHash = (Get-FileHash -LiteralPath $AstGrepZip -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($ActualHash -ne $ExpectedHash) {
            throw "ast-grep SHA-256 mismatch: expected $ExpectedHash, got $ActualHash"
        }
        $ExtractDir = Join-Path $AstGrepTmp "out"
        Expand-Archive -LiteralPath $AstGrepZip -DestinationPath $ExtractDir -Force
        $BundleAstGrep = Join-Path $ReleaseDir "bundle\exe\ast-grep.exe"
        Copy-Item -LiteralPath (Join-Path $ExtractDir "ast-grep.exe") -Destination $BundleAstGrep -Force
    }
    finally {
        Remove-Item -LiteralPath $AstGrepTmp -Recurse -Force -ErrorAction SilentlyContinue
    }

    Write-Host "Bundle: $(Join-Path $ReleaseDir 'bundle\exe')"
}
finally {
    Pop-Location
}