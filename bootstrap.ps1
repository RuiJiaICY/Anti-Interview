# AntiInterview dev bootstrap (Windows).
#
# Run from the repo root in PowerShell:
#   .\bootstrap.ps1
#
# What it does:
#   1. Checks Node / Rust / MSVC are present (does NOT install them — prints
#      the winget command if missing, so you stay in control of admin prompts
#      and disk usage).
#   2. Runs `npm install` under src-ui/.
#   3. Seeds _local/config.toml from _local/config.toml.example if missing.
#   4. Prints next steps.

$ErrorActionPreference = 'Stop'
$RepoRoot = $PSScriptRoot

function Test-Tool {
    param([string]$Name, [string]$Cmd, [string]$Hint)
    $found = Get-Command $Cmd -ErrorAction SilentlyContinue
    if ($found) {
        Write-Host "  [OK] $Name -> $($found.Source)" -ForegroundColor Green
        return $true
    }
    Write-Host "  [MISSING] $Name" -ForegroundColor Red
    Write-Host "    $Hint" -ForegroundColor Yellow
    return $false
}

function Test-Msvc {
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    if (-not (Test-Path $vswhere)) {
        Write-Host "  [MISSING] MSVC (Visual Studio Build Tools)" -ForegroundColor Red
        Write-Host "    Install with:" -ForegroundColor Yellow
        Write-Host '    winget install Microsoft.VisualStudio.2022.BuildTools --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"' -ForegroundColor Yellow
        return $false
    }
    $install = & $vswhere -latest -products * `
        -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 `
        -property installationPath 2>$null
    if (-not $install) {
        Write-Host "  [MISSING] MSVC C++ toolchain (vswhere found VS but no VCTools)" -ForegroundColor Red
        Write-Host "    Add 'Desktop development with C++' workload via the VS Installer." -ForegroundColor Yellow
        return $false
    }
    Write-Host "  [OK] MSVC -> $install" -ForegroundColor Green
    return $true
}

Write-Host "`n=== 1. Toolchain check ===" -ForegroundColor Cyan
$ok = $true
$ok = (Test-Tool "Node.js"  "node"    "Install Node 18+: winget install OpenJS.NodeJS.LTS") -and $ok
$ok = (Test-Tool "Rust"     "rustc"   "Install: winget install Rustlang.Rustup (rust-toolchain.toml will auto-select 1.95)") -and $ok
$ok = (Test-Msvc) -and $ok

if (-not $ok) {
    Write-Host "`nFix the missing tools above, then rerun .\bootstrap.ps1" -ForegroundColor Red
    exit 1
}

Write-Host "`n=== 2. npm install (src-ui) ===" -ForegroundColor Cyan
Push-Location (Join-Path $RepoRoot 'src-ui')
try {
    npm install
} finally {
    Pop-Location
}

Write-Host "`n=== 3. Seed _local/config.toml ===" -ForegroundColor Cyan
$cfgDir     = Join-Path $RepoRoot '_local'
$cfgPath    = Join-Path $cfgDir   'config.toml'
$cfgExample = Join-Path $cfgDir   'config.toml.example'
if (-not (Test-Path $cfgDir)) { New-Item -ItemType Directory -Path $cfgDir | Out-Null }
if (Test-Path $cfgPath) {
    Write-Host "  _local/config.toml already exists — left untouched." -ForegroundColor Green
} elseif (Test-Path $cfgExample) {
    Copy-Item $cfgExample $cfgPath
    Write-Host "  Copied _local/config.toml.example -> _local/config.toml" -ForegroundColor Green
} else {
    Write-Host "  WARNING: _local/config.toml.example not found, skipped." -ForegroundColor Yellow
}

Write-Host "`n=== Done ===" -ForegroundColor Cyan
Write-Host "Next:" -ForegroundColor Cyan
Write-Host "  1. Edit _local/config.toml — fill in [llm] api_key (see README)."
Write-Host "  2. Launch from a Developer PowerShell for VS 2022 (so MSVC env is loaded):"
Write-Host "       .\src-ui\node_modules\.bin\tauri.cmd dev"
Write-Host "     Plain PowerShell will fail with 'could not open MSVCRT.lib' at link time."
