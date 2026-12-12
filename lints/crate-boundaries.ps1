[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$crates = Join-Path $root 'crates'
$rootUri = New-Object System.Uri(($root.TrimEnd('\') + '\'))

function Get-RelPath([string]$full) {
    $rel = $rootUri.MakeRelativeUri((New-Object System.Uri($full))).ToString()
    return [System.Uri]::UnescapeDataString($rel).Replace('/', '\')
}

function Read-Dependencies([string]$manifest) {
    $deps = [System.Collections.Generic.List[string]]::new()
    $section = ''
    foreach ($line in Get-Content -LiteralPath $manifest -Encoding UTF8) {
        if ($line -match '^\s*\[(.+)\]\s*$') { $section = $Matches[1]; continue }
        if ($section -notin @('dependencies', 'dev-dependencies')) { continue }
        if ($line -match '^\s*([A-Za-z0-9_-]+)\s*=\s*(.+)$') { $deps.Add($Matches[1]) }
    }
    return $deps
}

$violations = [System.Collections.Generic.List[string]]::new()

if (-not (Test-Path -LiteralPath $crates)) {
    Write-Output 'SKIP crate-boundaries: 仓库里还没有 crates/ 目录'
    return
}

$rules = Import-PowerShellDataFile (Join-Path $PSScriptRoot 'crate-boundaries.psd1')
$known = @($rules.internalAllowed.Keys)
$manifests = Get-ChildItem -LiteralPath $crates -Directory | ForEach-Object {
    Join-Path $_.FullName 'Cargo.toml'
} | Where-Object { Test-Path -LiteralPath $_ }

foreach ($manifest in $manifests) {
    $name = Split-Path (Split-Path $manifest -Parent) -Leaf
    $deps = Read-Dependencies $manifest

    if ($name -notin $known) {
        $violations.Add("${name}: 不在 crate-boundaries.psd1 的 internal-allowed 里，先登记它的依赖边界")
        continue
    }
    foreach ($dep in $deps) {
        if ($dep -in $known -and $dep -ne $name -and $dep -notin $rules.internalAllowed[$name]) {
            $violations.Add("$name 依赖了 $dep，规则不允许")
        }
    }
    foreach ($lib in $rules.externalForbidden.Keys) {
        if ($name -in $rules.externalForbidden[$lib] -and ($deps | Where-Object { $_ -like "$lib*" })) {
            $violations.Add("$name 依赖了 $lib，规则不允许")
        }
    }
}

foreach ($crate in $known) {
    if (-not ($manifests | Where-Object { (Split-Path (Split-Path $_ -Parent) -Leaf) -eq $crate })) {
        $violations.Add("${crate}: 规则里登记了，但 crates/ 下没有它")
    }
}

if ($violations.Count -gt 0) {
    $violations | ForEach-Object { Write-Output "FAIL crate-boundaries $_" }
    exit 1
}
Write-Output "PASS crate-boundaries ($($manifests.Count) 个 crate)"
