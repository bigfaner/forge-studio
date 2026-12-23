$ErrorActionPreference = "Stop"

Set-Location (Join-Path $PSScriptRoot "..\crates\forge-ui")

if (-not (Get-Command cargo-bundle -ErrorAction SilentlyContinue)) {
    & cargo install cargo-bundle --locked
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }
}

& cargo bundle --release --format exe @args
exit $LASTEXITCODE
