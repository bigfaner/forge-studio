$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$CargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME ".cargo" }
$CargoBin = Join-Path $CargoHome "bin"

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    $FallbackCargo = Join-Path $CargoBin "cargo.exe"
    if (Test-Path $FallbackCargo) {
        $env:PATH = "$CargoBin;$env:PATH"
    } else {
        Write-Error "cargo not found in PATH or $CargoBin"
        exit 1
    }
}

& cargo install --path (Join-Path $RepoRoot "crates\forge-cli") --locked --force @args
if ($LASTEXITCODE -ne 0) {
    exit $LASTEXITCODE
}

$Installed = Join-Path $CargoBin "forge.exe"
$Version = (& $Installed version).Trim()
Write-Host "Installed: $Installed ($Version)"

$Resolved = Get-Command forge -ErrorAction SilentlyContinue
if ($Resolved -and ($Resolved.Source -ne $Installed)) {
    Write-Warning "'forge' in PATH currently resolves to $($Resolved.Source) instead of $Installed"
}
