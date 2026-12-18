param(
    [int]$OlderThanDays = 0
)

$ErrorActionPreference = "Stop"

$TargetRoot = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path (Resolve-Path (Join-Path $PSScriptRoot "..")).Path "target" }
$Cutoff = (Get-Date).AddDays(-$OlderThanDays)

$Stale = Get-ChildItem -Path $TargetRoot -Recurse -Include *.pdb -File -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -match "[\\/]build[\\/][^\\/]+[\\/][^\\/]+[\\/]out[\\/]" -and $_.LastWriteTime -lt $Cutoff }

if (-not $Stale) {
    Write-Host "No stranded test PDB found under $TargetRoot"
    exit 0
}

$Freed = ($Stale | Measure-Object Length -Sum).Sum
foreach ($File in $Stale) {
    Remove-Item -LiteralPath $File.FullName -ErrorAction SilentlyContinue
}

Write-Host ("Removed {0} PDB file(s), freed {1:N1} GB" -f $Stale.Count, ($Freed / 1GB))
