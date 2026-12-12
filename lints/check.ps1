[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$failed = [System.Collections.Generic.List[string]]::new()

foreach ($script in @('crate-boundaries.ps1', 'source-rules.ps1')) {
    $global:LASTEXITCODE = 0
    try {
        & (Join-Path $PSScriptRoot $script)
    } catch {
        Write-Output "FAIL ${script} 执行出错: $($_.Exception.Message)"
        $global:LASTEXITCODE = 1
    }
    if ($global:LASTEXITCODE -ne 0) { $failed.Add($script) }
}

if ($failed.Count -gt 0) {
    Write-Output "FAILED: $($failed -join '、')"
    exit 1
}
