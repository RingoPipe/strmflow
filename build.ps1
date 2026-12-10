$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $MyInvocation.MyCommand.Path

function Invoke-Checked {
    param(
        [Parameter(Mandatory = $true)]
        [scriptblock]$Command
    )
    $global:LASTEXITCODE = 0
    & $Command
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }
}

Write-Host "==> [1/3] Building & Testing StrmFlow SaaS Web UI..." -ForegroundColor Cyan
Set-Location "$root\web"
if (Get-Command corepack -ErrorAction SilentlyContinue) {
    try {
        corepack enable *> $null
    } catch {
        # Ignore if corepack cannot create shims in restricted environments
    }
}
Invoke-Checked { pnpm install --frozen-lockfile }
Invoke-Checked { pnpm run lint }
Invoke-Checked { pnpm run format:check }
Invoke-Checked { pnpm run build }
Invoke-Checked { pnpm run typecheck:test }
Invoke-Checked { pnpm test }

Write-Host "==> [2/3] Running Rust Unit Tests & Compiling Release Binary..." -ForegroundColor Cyan
Set-Location $root
$env:SQLITE3_LIB_DIR = "$root\vendor\sqlite3_win64"
$env:SQLITE3_INCLUDE_DIR = "$root\vendor\sqlite3_win64"
$env:SQLITE3_STATIC = "1"
$env:SQLITE3_NO_PKG_CONFIG = "1"

$vcvars = $null
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
if (Test-Path $vswhere) {
    $global:LASTEXITCODE = 0
    $vsPath = (& $vswhere -latest -property installationPath | Select-Object -First 1)
    if ($LASTEXITCODE -eq 0 -and -not [string]::IsNullOrWhiteSpace($vsPath)) {
        $candidate = Join-Path $vsPath "VC\Auxiliary\Build\vcvars64.bat"
        if (Test-Path $candidate) {
            $vcvars = $candidate
        }
    }
}

if ($vcvars) {
    Invoke-Checked { cmd /c "`"$vcvars`" && cargo test --locked && cargo build --release --locked" }
} else {
    Invoke-Checked { cargo test --locked }
    Invoke-Checked { cargo build --release --locked }
}

Write-Host "`nBuild Complete! Single executable: $root\target\release\strmflow.exe" -ForegroundColor Green
Write-Host "Run with: .\target\release\strmflow.exe --listen 0.0.0.0:8686 --data-dir .\data" -ForegroundColor Yellow
