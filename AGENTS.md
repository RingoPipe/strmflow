# StrmFlow Engineering & Release Guidelines (`AGENTS.md`)

All AI agents (including Antigravity, Stitch Loop, and contributors) working in this repository MUST follow these rules.

## 1. Branching & Integration Model
- **`dev`** is the default development, PR, and Stitch Loop integration branch. All feature work, bug fixes, refactors, and automated PRs target `dev` (PR CI enforces Linux Rust + 76% line coverage + path-filtered Windows `clippy` when Rust, Cargo, or CI workflow files change + Frontend + E2E; direct `dev` pushes run full Linux + Windows `rust-check-windows` without redundant coverage).
- **`main`** is the stable release branch. Only promote commits from `dev` to `main` via a promotion PR after `dev` CI and the promotion PR checks (Linux + 76% Rust coverage + Windows `rust-check-windows` + Frontend + E2E) are green and live/staging verification passes.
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
  1. `dev` HEAD and the `dev -> main` promotion PR pass all CI (`CI` including Rust coverage and `rust-check-windows`, `Security Audit`, `Docker` `amd64` + `arm64`) with zero failures.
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
- Use a tiered policy in `.github/workflows/ci.yml`: run `cargo-llvm-cov` (`run_coverage`, 76% Rust line coverage floor) on all pull requests, `main` pushes, and `workflow_dispatch`; pass `windows_mode: clippy` to `rust-check-windows` on pull requests targeting `dev` when Rust, Cargo, or CI workflow files change (`windows_mode: none` for non-Rust PRs), and `windows_mode: full` (`clippy`, `test`, and `build`) on pull requests targeting `main`, pushes to `dev` and `main`, and `workflow_dispatch`; keep `run_coverage: false` on direct `dev` pushes with `cancel-in-progress: true` on pull requests and `dev` pushes so superseded runs never queue behind stale runs.
- Ignore non-runtime metadata/workflow files (`CHANGELOG.md`, `AGENTS.md`, `release.yml`, `docker.yml`) on `ci.yml` pushes so doc/workflow tweaks never trigger full Rust/Frontend builds.
- Gate `release.yml` on full `ci-checks` (`windows_mode: full`) and `security-audit`, ship Linux archives (`linux-amd64` + `linux-arm64`) first, then run strict `build-windows-backfill` and `build-macos-backfill` (without `continue-on-error: true`) followed by atomic `refresh-checksums` publishing all 5 platform archives and `SHA256SUMS.txt`.
- Narrow `docker.yml` `pull_request.paths` to container/dependency files, enable `cancel-in-progress: true` on `dev`, and never duplicate `docker-smoke-test` when `publish` runs.
- **Agent Fast-Loop Discipline**: During feature coding, run targeted inner-loop checks (`cargo clippy --lib --bins` + `cargo test --lib <module>`, ~15s; targeted `vitest run <file>`, ~4s) instead of repeated full-repo test runs. Run full verification + `comment-style` hygiene check once right before pushing a cohesive batch; never push half-verified 1-line fix loops.

## 6. UI Craft, Typography & Motion Standards (Manual & Stitch Loop Contract)
All frontend changes and Stitch Loop iterations MUST maintain studio-grade Vercel/Linear/Portolan architectural craft without drifting back to generic blue-and-slate admin templates or glossy glass buttons:
- **Offline Bilingual Variable Typography**: Keep bundled SIL OFL variable webfonts (`Inter Variable` + `Noto Sans SC Variable` subset + `JetBrains Mono Variable`) loaded locally with zero external CDN dependencies so Windows never falls back to Microsoft YaHei. Keep `font-optical-sizing: auto`, OpenType `'cv02', 'cv03', 'cv04', 'cv11'`, heading `text-wrap: balance` + `-0.015em` tracking, CJK `line-break: strict`, and `tabular-nums` on all KPI counters, timestamps, and table columns. Use tight-tracked sans (`Inter Variable`) for large Hero display numerals; reserve monospace for paths, logs, IDs, and counts.
- **4 Cohesive Themes & Pure-Flat Controls**: Support `fog-light` (`浅灰白`, default), `mist-light` (`柔雾白`), `carbon-dark` (`深邃炭`), and `soft-graphite` (`石墨暗`) via `data-theme` + `html.dark` with calibrated dark-mode text contrast (`WCAG 2.2 AA >= 4.5:1`, muted text >= 4.9:1) and silky `6.2%–7%` dark hairlines (`.sf-tbody` on all data tables—NEVER uncolored Tailwind `divide-y` which renders bright `#e5e7eb` lines on dark backgrounds). All primary, secondary, and toolbar buttons MUST stay 100% pure-flat solid surfaces—NEVER add `linear-gradient`, `inset 0 1px 0` glossy bevels, or heavy colored drop shadows to buttons.
- **Single-Gradient Restraint & Theme-Independent Precision Primitives**: Reserve the whisper corner mist + faint micro-grid (`surface-hero`) exclusively for the single main Dashboard Hero card; ZERO extra gradients on any other card, canvas, metric cell, standby card, sparkline, or button. Every top-level module MUST render a unified `<PageHeader>`, consolidate operational KPIs into flat `<MetricStrip>` bars (floating inset dividers, no `+` crosshairs, no black top hover borders), and use theme-independent solid vector micro-instruments (`CapsuleBar`, `RingGauge`, single-stroke `MicroSparkline`, `DeliveryDotMatrix`, `ActivityPulseStrip`, `FormattedPath`, `sf-dot-standby` + `sf-emblem-ring`, `sf-kbd`) with restrained ~2% solid emerald brand ink (active sidebar icon, focused inputs, `.sf-row-selected` left rail, live LED dots, chart strokes).
- **Non-Rainbow Tables, `RowActionMenu` & `FloatingActionDock`**: Replace rainbow pastel pills with neutral `<MetaTag>` hairlines and `<StatusDotLabel>` dot+text indicators. Collapse 4–8 row action buttons into at most 1 primary action plus Radix Portal `<RowActionMenu>` (`⋯`), use `<FloatingActionDock>` for multi-select batch bars, and keep global `⌘K` / `Ctrl+K` `<CommandPalette>` synchronized with all 12 modules and 4 themes.
- **Actionable Dashboard Discipline**: Keep module-specific action buttons inside their owning panels (e.g., bulk sync in `TasksPanel`, Rclone cache refresh in `StoragePanel`). The Dashboard right-hand `需要处理` card MUST only show real pending issues or a clean all-clear state—never pad it with filler navigation links.
- **Frequency-Tiered Physical Motion**: Use zero-dependency GPU CSS transitions (`--ease-spring`, `--ease-out-expo`, `--ease-smooth-out`) at brisk `110–280ms` timings (spring sidebar pill, elastic `Switch`, calm `100–110ms` row hovers without left-to-right wipe fatigue, View Transition theme switches with automatic fallback) while preserving `@media (prefers-reduced-motion: reduce)` parity.
- **Theme-Adaptive Brand Assets**: Never use harsh pitch-black icon bricks on light surfaces; all brand marks and favicons must support both light and dark themes seamlessly.
