# StrmFlow Engineering & Release Guidelines (`AGENTS.md`)

All AI agents (including Antigravity, Stitch Loop, and contributors) working in this repository MUST follow these rules.

## 1. Branching & Integration Model
- **`dev`** is the default development, PR, and Stitch Loop integration branch. All feature work, bug fixes, refactors, and automated PRs target `dev`.
- **`main`** is the stable release branch. Only promote commits from `dev` to `main` after `dev` CI (Linux + Windows + Frontend + E2E) is green and live/staging verification passes.
- Never mix untested experimental commits directly onto `main`.

### 1.1 `dev -> main` Promotion & SemVer Cadence
- **Patch (`v0.X.Y`) — Hotfix-Fast Policy**:
  - **Immediate release for severe bugs**: Any blocking or severe bug affecting normal usage (e.g., self-update hang, sync data corruption, task cancellation, auth lockout, security boundary bug) MUST be promoted as a patch release (`v0.X.Y+1`) as soon as the fix is verified — never hold severe bugfixes back waiting for unrelated features.
  - Routine batch when >= 8-12 quality/performance/fix PRs accumulate on `dev` (or 3-7 days since the last release) without breaking config changes.
- **Minor (`v0.X.0`)**:
  - Promote when 1-2 complete user-facing feature themes are finished on `dev` with backward-compatible config (`#[serde(default)]`).
- **Major (`v1.0.0`)**:
  - Promote only when zero known P0/P1 issues remain, production servers run cleanly >= 14 days continuously, config/API contracts are stabilized, and the 5-platform + dual-arch release pipeline is consistently green.
- **4 Mandatory Promotion Gates**:
  1. `dev` HEAD passes all CI (`CI`, `Security Audit`, `Docker` `amd64` + `arm64`) with zero failures.
  2. Staging/canary validation passes on the canary server (`:dev` tag; 12-24h soak for routine/minor releases, or targeted repro verification for urgent P0/P1 fixes; optional `-rc.1` pre-release tag for major shifts).
  3. No half-finished features or unverified deep refactors leak onto `main`.
  4. `CHANGELOG.md`, version bumps, 5 clean platform archives, `SHA256SUMS.txt`, and dual-arch `:latest` images are verified green.

## 2. Code, Comment & Documentation Discipline
- **Conventional Commits**: Every commit and PR title must pass `scripts/check-conventional-commit.sh` (e.g., `feat(scope): ...`, `fix(scope): ...`, `perf(scope): ...`, `refactor(scope): ...`, `ci(scope): ...`, `docs(scope): ...`).
- **Comment Style**: Never add numbered list comments (`// 1.`, `// 2.`) in code; keep comments concise and focused on *why* (`scripts/check-comment-style.sh`).
- **Environment Variable Parity**: Any new `STRMFLOW_*` environment variable MUST be documented in `Dockerfile`, `docker-compose.yml`, and `USAGE.md` (`scripts/check-docs-drift.sh`).
- **Zero Secret Leakage**: Never commit API tokens, passwords, private keys, Docker Hub PATs, or personal email addresses. Commit with the repository maintainer identity (`RingoPipe <205068616+RingoPipe@users.noreply.github.com>`).

## 3. Pre-Push Verification
Before pushing changes:
1. Run `cargo fmt --all -- --check` (and `cargo clippy --all-targets --locked -- -D warnings` + relevant `cargo test` when the host toolchain is available).
2. In `web/`, run `pnpm run lint`, `pnpm run format:check`, `pnpm run typecheck:test`, targeted `vitest`, and `pnpm run build`.
3. Never treat a passing Linux-only check as sufficient for cross-platform path/OS code; verify Windows compatibility (`cfg(unix)` / `cfg(windows)` imports and path separators).

## 4. Mandatory Release Checklist (`vX.Y.Z`)
Before creating and pushing any release tag `vX.Y.Z`:
1. **Synchronize Version Numbers**: Update `Cargo.toml`, `Cargo.lock` (package `strmflow`), and `web/package.json` to `X.Y.Z`.
2. **Update `CHANGELOG.md` (Required)**:
   - Move items from `## [Unreleased]` into a new `## [vX.Y.Z] - YYYY-MM-DD` section using standard Keep a Changelog groups (`### 新增`, `### 修复`, `### 变更`).
   - Keep Release notes concise and engineering-toned: no decorative emojis, no marketing bold lead-ins, no bilingual parenthetical headings, and no redundant asset tables duplicating GitHub's Assets list.
   - NEVER publish a GitHub Release with blank notes or only a `Full Changelog` link.
3. **Complete Multi-Platform Assets & Clean Naming**:
   - Official Releases MUST include all 5 major platforms plus `SHA256SUMS.txt`:
     - `strmflow-vX.Y.Z-linux-amd64.tar.gz`
     - `strmflow-vX.Y.Z-linux-arm64.tar.gz`
     - `strmflow-vX.Y.Z-windows-amd64.zip`
     - `strmflow-vX.Y.Z-macos-arm64.tar.gz`
     - `strmflow-vX.Y.Z-macos-amd64.tar.gz`
     - `SHA256SUMS.txt`
   - NEVER expose raw Rust target triples containing `unknown` (such as `x86_64-unknown-linux-gnu`) in published archive filenames.
   - Keep `src/updater/binary.rs` asset suffix matching in sync with `.github/workflows/release.yml`.
4. **Verify All Release Artifacts**:
   - Confirm `Release` workflow (all 5 binary targets + `SHA256SUMS.txt` + structured Release notes) AND `Docker` workflow (`linux/amd64` + `linux/arm64` on both GHCR and Docker Hub) complete 100% green before announcing the release or upgrading production servers.

## 5. CI Efficiency & Fast-Iteration Guardrails
- Keep `rust-check` parallel with `frontend` in `.github/workflows/ci-checks.yml` (debug builds use `build.rs` fallback UI assets).
- Run `run_windows` and `cargo-llvm-cov` (`run_coverage`) on `main` / manual dispatch only; keep `dev` and PR `ci.yml` fast (~3–4 min) with `cancel-in-progress: true` on `dev` so superseded pushes never queue behind stale runs.
- Ignore non-runtime metadata/workflow files (`CHANGELOG.md`, `AGENTS.md`, `release.yml`, `docker.yml`) on `ci.yml` pushes so doc/workflow tweaks never trigger full Rust/Frontend builds.
- Ship `release.yml` Linux-first (`linux-amd64` + `linux-arm64` in parallel with Linux CI, ~6–7 min to live Release), with `windows-amd64` and single-runner `macos (arm64 + amd64)` backfilling asynchronously (`continue-on-error: true`) followed by `refresh-checksums`.
- Narrow `docker.yml` `pull_request.paths` to container/dependency files, enable `cancel-in-progress: true` on `dev`, and never duplicate `docker-smoke-test` when `publish` runs.
- **Agent Fast-Loop Discipline**: During feature coding, run targeted inner-loop checks (`cargo clippy --lib --bins` + `cargo test --lib <module>`, ~15s; targeted `vitest run <file>`, ~4s) instead of repeated full-repo test runs. Run full verification + `comment-style` hygiene check once right before pushing a cohesive batch; never push half-verified 1-line fix loops.

## 6. UI Craft, Typography & Motion Standards (Manual & Stitch Loop Contract)
All frontend changes and Stitch Loop iterations MUST maintain studio-grade tactile craft without drifting away from StrmFlow's restrained engineering aesthetic:
- **Offline Typography First**: Keep bundled variable webfonts (`Inter Variable` + `JetBrains Mono Variable`, Latin WOFF2 subsets only) loaded locally with zero external CDN dependencies, paired with modern CJK sans fallbacks (`HarmonyOS Sans SC`, `MiSans`, `PingFang SC`, `Noto Sans CJK SC`, `Microsoft YaHei UI`). Keep `font-optical-sizing: auto`, OpenType `'cv02', 'cv03', 'cv04', 'cv11'`, heading `text-wrap: balance` + `-0.015em` tracking, CJK `line-break: strict`, and `tabular-nums` on all KPI counters, timestamps, and table columns.
- **Concentric Geometry & Layered Surfaces**: Maintain concentric border radii (`12px` card / `8px` controls / `6px` badges). Prefer semantic tokens (`surface-card`, `surface-subtle`, `border-subtle`, `ink-primary/secondary/muted`) over hardcoded neutral grays; preserve subtle 1px top inset highlights and blue-slate tinted layered shadows in both light and dark modes (`WCAG 2.2 AA >= 4.5:1`).
- **Restrained Physical Motion**: Use physics-informed curves (`--ease-spring: cubic-bezier(0.2, 0.9, 0.1, 1)`, `--ease-out-expo: cubic-bezier(0.16, 1, 0.3, 1)`, `--ease-smooth-out: cubic-bezier(0.22, 1, 0.36, 1)`) at brisk `140–280ms` timings (sliding tab indicators, View Transition theme switches with automatic fallback, crisp button press feedback). Never introduce slow decorative loops or break `@media (prefers-reduced-motion: reduce)` parity.
- **Theme-Adaptive Brand Assets**: Never use harsh pitch-black icon bricks on light surfaces; all brand marks and favicons must support both light and dark themes seamlessly.
