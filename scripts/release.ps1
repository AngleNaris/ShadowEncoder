# Windows x64 正式分发仅支持 THE SHADOW Manager。
[CmdletBinding()]
param(
    [ValidateSet('manager')][string]$Target = 'manager',
    [string]$OutDir,
    [string]$ManagerOutDir,
    [string]$ShadowPackExe,
    [switch]$DryRun
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$version = (Get-Content "$root/app/package.json" -Raw | ConvertFrom-Json).version
if (!$OutDir) { $OutDir = "$root/dist-release/v$version" }
$dest = [IO.Path]::GetFullPath((Join-Path $OutDir 'manager'))
if ($DryRun) { Write-Host "ShadowEncoder $version -> $dest"; return }
if ($ShadowPackExe) { $env:SHADOW_PACK_EXE = (Resolve-Path $ShadowPackExe).Path }
if (!$env:MPV_SOURCE) { $env:MPV_SOURCE = "$root/mpv/win" }
Push-Location "$root/app"
try {
    npm run package:manager -- "$dest"
    if ($LASTEXITCODE) { throw 'Manager 打包失败' }
} finally { Pop-Location }
if ($ManagerOutDir -and [IO.Path]::GetFullPath($ManagerOutDir) -ne $dest) {
    New-Item -ItemType Directory -Force -Path $ManagerOutDir | Out-Null
    Get-ChildItem -LiteralPath $dest -File | Where-Object {
        $_.Name -like "shadowencoder-$version-*" -or $_.Name -in 'shadow-release.json','SHA256SUMS.txt'
    } | Copy-Item -Destination $ManagerOutDir -Force
}
