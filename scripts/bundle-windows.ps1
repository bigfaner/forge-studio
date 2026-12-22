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

$Metadata = (& cargo metadata --format-version 1 --no-deps --manifest-path (Join-Path $RepoRoot "Cargo.toml")) -join "" | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) {
    exit $LASTEXITCODE
}
$Version = ($Metadata.packages | Where-Object name -eq "forge-ui").version

& cargo build --release --locked --package forge-ui @args
if ($LASTEXITCODE -ne 0) {
    exit $LASTEXITCODE
}

$OutDir = Join-Path $RepoRoot "target\release\bundle\win"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$Zip = Join-Path $OutDir "forge-studio-$Version-windows-x86_64.zip"
Remove-Item -Force -ErrorAction SilentlyContinue $Zip
Compress-Archive -Path (Join-Path $RepoRoot "target\release\forge-studio.exe") -DestinationPath $Zip

Write-Host "Bundled: $Zip"
