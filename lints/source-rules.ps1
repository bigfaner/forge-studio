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

if (-not (Test-Path -LiteralPath $crates)) {
    Write-Output 'SKIP source-rules: 仓库里还没有 crates/ 目录'
    return
}

$violations = [System.Collections.Generic.List[string]]::new()

function Get-Sources([string]$crate) {
    $dir = Join-Path $crates "$crate\src"
    if (Test-Path -LiteralPath $dir) { Get-ChildItem -LiteralPath $dir -Recurse -Filter *.rs }
}

function Test-Forbidden([string]$rule, [object[]]$targets, [scriptblock]$match) {
    foreach ($file in $targets) {
        $n = 0
        foreach ($line in Get-Content -LiteralPath $file.FullName -Encoding UTF8) {
            $n++
            if (& $match $line) {
                $violations.Add("$rule $(Get-RelPath $file.FullName):${n}")
            }
        }
    }
}

# forge-infra 的公开接口不含规格字样；目录键名是字符串数据，列入白名单
Test-Forbidden 'forge-infra 含 spec 字样' @(Get-Sources 'forge-infra') {
    param($line)
    $stripped = $line -replace 'spec\.dir', '' -replace 'spec\.dossier_dir', ''
    $stripped -match '(?i)\bspec'
}

# forge-db 只有数据库
Test-Forbidden 'forge-db 含非数据库内容' @(Get-Sources 'forge-db') {
    param($line)
    $line -match 'forge_home|forge_dirs|project_key|status_machine|DELIVERY_TIERS|rmcp'
}

# MCP 的标准输出只有协议帧
Test-Forbidden 'forge-mcp 往标准输出写了非协议内容' @(Get-Sources 'forge-mcp') {
    param($line)
    $line -match '(?<![A-Za-z_])(println!|print!|dbg!)\s*\('
}

$all = Get-ChildItem -LiteralPath $crates -Directory | ForEach-Object { Get-Sources $_.Name }

# 错误码名全大写
Test-Forbidden '错误码名不是全大写' $all {
    param($line)
    $line -cmatch 'ERR_[a-z]'
}

# 注释不写任务号、bug 编号、文件与行号引用
Test-Forbidden '注释写了任务号、bug 编号或文件行号' $all {
    param($line)
    $line -match '//' -and (
        $line -match '任务\s*#?\s*\d+' -or
        $line -match '(?i)\bbug\s*#?\s*\d+' -or
        $line -match '[A-Za-z_]+\.(rs|ts|md):\d+'
    )
}

# PowerShell 脚本存成带 BOM 的 UTF-8：Windows PowerShell 5.1 把不带 BOM 的脚本按本地编码读，中文会让解析失败
foreach ($ps1 in Get-ChildItem -LiteralPath $root -Recurse -Filter *.ps1 | Where-Object { $_.FullName -notmatch '\\(target|\.git|\.forge|node_modules)\\' }) {
    $head = [System.IO.File]::ReadAllBytes($ps1.FullName)
    if ($head.Length -lt 3 -or $head[0] -ne 0xEF -or $head[1] -ne 0xBB -or $head[2] -ne 0xBF) {
        $violations.Add("PowerShell 脚本不是带 BOM 的 UTF-8 $(Get-RelPath $ps1.FullName)")
    }
}

if ($violations.Count -gt 0) {
    $violations | ForEach-Object { Write-Output "FAIL source-rules $_" }
    exit 1
}
Write-Output 'PASS source-rules'
