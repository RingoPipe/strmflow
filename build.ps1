Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $MyInvocation.MyCommand.Path

function Require-Command {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Name
    )
    if (-not (Get-Command $Name -ErrorAction SilentlyContinue)) {
        Write-Error "Required command not found on PATH: $Name"
        exit 1
    }
}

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

Push-Location $root
try {
    Write-Host "==> [1/4] Checking, Testing & Building StrmFlow SaaS Web UI..." -ForegroundColor Cyan
    Set-Location (Join-Path $root "web")
    if (Get-Command corepack -ErrorAction SilentlyContinue) {
        try {
            corepack enable *> $null
            corepack prepare pnpm@10.12.1 --activate *> $null
        } catch {
            # Ignore if corepack cannot create shims in restricted environments
        }
    }
    Require-Command "pnpm"
    Require-Command "cargo"

    Invoke-Checked { pnpm install --frozen-lockfile }
    Invoke-Checked { pnpm run lint }
    Invoke-Checked { pnpm run format:check }
    Invoke-Checked { pnpm run build }
    Invoke-Checked { pnpm run typecheck:test }
    Invoke-Checked { pnpm run typecheck:e2e }
    Invoke-Checked { pnpm run test:coverage }

    Write-Host "==> [2/4] Running Documentation & Script Self-Tests..." -ForegroundColor Cyan
    Set-Location $root
    if (Get-Command sh -ErrorAction SilentlyContinue) {
        Invoke-Checked { sh scripts/check-docs-drift.sh --self-test }
        Invoke-Checked { sh scripts/check-docs-drift.sh }
        Invoke-Checked { sh scripts/check-conventional-commit.sh --self-test }
        Invoke-Checked { sh scripts/check-comment-style.sh --self-test }
        Invoke-Checked { sh scripts/check-comment-style.sh --prod }
        Invoke-Checked { sh scripts/check-test-timing-hygiene.sh --self-test }
        Invoke-Checked { sh scripts/check-test-timing-hygiene.sh }
    } else {
        Write-Host "Skipping shell-based docs-drift, commit, comment-style, and timing-hygiene checks (sh not found on PATH)." -ForegroundColor Yellow
    }

    $vcvars = $null
    $programFilesX86 = ${env:ProgramFiles(x86)}
    $vswhere = if (-not [string]::IsNullOrWhiteSpace($programFilesX86)) {
        Join-Path $programFilesX86 "Microsoft Visual Studio\Installer\vswhere.exe"
    } else {
        $null
    }
    if ($vswhere -and (Test-Path $vswhere)) {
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
        Write-Host "==> [3/4 & 4/4] Running Rust Checks & Building Release Binary (via MSVC vcvars64)..." -ForegroundColor Cyan
        Invoke-Checked { cmd /c "`"$vcvars`" && cargo fmt --all -- --check && cargo clippy --all-targets --locked -- -D warnings && cargo test --locked && cargo build --release --locked" }
    } else {
        Write-Host "==> [3/4] Running Rust Formatting, Clippy & Unit Tests..." -ForegroundColor Cyan
        Invoke-Checked { cargo fmt --all -- --check }
        Invoke-Checked { cargo clippy --all-targets --locked -- -D warnings }
        Invoke-Checked { cargo test --locked }

        Write-Host "==> [4/4] Building Single-File Embedded Release Binary..." -ForegroundColor Cyan
        Invoke-Checked { cargo build --release --locked }
    }

    Write-Host "`nBuild Complete! Single executable: $root\target\release\strmflow.exe" -ForegroundColor Green
    Write-Host "Run with: .\target\release\strmflow.exe --listen 0.0.0.0:8686 --data-dir .\data" -ForegroundColor Yellow
} finally {
    Pop-Location
}
