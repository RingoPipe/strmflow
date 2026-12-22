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

Write-Host "==> [1/4] Checking, Testing & Building StrmFlow SaaS Web UI..." -ForegroundColor Cyan
Set-Location "$root\web"
if (Get-Command corepack -ErrorAction SilentlyContinue) {
    try {
        corepack enable *> $null
        corepack prepare pnpm@10.12.1 --activate *> $null
    } catch {
        # Ignore if corepack cannot create shims in restricted environments
    }
}
Invoke-Checked { pnpm install --frozen-lockfile }
Invoke-Checked { pnpm run lint }
Invoke-Checked { pnpm run format:check }
Invoke-Checked { pnpm run build }
Invoke-Checked { pnpm run typecheck:test }
Invoke-Checked { pnpm run test:coverage }

Write-Host "==> [2/4] Running Documentation & Script Self-Tests..." -ForegroundColor Cyan
Set-Location $root
if (Get-Command sh -ErrorAction SilentlyContinue) {
    Invoke-Checked { sh scripts/check-docs-drift.sh }
    Invoke-Checked { sh scripts/check-conventional-commit.sh --self-test }
    Invoke-Checked { sh scripts/check-comment-style.sh --self-test }
} else {
    Write-Host "Skipping shell-based docs-drift, commit validator, and comment-style validator self-tests (sh not found on PATH)." -ForegroundColor Yellow
}

Write-Host "==> [3/4] Running Rust Formatting, Clippy & Unit Tests..." -ForegroundColor Cyan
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

Write-Host "==> [4/4] Building Single-File Embedded Release Binary..." -ForegroundColor Cyan
if ($vcvars) {
    Invoke-Checked { cmd /c "`"$vcvars`" && cargo fmt --all -- --check && cargo clippy --all-targets --locked -- -D warnings && cargo test --locked && cargo build --release --locked" }
} else {
    Invoke-Checked { cargo fmt --all -- --check }
    Invoke-Checked { cargo clippy --all-targets --locked -- -D warnings }
    Invoke-Checked { cargo test --locked }
    Invoke-Checked { cargo build --release --locked }
}

Write-Host "`nBuild Complete! Single executable: $root\target\release\strmflow.exe" -ForegroundColor Green
Write-Host "Run with: .\target\release\strmflow.exe --listen 0.0.0.0:8686 --data-dir .\data" -ForegroundColor Yellow
