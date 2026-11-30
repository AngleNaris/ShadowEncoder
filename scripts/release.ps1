<#
.SYNOPSIS
    ShadowEncoder 统一双轨发布入口（独立安装包/便携版 + THE SHADOW Manager 适配包）。
.DESCRIPTION
    遵循 THE SHADOW 全家桶统一打包规范：
      -Target standalone : 产出 Windows 安装包与单文件便携版（含 --portable-verify 与 SHA256SUMS.txt）
      -Target manager    : 产出 Zip64 归档与 .report.json（含 --shadow-self-test 探针校验）
      -Target all        : 一次编译同时产出 standalone 与 manager（默认）
#>
[CmdletBinding()]
param(
    [ValidateSet('standalone', 'manager', 'all')]
    [string]$Target = 'all',

    [string]$OutDir,
    [string]$ManagerOutDir,
    [string]$ShadowPackExe,
    [switch]$SkipBuild,
    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'
$RepoRoot = [System.IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$AppRoot = Join-Path $RepoRoot 'app'

$pkgJson = Get-Content -LiteralPath (Join-Path $AppRoot 'package.json') -Raw | ConvertFrom-Json
$tauriConf = Get-Content -LiteralPath (Join-Path $AppRoot 'src-tauri\tauri.conf.json') -Raw | ConvertFrom-Json
$cargoToml = Get-Content -LiteralPath (Join-Path $AppRoot 'src-tauri\Cargo.toml') -Raw
if ($cargoToml -notmatch '(?m)^version\s*=\s*"([^"]+)"') {
    throw '无法从 app/src-tauri/Cargo.toml 读取版本号'
}
$Version = $pkgJson.version
if ($tauriConf.version -ne $Version -or $Matches[1] -ne $Version) {
    throw "版本号不一致: package.json=$Version, tauri.conf.json=$($tauriConf.version), Cargo.toml=$($Matches[1])"
}

if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $RepoRoot "dist-release\v$Version"
} else {
    $OutDir = [System.IO.Path]::GetFullPath($OutDir)
}

$StandaloneOut = Join-Path $OutDir 'standalone'
$ManagerOut = Join-Path $OutDir 'manager'

if ([string]::IsNullOrWhiteSpace($ShadowPackExe)) {
    $candidates = @(
        $env:SHADOW_PACK_EXE,
        (Join-Path (Split-Path -Parent $RepoRoot) 'shadowstarter\src-tauri\target\release\shadow-pack.exe'),
        'C:\_MY_WORK\shadowstarter\src-tauri\target\release\shadow-pack.exe'
    ) | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
    $ShadowPackExe = ($candidates | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1)
}

if ([string]::IsNullOrWhiteSpace($env:MPV_SOURCE)) {
    $mpvCandidates = @(
        (Join-Path $RepoRoot 'mpv\win'),
        'C:\_MY_WORK\shadowencoder\mpv\win'
    )
    $foundMpv = $mpvCandidates | Where-Object { Test-Path -LiteralPath $_ -PathType Container } | Select-Object -First 1
    if ($foundMpv) { $env:MPV_SOURCE = $foundMpv }
}

$CargoTargetDir = if ($env:CARGO_TARGET_DIR) {
    if ([System.IO.Path]::IsPathRooted($env:CARGO_TARGET_DIR)) {
        [System.IO.Path]::GetFullPath($env:CARGO_TARGET_DIR)
    } else {
        [System.IO.Path]::GetFullPath((Join-Path $AppRoot $env:CARGO_TARGET_DIR))
    }
} else {
    Join-Path $AppRoot 'src-tauri\target'
}
$ReleaseRoot = Join-Path $CargoTargetDir 'release'

function Write-Sha256Sums([string]$Directory) {
    $files = Get-ChildItem -LiteralPath $Directory -File | Where-Object { $_.Name -ne 'SHA256SUMS.txt' } | Sort-Object Name
    $lines = foreach ($f in $files) {
        $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $f.FullName).Hash.ToLowerInvariant()
        "$hash *$($f.Name)"
    }
    [System.IO.File]::WriteAllLines(
        (Join-Path $Directory 'SHA256SUMS.txt'),
        [string[]]$lines,
        [System.Text.UTF8Encoding]::new($false)
    )
}

Write-Host "[shadowencoder] version=$Version target=$Target out=$OutDir skipBuild=$SkipBuild dryRun=$DryRun"

if ($DryRun) {
    if (-not $SkipBuild) {
        Write-Host "[DryRun] build      -> app: npm run package:windows (MPV_SOURCE=$($env:MPV_SOURCE))"
    }
    if ($Target -in @('standalone', 'all')) {
        Write-Host "[DryRun] standalone -> node app/scripts/package-portable.mjs -> $StandaloneOut"
    }
    if ($Target -in @('manager', 'all')) {
        Write-Host "[DryRun] manager    -> node app/scripts/package-manager.mjs -> $ManagerOut (shadow-pack=$ShadowPackExe)"
        if ($ManagerOutDir) { Write-Host "[DryRun] sync       -> $ManagerOutDir" }
    }
    exit 0
}

Push-Location $AppRoot
try {
    if (-not $SkipBuild) {
        & npm run package:windows
        if ($LASTEXITCODE -ne 0) { throw "npm run package:windows 失败 (exit=$LASTEXITCODE)" }
    }

    if ($Target -in @('standalone', 'all')) {
        $portableExe = Join-Path $ReleaseRoot "bundle\portable\ShadowEncoder_${Version}_x64-portable.exe"
        if (-not $SkipBuild -or -not (Test-Path -LiteralPath $portableExe -PathType Leaf)) {
            & node (Join-Path $AppRoot 'scripts\package-portable.mjs')
            if ($LASTEXITCODE -ne 0) { throw "package-portable.mjs 失败 (exit=$LASTEXITCODE)" }
        }
        New-Item -ItemType Directory -Force -Path $StandaloneOut | Out-Null
        Copy-Item -LiteralPath $portableExe -Destination (Join-Path $StandaloneOut (Split-Path -Leaf $portableExe)) -Force

        $nsisDir = Join-Path $ReleaseRoot 'bundle\nsis'
        if (Test-Path -LiteralPath $nsisDir -PathType Container) {
            Get-ChildItem -LiteralPath $nsisDir -Filter "*_${Version}_*.exe" -File | ForEach-Object {
                Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $StandaloneOut $_.Name) -Force
            }
        }
        Write-Sha256Sums -Directory $StandaloneOut
        Write-Host "[shadowencoder] standalone OK -> $StandaloneOut"
    }

    if ($Target -in @('manager', 'all')) {
        if ([string]::IsNullOrWhiteSpace($ShadowPackExe) -or -not (Test-Path -LiteralPath $ShadowPackExe -PathType Leaf)) {
            throw "找不到 shadow-pack.exe，请先在 shadowstarter 运行 scripts/release.ps1 -Target tools"
        }
        $env:SHADOW_PACK_EXE = $ShadowPackExe
        New-Item -ItemType Directory -Force -Path $ManagerOut | Out-Null
        & node (Join-Path $AppRoot 'scripts\package-manager.mjs') $ManagerOut
        if ($LASTEXITCODE -ne 0) { throw "package-manager.mjs 失败 (exit=$LASTEXITCODE)" }
        Write-Host "[shadowencoder] manager OK -> $ManagerOut"

        if (-not [string]::IsNullOrWhiteSpace($ManagerOutDir)) {
            $syncDir = [System.IO.Path]::GetFullPath($ManagerOutDir)
            if ($syncDir -ne [System.IO.Path]::GetFullPath($ManagerOut)) {
                New-Item -ItemType Directory -Force -Path $syncDir | Out-Null
                Get-ChildItem -LiteralPath $ManagerOut -File | Where-Object {
                    $_.Name -like "shadowencoder-$Version-*"
                } | ForEach-Object {
                    Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $syncDir $_.Name) -Force
                }
                Write-Host "[shadowencoder] manager synced -> $syncDir"
            }
        }
    }
} finally {
    Pop-Location
}
