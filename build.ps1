$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $MyInvocation.MyCommand.Path

Write-Host "==> [1/3] Building StrmFlow SaaS Web UI..." -ForegroundColor Cyan
Set-Location "$root\web"
pnpm install
pnpm run build

Write-Host "==> [2/3] Running Rust Unit Tests & Compiling Release Binary..." -ForegroundColor Cyan
Set-Location $root
$env:SQLITE3_LIB_DIR = "$root\vendor\sqlite3_win64"
$env:SQLITE3_INCLUDE_DIR = "$root\vendor\sqlite3_win64"
$env:SQLITE3_STATIC = "1"
$env:SQLITE3_NO_PKG_CONFIG = "1"

$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
if (Test-Path $vswhere) {
    $vsPath = & $vswhere -latest -property installationPath
    $vcvars = "$vsPath\VC\Auxiliary\Build\vcvars64.bat"
    cmd /c "`"$vcvars`" && cargo test && cargo build --release"
} else {
    cargo test
    cargo build --release
}

Write-Host "`nBuild Complete! Single executable: $root\target\release\strmflow.exe" -ForegroundColor Green
Write-Host "Run with: .\target\release\strmflow.exe --listen 0.0.0.0:8686 --data-dir .\data" -ForegroundColor Yellow
